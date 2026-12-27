use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tokio::sync::broadcast;

use crate::auth::TokenScope;
use crate::router::{json_error, retry_after_429, ApiState, PeerIp};

pub const FIRST_FRAME_AUTH_TIMEOUT: Duration = Duration::from_secs(3);
pub const WS_CLOSE_UNAUTHORIZED: u16 = 4001;

/// Atomic RAII guard enforcing `max_ws_clients`.
pub struct WsClientGuard {
    counter: Arc<AtomicUsize>,
}

impl WsClientGuard {
    pub fn try_acquire(counter: Arc<AtomicUsize>, max: usize) -> Option<Self> {
        let mut current = counter.load(Ordering::Acquire);
        loop {
            if current >= max {
                return None;
            }
            match counter.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Self { counter }),
                Err(actual) => current = actual,
            }
        }
    }
}

impl Drop for WsClientGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Deserialize)]
struct FirstFrameAuth {
    #[serde(rename = "type")]
    msg_type: String,
    token: String,
}

enum FirstFrameError {
    Unauthorized,
    Closed,
}

/// Parses WS query parameters. Returns `Err(())` if `?token=` is present (forbidden so callers
/// never leak permanent Bearer tokens into proxy/access logs).
pub(crate) fn parse_ws_query(query: Option<&str>) -> Result<Option<String>, ()> {
    let mut ticket = None;
    let Some(q) = query else {
        return Ok(None);
    };
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, val) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        if key.eq_ignore_ascii_case("token") {
            return Err(());
        }
        if key == "ticket" && !val.is_empty() {
            ticket = Some(val.to_string());
        }
    }
    Ok(ticket)
}

/// Blocks CSWSH: when an `Origin` header is present and does not match `Host` same-origin, it
/// must exactly match an entry in `allowed_origins` (wildcards are never accepted).
pub(crate) fn is_ws_origin_allowed(headers: &HeaderMap, allowed_origins: &[String]) -> bool {
    let Some(raw_origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Ok(origin) = raw_origin.to_str() else {
        return false;
    };
    let origin = origin.trim();
    if origin.is_empty() || origin.eq_ignore_ascii_case("null") || origin == "*" {
        return false;
    }

    if is_same_origin_with_host(origin, headers) {
        return true;
    }

    allowed_origins
        .iter()
        .any(|allowed| allowed != "*" && allowed == origin)
}

fn is_same_origin_with_host(origin: &str, headers: &HeaderMap) -> bool {
    let Some(host_val) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let host = host_val.trim();
    if host.is_empty() {
        return false;
    }

    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    let default_port = if scheme.eq_ignore_ascii_case("http") {
        "80"
    } else if scheme.eq_ignore_ascii_case("https") {
        "443"
    } else {
        return false;
    };

    // Reject path/query/userinfo confusion (e.g. http://127.0.0.1:9530@evil.com).
    if authority.is_empty()
        || authority
            .bytes()
            .any(|b| matches!(b, b'/' | b'?' | b'#' | b'@' | b' ' | b'\t' | b'\r' | b'\n'))
    {
        return false;
    }

    if authority.eq_ignore_ascii_case(host) {
        return true;
    }

    let auth_with_default = format!("{authority}:{default_port}");
    let host_with_default = format!("{host}:{default_port}");
    auth_with_default.eq_ignore_ascii_case(host) || authority.eq_ignore_ascii_case(&host_with_default)
}

pub async fn ws_handler(
    State(state): State<Arc<ApiState>>,
    PeerIp(peer_ip): PeerIp,
    uri: Uri,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let ticket_opt = match parse_ws_query(uri.query()) {
        Ok(t) => t,
        Err(()) => {
            return json_error(
                StatusCode::BAD_REQUEST,
                "permanent Bearer token is forbidden in query string; use ?ticket= or first-frame auth",
            );
        }
    };

    if !is_ws_origin_allowed(&headers, &state.allowed_origins) {
        return json_error(StatusCode::FORBIDDEN, "WebSocket Origin not allowed");
    }

    if state.rate_limiter.is_limited(peer_ip) {
        return retry_after_429(state.rate_limiter.window_secs());
    }

    let ws = match ws {
        Ok(ws) => ws,
        Err(rej) => return rej.into_response(),
    };

    let Some(guard) = WsClientGuard::try_acquire(Arc::clone(&state.ws_clients), state.max_ws_clients)
    else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "maximum WebSocket client limit reached",
        );
    };

    let pre_auth_scope = if let Some(ticket) = ticket_opt {
        match state.tickets.consume(&ticket) {
            Some(scope) => Some(scope),
            None => {
                state.rate_limiter.record_failure(peer_ip);
                drop(guard);
                return json_error(
                    StatusCode::UNAUTHORIZED,
                    "invalid or expired WebSocket ticket",
                );
            }
        }
    } else {
        None
    };

    ws.on_upgrade(move |socket| {
        handle_ws_connection(socket, state, peer_ip, pre_auth_scope, guard)
    })
}

async fn handle_ws_connection(
    mut socket: WebSocket,
    state: Arc<ApiState>,
    peer_ip: IpAddr,
    pre_auth_scope: Option<TokenScope>,
    _guard: WsClientGuard,
) {
    let scope = match pre_auth_scope {
        Some(scope) => scope,
        None => {
            match tokio::time::timeout(
                FIRST_FRAME_AUTH_TIMEOUT,
                recv_first_auth_frame(&mut socket, &state),
            )
            .await
            {
                Ok(Ok(scope)) => scope,
                Ok(Err(FirstFrameError::Closed)) => return,
                Ok(Err(FirstFrameError::Unauthorized)) | Err(_) => {
                    state.rate_limiter.record_failure(peer_ip);
                    let _ = socket
                        .send(Message::Close(Some(CloseFrame {
                            code: WS_CLOSE_UNAUTHORIZED,
                            reason: "unauthorized".into(),
                        })))
                        .await;
                    return;
                }
            }
        }
    };

    let auth_ok = serde_json::json!({
        "type": "auth_ok",
        "scope": scope.as_str(),
    })
    .to_string();
    if socket.send(Message::Text(auth_ok.into())).await.is_err() {
        return;
    }

    let mut rx = state.ws_tx.subscribe();
    loop {
        tokio::select! {
            msg = rx.recv() => {
                match msg {
                    Ok(payload) => {
                        if socket.send(Message::Text(payload.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::debug!(skipped, "ws subscriber lagged; skipping dropped ticks");
                        continue;
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Ping(data))) => {
                        if socket.send(Message::Pong(data)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            }
        }
    }
}

async fn recv_first_auth_frame(
    socket: &mut WebSocket,
    state: &ApiState,
) -> Result<TokenScope, FirstFrameError> {
    while let Some(frame) = socket.recv().await {
        match frame {
            Ok(Message::Text(text)) => {
                let raw: &str = &text;
                let parsed: FirstFrameAuth =
                    serde_json::from_str(raw).map_err(|_| FirstFrameError::Unauthorized)?;
                if parsed.msg_type != "auth" {
                    return Err(FirstFrameError::Unauthorized);
                }
                let record = state
                    .tokens
                    .verify(&parsed.token)
                    .ok_or(FirstFrameError::Unauthorized)?;
                return Ok(record.scope);
            }
            Ok(Message::Ping(data)) => {
                if socket.send(Message::Pong(data)).await.is_err() {
                    return Err(FirstFrameError::Closed);
                }
            }
            Ok(Message::Pong(_)) => {}
            Ok(Message::Close(_)) | Err(_) => return Err(FirstFrameError::Closed),
            Ok(Message::Binary(_)) => return Err(FirstFrameError::Unauthorized),
        }
    }
    Err(FirstFrameError::Closed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn query_parser_rejects_token_and_extracts_ticket() {
        assert!(parse_ws_query(Some("token=zora_tok_secret")).is_err());
        assert!(parse_ws_query(Some("foo=1&TOKEN=zora_tok_secret")).is_err());
        assert_eq!(parse_ws_query(Some("ticket=abc123")), Ok(Some("abc123".into())));
        assert_eq!(parse_ws_query(None), Ok(None));
    }

    #[test]
    fn origin_validation_blocks_cswsh_and_allows_same_or_whitelisted() {
        let allowed = vec!["https://panel.example.com".to_string()];

        // Missing Origin (non-browser client) is allowed.
        let headers = HeaderMap::new();
        assert!(is_ws_origin_allowed(&headers, &allowed));

        // Same-origin with Host is allowed even when allowed_origins is empty.
        let mut same = HeaderMap::new();
        same.insert(header::HOST, HeaderValue::from_static("127.0.0.1:9530"));
        same.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://127.0.0.1:9530"),
        );
        assert!(is_ws_origin_allowed(&same, &[]));

        // Whitelisted cross-origin is allowed.
        let mut wl = HeaderMap::new();
        wl.insert(header::HOST, HeaderValue::from_static("127.0.0.1:9530"));
        wl.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://panel.example.com"),
        );
        assert!(is_ws_origin_allowed(&wl, &allowed));

        // Unallowed cross-origin is blocked.
        let mut evil = HeaderMap::new();
        evil.insert(header::HOST, HeaderValue::from_static("127.0.0.1:9530"));
        evil.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://evil.example"),
        );
        assert!(!is_ws_origin_allowed(&evil, &allowed));

        // Authority confusion attack is blocked.
        let mut spoof = HeaderMap::new();
        spoof.insert(header::HOST, HeaderValue::from_static("127.0.0.1:9530"));
        spoof.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://127.0.0.1:9530@evil.example"),
        );
        assert!(!is_ws_origin_allowed(&spoof, &allowed));

        // Origin: null is blocked.
        let mut null_orig = HeaderMap::new();
        null_orig.insert(header::HOST, HeaderValue::from_static("127.0.0.1:9530"));
        null_orig.insert(header::ORIGIN, HeaderValue::from_static("null"));
        assert!(!is_ws_origin_allowed(&null_orig, &allowed));
    }

    #[test]
    fn client_guard_enforces_max_and_releases_on_drop() {
        let counter = Arc::new(AtomicUsize::new(0));
        let g1 = WsClientGuard::try_acquire(Arc::clone(&counter), 2).expect("slot 1");
        let g2 = WsClientGuard::try_acquire(Arc::clone(&counter), 2).expect("slot 2");
        assert!(WsClientGuard::try_acquire(Arc::clone(&counter), 2).is_none());
        drop(g1);
        let g3 = WsClientGuard::try_acquire(Arc::clone(&counter), 2).expect("slot freed");
        assert_eq!(counter.load(Ordering::Acquire), 2);
        drop(g2);
        drop(g3);
        assert_eq!(counter.load(Ordering::Acquire), 0);
    }
}
