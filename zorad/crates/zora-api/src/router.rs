use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, DefaultBodyLimit, FromRequestParts, Path as AxumPath, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, Method, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tower_http::services::ServeDir;

use crate::auth::{
    extract_bearer_token, AuthError, AuthRateLimiter, TokenScope, TokenStore, WsTicketStore,
    DEFAULT_TOKENS_PATH,
};
use crate::ws::ws_handler;
use crate::{ApiError, RpcDispatcher};

pub const DEFAULT_BIND_ADDR: &str = "127.0.0.1:9530";
pub const DEFAULT_CONFIG_PATH: &str = "/etc/zora/api_config.json";
pub const DEFAULT_MAX_WS_CLIENTS: usize = 16;
pub const DEFAULT_WS_BROADCAST_INTERVAL_MS: u64 = 1000;
pub const DEFAULT_WS_BROADCAST_CAPACITY: usize = 32;

pub const SERVICE_NAME: &str = "zorad";
pub const SERVICE_VERSION: &str = "4.0.0-m1";

const MAX_RPC_BODY_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApiConfigFile {
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    #[serde(default)]
    pub bind_addr: Option<String>,
    #[serde(default)]
    pub max_ws_clients: Option<usize>,
}

impl ApiConfigFile {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ApiError> {
        match std::fs::read_to_string(path.as_ref()) {
            Ok(raw) => {
                if raw.trim().is_empty() {
                    return Ok(Self::default());
                }
                serde_json::from_str(&raw)
                    .map_err(|e| ApiError::Config(format!("invalid api_config.json: {e}")))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(ApiError::Io(err)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ApiConfig {
    pub bind_addr: SocketAddr,
    pub tokens_path: PathBuf,
    pub config_path: PathBuf,
    pub allowed_origins: Vec<String>,
    pub max_ws_clients: usize,
    pub web_dir: Option<PathBuf>,
    pub ws_broadcast_interval_ms: u64,
    pub ws_broadcast_capacity: usize,
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 9530)),
            tokens_path: PathBuf::from(DEFAULT_TOKENS_PATH),
            config_path: PathBuf::from(DEFAULT_CONFIG_PATH),
            allowed_origins: Vec::new(),
            max_ws_clients: DEFAULT_MAX_WS_CLIENTS,
            web_dir: None,
            ws_broadcast_interval_ms: DEFAULT_WS_BROADCAST_INTERVAL_MS,
            ws_broadcast_capacity: DEFAULT_WS_BROADCAST_CAPACITY,
        }
    }
}

/// Normalizes configured CORS/WS origins and strips `"*"` so wildcard ACAO can never be emitted.
pub(crate) fn normalize_origins(origins: Vec<String>) -> Vec<String> {
    origins
        .into_iter()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty() && s != "*")
        .collect()
}

/// Peer IP extractor that reads `ConnectInfo<SocketAddr>` when served over TCP and falls back to
/// `127.0.0.1` for in-process `Router::oneshot` tests.
#[derive(Debug, Clone, Copy)]
pub struct PeerIp(pub IpAddr);

impl<S> FromRequestParts<S> for PeerIp
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip())
            .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        Ok(Self(ip))
    }
}

pub struct ApiState {
    pub dispatcher: Arc<dyn RpcDispatcher>,
    pub tokens: Arc<TokenStore>,
    pub tickets: Arc<WsTicketStore>,
    pub rate_limiter: Arc<AuthRateLimiter>,
    pub allowed_origins: Vec<String>,
    pub ws_tx: broadcast::Sender<String>,
    pub ws_clients: Arc<AtomicUsize>,
    pub max_ws_clients: usize,
}

impl ApiState {
    pub fn new(
        dispatcher: Arc<dyn RpcDispatcher>,
        tokens: Arc<TokenStore>,
        allowed_origins: Vec<String>,
        ws_tx: broadcast::Sender<String>,
        max_ws_clients: usize,
    ) -> Self {
        Self {
            dispatcher,
            tokens,
            tickets: Arc::new(WsTicketStore::new()),
            rate_limiter: Arc::new(AuthRateLimiter::new()),
            allowed_origins: normalize_origins(allowed_origins),
            ws_tx,
            ws_clients: Arc::new(AtomicUsize::new(0)),
            max_ws_clients: max_ws_clients.max(1),
        }
    }
}

pub fn build_router(state: Arc<ApiState>, web_dir: Option<PathBuf>) -> Router {
    let api_routes = Router::new()
        .route("/health", get(health_handler))
        .route("/schema", get(schema_handler))
        .route("/rpc/{method}", post(rpc_handler))
        .route("/ws-ticket", post(ws_ticket_handler))
        .route("/ws", get(ws_handler))
        .fallback(api_not_found)
        .layer(DefaultBodyLimit::max(MAX_RPC_BODY_BYTES));

    let mut app = Router::new()
        .nest("/api/v1", api_routes)
        .with_state(Arc::clone(&state));

    if let Some(dir) = web_dir {
        app = app.fallback_service(ServeDir::new(dir));
    }

    app.layer(middleware::from_fn_with_state(state, cors_middleware))
}

pub(crate) fn json_error(status: StatusCode, message: impl Into<String>) -> Response {
    let body = json!({
        "success": false,
        "error": message.into(),
    });
    (status, Json(body)).into_response()
}

pub(crate) fn retry_after_429(retry_after_secs: u64) -> Response {
    let mut resp = json_error(
        StatusCode::TOO_MANY_REQUESTS,
        "too many failed authentication attempts",
    );
    if let Ok(val) = HeaderValue::from_str(&retry_after_secs.to_string()) {
        resp.headers_mut().insert(header::RETRY_AFTER, val);
    }
    resp
}

fn unauthorized_401(message: &'static str) -> Response {
    let mut resp = json_error(StatusCode::UNAUTHORIZED, message);
    resp.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Bearer"),
    );
    resp
}

fn authenticate_bearer(
    state: &ApiState,
    peer_ip: IpAddr,
    headers: &HeaderMap,
) -> Result<TokenScope, Response> {
    if state.rate_limiter.is_limited(peer_ip) {
        return Err(retry_after_429(state.rate_limiter.window_secs()));
    }

    let Some(token) = extract_bearer_token(headers) else {
        state.rate_limiter.record_failure(peer_ip);
        return Err(unauthorized_401("missing or invalid Authorization Bearer token"));
    };

    let Some(record) = state.tokens.verify(token) else {
        state.rate_limiter.record_failure(peer_ip);
        return Err(unauthorized_401("invalid Bearer token"));
    };

    Ok(record.scope)
}

async fn health_handler() -> impl IntoResponse {
    Json(json!({
        "ok": true,
        "service": SERVICE_NAME,
        "version": SERVICE_VERSION,
    }))
}

async fn schema_handler(
    State(state): State<Arc<ApiState>>,
    PeerIp(peer_ip): PeerIp,
    headers: HeaderMap,
) -> Response {
    if let Err(resp) = authenticate_bearer(&state, peer_ip, &headers) {
        return resp;
    }
    (StatusCode::OK, Json(state.dispatcher.schema())).into_response()
}

async fn rpc_handler(
    State(state): State<Arc<ApiState>>,
    PeerIp(peer_ip): PeerIp,
    headers: HeaderMap,
    AxumPath(method): AxumPath<String>,
    body: Bytes,
) -> Response {
    let scope = match authenticate_bearer(&state, peer_ip, &headers) {
        Ok(scope) => scope,
        Err(resp) => return resp,
    };

    if !state.dispatcher.is_allowed_external(&method) {
        return json_error(
            StatusCode::FORBIDDEN,
            format!("RPC method '{method}' is not allowed over external API"),
        );
    }

    if state.dispatcher.is_write_method(&method) && scope == TokenScope::Readonly {
        return json_error(
            StatusCode::FORBIDDEN,
            "readonly token cannot invoke write RPC",
        );
    }

    let params = if body.iter().all(|b| b.is_ascii_whitespace()) {
        json!({})
    } else {
        match serde_json::from_slice::<Value>(&body) {
            Ok(val) if val.is_object() => val,
            Ok(_) => {
                return json_error(
                    StatusCode::BAD_REQUEST,
                    "request body must be a JSON object",
                );
            }
            Err(_) => {
                return json_error(StatusCode::BAD_REQUEST, "invalid JSON request body");
            }
        }
    };

    match state.dispatcher.dispatch(&method, params).await {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(err) => {
            let status = if (400..600).contains(&err.code) {
                StatusCode::from_u16(err.code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            json_error(status, err.message)
        }
    }
}

async fn ws_ticket_handler(
    State(state): State<Arc<ApiState>>,
    PeerIp(peer_ip): PeerIp,
    headers: HeaderMap,
) -> Response {
    let scope = match authenticate_bearer(&state, peer_ip, &headers) {
        Ok(scope) => scope,
        Err(resp) => return resp,
    };

    match state.tickets.issue(scope) {
        Ok((ticket, expires_in)) => (
            StatusCode::OK,
            Json(json!({
                "ticket": ticket,
                "expires_in": expires_in,
            })),
        )
            .into_response(),
        Err(AuthError::TicketCapacityExceeded) => json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "too many pending WebSocket tickets",
        ),
        Err(_) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed to issue WebSocket ticket",
        ),
    }
}

async fn api_not_found() -> Response {
    json_error(StatusCode::NOT_FOUND, "API endpoint not found")
}

/// Strict CORS middleware: never emits `*`, echoes only exact whitelisted origins with
/// `Vary: Origin`, and answers `OPTIONS` preflight with `204 No Content`.
async fn cors_middleware(
    State(state): State<Arc<ApiState>>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let matched_origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|orig| !orig.is_empty() && *orig != "*")
        .and_then(|orig| {
            state
                .allowed_origins
                .iter()
                .find(|allowed| allowed.as_str() == orig)
                .cloned()
        });

    if req.method() == Method::OPTIONS {
        let mut resp = Response::builder()
            .status(StatusCode::NO_CONTENT)
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::NO_CONTENT.into_response());
        append_vary_origin(resp.headers_mut());
        if let Some(origin) = matched_origin {
            apply_cors_headers(resp.headers_mut(), &origin, true);
        }
        return resp;
    }

    let mut resp = next.run(req).await;
    append_vary_origin(resp.headers_mut());
    if let Some(origin) = matched_origin {
        apply_cors_headers(resp.headers_mut(), &origin, false);
    }
    resp
}

fn apply_cors_headers(headers: &mut HeaderMap, origin: &str, is_preflight: bool) {
    if let Ok(val) = HeaderValue::from_str(origin) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, val);
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Authorization, Content-Type"),
        );
        if is_preflight {
            headers.insert(
                header::ACCESS_CONTROL_MAX_AGE,
                HeaderValue::from_static("600"),
            );
        }
    }
}

fn append_vary_origin(headers: &mut HeaderMap) {
    match headers.get(header::VARY).and_then(|v| v.to_str().ok()) {
        Some(existing) => {
            let has_origin = existing
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("origin"));
            if !has_origin {
                let merged = format!("{existing}, Origin");
                if let Ok(val) = HeaderValue::from_str(&merged) {
                    headers.insert(header::VARY, val);
                }
            }
        }
        None => {
            headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RpcDispatchError;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    struct MockDispatcher;

    #[async_trait::async_trait]
    impl RpcDispatcher for MockDispatcher {
        fn schema(&self) -> Value {
            json!({
                "methods": ["selfcheck", "ipblock"],
            })
        }

        fn is_allowed_external(&self, method: &str) -> bool {
            matches!(method, "selfcheck" | "ipblock")
        }

        fn is_write_method(&self, method: &str) -> bool {
            matches!(method, "ipblock")
        }

        async fn dispatch(
            &self,
            method: &str,
            params: Value,
        ) -> Result<Value, RpcDispatchError> {
            Ok(json!({
                "success": true,
                "method": method,
                "params": params,
            }))
        }

        async fn ws_snapshot(&self) -> Value {
            json!({ "ok": true })
        }
    }

    struct TestFixture {
        app: Router,
        state: Arc<ApiState>,
        ro_token: String,
        admin_token: String,
    }

    fn make_fixture(allowed_origins: Vec<String>) -> TestFixture {
        let ro = TokenStore::generate_token("ro", TokenScope::Readonly).expect("ro token");
        let admin = TokenStore::generate_token("admin", TokenScope::Admin).expect("admin token");
        let store = Arc::new(TokenStore::from_records(vec![
            ro.record.clone(),
            admin.record.clone(),
        ]));
        let (ws_tx, _) = broadcast::channel(16);
        let state = Arc::new(ApiState::new(
            Arc::new(MockDispatcher),
            store,
            allowed_origins,
            ws_tx,
            16,
        ));
        let app = build_router(Arc::clone(&state), None);
        TestFixture {
            app,
            state,
            ro_token: ro.raw_token,
            admin_token: admin.raw_token,
        }
    }

    async fn read_json(resp: Response) -> Value {
        let bytes = resp
            .into_body()
            .collect()
            .await
            .expect("collect body")
            .to_bytes();
        serde_json::from_slice(&bytes).expect("valid json body")
    }

    #[tokio::test]
    async fn health_is_public_and_minimal() {
        let fx = make_fixture(vec![]);
        let req = Request::builder()
            .method(Method::GET)
            .uri("/api/v1/health")
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json(resp).await;
        assert_eq!(body["ok"], json!(true));
        assert_eq!(body["service"], json!("zorad"));
        assert_eq!(body["version"], json!("4.0.0-m1"));
    }

    #[tokio::test]
    async fn rpc_auth_scope_and_internal_allowlist_enforcement() {
        let fx = make_fixture(vec![]);

        // 1. Missing token -> 401
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/rpc/selfcheck")
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 2. Invalid token -> 401
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/rpc/selfcheck")
            .header(header::AUTHORIZATION, "Bearer zora_tok_invalid")
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 3. Readonly token calling write method -> 403
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/rpc/ipblock")
            .header(header::AUTHORIZATION, format!("Bearer {}", fx.ro_token))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"ip":"1.2.3.4"}"#))
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        let body = read_json(resp).await;
        assert_eq!(body["success"], json!(false));

        // 4. Any token (even admin) calling blocked internal methods (tick, honkpoll) -> 403
        for internal in ["tick", "honkpoll"] {
            let req = Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/rpc/{internal}"))
                .header(header::AUTHORIZATION, format!("Bearer {}", fx.admin_token))
                .body(Body::empty())
                .unwrap();
            let resp = fx.app.clone().oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::FORBIDDEN, "method {internal}");
        }

        // 5. Valid readonly token calling read method -> 200 (both empty and JSON object body)
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/rpc/selfcheck")
            .header(header::AUTHORIZATION, format!("Bearer {}", fx.ro_token))
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json(resp).await;
        assert_eq!(body["success"], json!(true));
        assert_eq!(body["method"], json!("selfcheck"));
        assert_eq!(body["params"], json!({}));

        // 6. Admin token calling write method with JSON object -> 200
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/rpc/ipblock")
            .header(header::AUTHORIZATION, format!("Bearer {}", fx.admin_token))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"ip":"1.2.3.4"}"#))
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json(resp).await;
        assert_eq!(body["params"]["ip"], json!("1.2.3.4"));

        // 7. GET /api/v1/schema requires valid Bearer token
        let req = Request::builder()
            .method(Method::GET)
            .uri("/api/v1/schema")
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        let req = Request::builder()
            .method(Method::GET)
            .uri("/api/v1/schema")
            .header(header::AUTHORIZATION, format!("Bearer {}", fx.ro_token))
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json(resp).await;
        assert_eq!(body["methods"], json!(["selfcheck", "ipblock"]));
    }

    #[tokio::test]
    async fn rate_limiter_returns_429_on_eleventh_attempt() {
        let fx = make_fixture(vec![]);

        for i in 0..10 {
            let req = Request::builder()
                .method(Method::POST)
                .uri("/api/v1/rpc/selfcheck")
                .header(header::AUTHORIZATION, "Bearer zora_tok_bad")
                .body(Body::empty())
                .unwrap();
            let resp = fx.app.clone().oneshot(req).await.unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "attempt {} should be 401",
                i + 1
            );
        }

        // 11th attempt must be rejected with 429 Too Many Requests.
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/rpc/selfcheck")
            .header(header::AUTHORIZATION, format!("Bearer {}", fx.ro_token))
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    }

    #[tokio::test]
    async fn cors_strict_origin_whitelist_and_preflight() {
        // Even if "*" were supplied, normalize_origins strips it.
        let fx = make_fixture(vec![
            "*".to_string(),
            "https://panel.example.com".to_string(),
        ]);

        // Unallowed origin receives NO Access-Control-Allow-Origin header.
        let req = Request::builder()
            .method(Method::GET)
            .uri("/api/v1/health")
            .header(header::ORIGIN, "https://evil.example")
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none());

        // Whitelisted origin gets exact echo + Vary: Origin.
        let req = Request::builder()
            .method(Method::GET)
            .uri("/api/v1/health")
            .header(header::ORIGIN, "https://panel.example.com")
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("https://panel.example.com")
        );
        assert_eq!(
            resp.headers()
                .get(header::VARY)
                .and_then(|v| v.to_str().ok()),
            Some("Origin")
        );

        // OPTIONS preflight for whitelisted origin -> 204 + exact ACAO + Vary: Origin.
        let req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/api/v1/rpc/selfcheck")
            .header(header::ORIGIN, "https://panel.example.com")
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            resp.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("https://panel.example.com")
        );
        assert_eq!(
            resp.headers()
                .get(header::VARY)
                .and_then(|v| v.to_str().ok()),
            Some("Origin")
        );
    }

    #[tokio::test]
    async fn ws_security_rejects_query_token_bad_origin_and_enforces_single_use_ticket() {
        let fx = make_fixture(vec!["https://panel.example.com".to_string()]);

        // 1. ?token= in query string must be rejected with 400 Bad Request.
        let req = Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/ws?token={}", fx.ro_token))
            .header(header::HOST, "127.0.0.1:9530")
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        // 2. Bad Origin header on /api/v1/ws must be rejected with 403 Forbidden (anti-CSWSH).
        let req = Request::builder()
            .method(Method::GET)
            .uri("/api/v1/ws")
            .header(header::HOST, "127.0.0.1:9530")
            .header(header::ORIGIN, "https://evil.example")
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        // 3. POST /api/v1/ws-ticket issues a single-use ticket (expires_in=30) that succeeds once
        // and fails on second consume.
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/ws-ticket")
            .header(header::AUTHORIZATION, format!("Bearer {}", fx.ro_token))
            .body(Body::empty())
            .unwrap();
        let resp = fx.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json(resp).await;
        assert_eq!(body["expires_in"], json!(30));
        let ticket = body["ticket"].as_str().expect("ticket string");
        assert!(!ticket.is_empty());

        assert_eq!(fx.state.tickets.consume(ticket), Some(TokenScope::Readonly));
        assert_eq!(fx.state.tickets.consume(ticket), None);
    }
}
