//! Zero-dependency local HTTP/1.1 GET client for Honk (`127.0.0.1:9527`) and
//! optional Clash API (`127.0.0.1:9090`), strictly read-only with a 1.5s timeout.

use crate::state::{
    de_id_or_empty, de_id_vec_or_empty, de_opt_f64, de_opt_id, de_opt_string, de_str_vec_or_empty,
    de_string_or_default, de_u16_lenient, de_u64_lenient, de_vec_or_empty, read_string_bounded,
    read_trimmed, JsonFileCache, MaybeObj,
};
use serde::de::{self, DeserializeOwned, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{timeout, Duration};

pub const DEFAULT_HONK_ADDR: &str = "127.0.0.1:9527";
pub const DEFAULT_CLASH_ADDR: &str = "127.0.0.1:9090";
pub const HTTP_TIMEOUT: Duration = Duration::from_millis(1500);
const MAX_HTTP_BODY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum HonkError {
    #[error("http timeout")]
    Timeout,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed http response: {0}")]
    Malformed(String),
    #[error("http status {0}")]
    HttpStatus(u16),
    #[error("json parse error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone)]
pub struct ProxyEngineInfo {
    pub engine: String,
    pub label: String,
    pub api_addr: String,
    pub clash_addr: String,
    pub secret: String,
}

impl Default for ProxyEngineInfo {
    fn default() -> Self {
        Self {
            engine: "none".to_string(),
            label: "未启用".to_string(),
            api_addr: String::new(),
            clash_addr: String::new(),
            secret: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct HonkConnection {
    pub id: String,
    pub src_ip: String,
    pub src_port: u16,
    pub dst_ip: String,
    pub dst_port: u16,
    pub network: String,
    pub domain: String,
    pub outbound: String,
    pub node: String,
    pub up: u64,
    pub dn: u64,
    pub is_direct: bool,
    pub is_final: bool,
}

#[derive(Debug, Clone)]
pub struct HonkNodeHealth {
    pub id: String,
    pub name: String,
    pub protocol: Option<String>,
    pub latency_ms: Option<f64>,
    pub state: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HonkClient {
    state_dir: PathBuf,
    tmp_dir: PathBuf,
    cache: JsonFileCache,
}

impl HonkClient {
    pub fn new(state_dir: PathBuf, tmp_dir: PathBuf, cache: JsonFileCache) -> Self {
        Self {
            state_dir,
            tmp_dir,
            cache,
        }
    }

    /// Read Honk API secret without spawning any subprocess.
    pub fn read_secret(&self) -> String {
        if let Some(s) = read_trimmed(&self.state_dir.join("honk_secret.txt")) {
            if !s.is_empty() {
                return s;
            }
        }
        if let Some(doc) = self.cache.load(&self.tmp_dir.join("zora-proxy-engine.json")) {
            if let Some(s) = doc.get("secret").and_then(|v| v.as_str()) {
                let t = s.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            }
        }
        for dae_path in ["/etc/honk/inc/auth.dae", "/etc/honk/config.dae"] {
            if let Some(raw) = read_string_bounded(Path::new(dae_path), 128 * 1024) {
                if let Some(sec) = extract_dae_secret(&raw) {
                    return sec;
                }
            }
        }
        String::new()
    }

    /// Detect proxy engine strictly read-only from `/tmp/zora-proxy-engine.json` + local Honk probe.
    pub async fn detect_engine(&self) -> ProxyEngineInfo {
        let secret = self.read_secret();
        if let Some(doc) = self.cache.load(&self.tmp_dir.join("zora-proxy-engine.json")) {
            let engine = doc
                .get("engine")
                .and_then(|v| v.as_str())
                .unwrap_or("none")
                .to_string();
            let label = doc
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or(if engine == "none" { "未启用" } else { &engine })
                .to_string();
            let api_addr = doc
                .get("api")
                .and_then(|v| v.as_str())
                .map(normalize_host_port)
                .unwrap_or_default();
            let clash_addr = doc
                .get("clash_api")
                .and_then(|v| v.as_str())
                .map(normalize_host_port)
                .unwrap_or_default();
            let sec = doc
                .get("secret")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| secret.clone());
            if engine != "none" {
                return ProxyEngineInfo {
                    engine,
                    label,
                    api_addr: if api_addr.is_empty() {
                        DEFAULT_HONK_ADDR.to_string()
                    } else {
                        api_addr
                    },
                    clash_addr,
                    secret: sec,
                };
            }
        }

        // Fast local TCP/HTTP probe on 127.0.0.1:9527 if cache absent or says "none"
        if http_get_typed::<IgnoredAny>(DEFAULT_HONK_ADDR, "/api/v1/groups", &secret)
            .await
            .is_ok()
        {
            return ProxyEngineInfo {
                engine: "honk".to_string(),
                label: "Honk".to_string(),
                api_addr: DEFAULT_HONK_ADDR.to_string(),
                clash_addr: String::new(),
                secret,
            };
        }

        ProxyEngineInfo::default()
    }

    async fn fetch_nodes_typed(&self, info: &ProxyEngineInfo) -> Option<HonkNodesResp> {
        if info.engine != "honk" || info.api_addr.is_empty() {
            return None;
        }
        http_get_typed(&info.api_addr, "/api/v1/nodes", &info.secret)
            .await
            .ok()
    }

    async fn fetch_groups_typed(&self, info: &ProxyEngineInfo) -> Option<HonkGroupsResp> {
        if info.engine != "honk" || info.api_addr.is_empty() {
            return None;
        }
        http_get_typed(&info.api_addr, "/api/v1/groups", &info.secret)
            .await
            .ok()
    }

    /// Fetch node health list and map, plus group -> selected leaf node map.
    pub async fn fetch_nodes_and_groups(
        &self,
        info: &ProxyEngineInfo,
    ) -> (
        HashMap<String, HonkNodeHealth>,
        Vec<HonkNodeHealth>,
        HashMap<String, String>,
    ) {
        let mut by_name = HashMap::new();
        let mut list = Vec::new();
        let mut group_now = HashMap::new();

        if info.engine != "honk" || info.api_addr.is_empty() {
            return (by_name, list, group_now);
        }

        let (ndoc, gdoc) = tokio::join!(self.fetch_nodes_typed(info), self.fetch_groups_typed(info));

        let mut node_by_id: HashMap<String, String> = HashMap::new();
        if let Some(resp) = ndoc {
            for n in resp.nodes.into_iter().filter_map(|m| m.0) {
                let name = n.name.trim().to_string();
                if name.is_empty() || is_builtin_node(&name, n.protocol.as_deref().unwrap_or("")) {
                    continue;
                }
                if !n.id.is_empty() {
                    node_by_id.insert(n.id.clone(), name.clone());
                }
                let (latency_ms, state) = parse_honk_health(&n);
                if let std::collections::hash_map::Entry::Vacant(e) = by_name.entry(name) {
                    let rec = HonkNodeHealth {
                        id: n.id,
                        name: e.key().clone(),
                        protocol: n.protocol,
                        latency_ms,
                        state,
                    };
                    e.insert(rec.clone());
                    list.push(rec);
                }
            }
        }

        if let Some(HonkGroupsResp(groups)) = gdoc {
            let mut group_by_id: HashMap<String, &HonkGroupRaw> = HashMap::new();
            for g in &groups {
                if !g.id.is_empty() {
                    group_by_id.insert(g.id.clone(), g);
                }
            }
            for g in &groups {
                let gname = g.name.trim();
                if gname.is_empty() {
                    continue;
                }
                let sel_id = g
                    .selection
                    .0
                    .as_ref()
                    .and_then(|s| s.tcp_member_id.as_deref().or(s.udp_member_id.as_deref()))
                    .unwrap_or("");
                if !sel_id.is_empty() {
                    let leaf = resolve_honk_member(
                        &node_by_id,
                        &group_by_id,
                        sel_id,
                        "tcp",
                        0,
                        &mut HashSet::new(),
                    );
                    if !leaf.is_empty() {
                        group_now.insert(gname.to_string(), leaf);
                    }
                }
            }
        }

        (by_name, list, group_now)
    }

    /// Fetch live connections from Honk native API (joining Clash `/connections` on 4-tuple
    /// when configured, and resolving node/group names from `/api/v1/nodes` + `/api/v1/groups`).
    pub async fn fetch_connections(&self, info: &ProxyEngineInfo) -> Vec<HonkConnection> {
        if info.engine == "none" {
            return Vec::new();
        }
        if info.engine == "honk" && !info.api_addr.is_empty() {
            let conn_fut = http_get_typed::<HonkConnsResp>(
                &info.api_addr,
                "/api/v1/connections?limit=500&detail=full",
                &info.secret,
            );
            let clash_fut = async {
                if info.clash_addr.is_empty() {
                    None
                } else {
                    http_get_typed::<ClashConnsResp>(&info.clash_addr, "/connections", &info.secret)
                        .await
                        .ok()
                }
            };
            let (conn_res, clash_doc, ndoc, gdoc) = tokio::join!(
                conn_fut,
                clash_fut,
                self.fetch_nodes_typed(info),
                self.fetch_groups_typed(info),
            );
            let Ok(doc) = conn_res else {
                return Vec::new();
            };

            let mut node_by_id = HashMap::new();
            if let Some(resp) = ndoc {
                for n in resp.nodes.into_iter().filter_map(|m| m.0) {
                    if !n.id.is_empty() && !n.name.is_empty() {
                        node_by_id.insert(n.id, n.name);
                    }
                }
            }

            let groups = gdoc.map(|g| g.0).unwrap_or_default();
            let mut group_by_id: HashMap<String, &HonkGroupRaw> = HashMap::new();
            let mut group_by_lower: HashMap<String, &HonkGroupRaw> = HashMap::new();
            for g in &groups {
                if !g.id.is_empty() {
                    group_by_id.insert(g.id.clone(), g);
                }
                if !g.name.is_empty() {
                    group_by_lower.insert(g.name.to_ascii_lowercase(), g);
                }
            }

            let clash_map = build_clash_4tuple_map(clash_doc);
            let mut out = Vec::with_capacity(doc.tcp.len() + doc.udp.len());

            for (arr, default_net) in [(doc.tcp, "tcp"), (doc.udp, "udp")] {
                for c in arr.into_iter().filter_map(|m| m.0) {
                    let (src_ip, src_port) = split_host_port(&c.src);
                    let (dst_ip, dst_port) = split_host_port(&c.dst);
                    let net = c
                        .network
                        .as_deref()
                        .unwrap_or(default_net)
                        .to_ascii_lowercase();
                    let tuple_key = format!("{src_ip}:{src_port}|{dst_ip}:{dst_port}");
                    let cm = clash_map.get(&tuple_key);

                    let mut outbound = c.outbound;
                    if outbound.is_empty() {
                        if let Some(m) = cm {
                            outbound = m.group.clone();
                        }
                    }
                    let mut node = cm.map(|m| m.leaf.clone()).unwrap_or_default();

                    if !c.chain.is_empty() {
                        if outbound.is_empty() {
                            if let Some(g) = c.chain.first().and_then(|fid| group_by_id.get(fid)) {
                                if !g.name.is_empty() {
                                    outbound = g.name.clone();
                                }
                            }
                        }
                        if node.is_empty() {
                            for eid in c.chain.iter().rev() {
                                if let Some(nn) = node_by_id.get(eid) {
                                    node = nn.clone();
                                    break;
                                }
                            }
                            if node.is_empty() {
                                if let Some(lid) = c.chain.last() {
                                    node = resolve_honk_member(
                                        &node_by_id,
                                        &group_by_id,
                                        lid,
                                        &net,
                                        0,
                                        &mut HashSet::new(),
                                    );
                                }
                            }
                        }
                    }
                    if node.is_empty() && !outbound.is_empty() {
                        if let Some(g) = group_by_lower.get(&outbound.to_ascii_lowercase()) {
                            node = resolve_honk_member(
                                &node_by_id,
                                &group_by_id,
                                &g.id,
                                &net,
                                0,
                                &mut HashSet::new(),
                            );
                        }
                    }
                    if node.eq_ignore_ascii_case("block") {
                        node.clear();
                    }

                    let domain = if !c.domain.is_empty() {
                        c.domain
                    } else {
                        cm.map(|m| m.host.clone()).unwrap_or_default()
                    };
                    let rule = c
                        .rule
                        .or_else(|| cm.map(|m| m.rule.clone()))
                        .unwrap_or_default();

                    let is_direct = check_is_direct(&outbound, &node);
                    if is_direct && node.eq_ignore_ascii_case("direct") {
                        node.clear();
                    }
                    let is_final = check_is_final(&outbound, &rule);

                    out.push(HonkConnection {
                        id: c.id,
                        src_ip,
                        src_port,
                        dst_ip,
                        dst_port,
                        network: net,
                        domain,
                        outbound,
                        node,
                        up: c.upload_bytes,
                        dn: c.download_bytes,
                        is_direct,
                        is_final,
                    });
                }
            }
            return out;
        }

        // Clash-compatible fallback (OpenClash / sing-box)
        if !info.clash_addr.is_empty() {
            if let Ok(doc) =
                http_get_typed::<ClashConnsResp>(&info.clash_addr, "/connections", &info.secret)
                    .await
            {
                let mut out = Vec::with_capacity(doc.connections.len());
                for c in doc.connections.into_iter().filter_map(|m| m.0) {
                    let node = c.chains.first().cloned().unwrap_or_default();
                    let outbound = c.chains.last().cloned().unwrap_or_else(|| node.clone());
                    let (src_ip, src_port, dst_ip, dst_port, network, domain) = match c.metadata.0 {
                        Some(m) => {
                            let dom = if !m.host.is_empty() {
                                m.host
                            } else {
                                m.sniff_host
                            };
                            (
                                m.source_ip.unwrap_or_default(),
                                m.source_port,
                                m.destination_ip.unwrap_or_default(),
                                m.destination_port,
                                m.network.as_deref().unwrap_or("tcp").to_ascii_lowercase(),
                                dom,
                            )
                        }
                        None => (
                            String::new(),
                            0,
                            String::new(),
                            0,
                            "tcp".to_string(),
                            String::new(),
                        ),
                    };
                    out.push(HonkConnection {
                        id: c.id,
                        src_ip,
                        src_port,
                        dst_ip,
                        dst_port,
                        network,
                        domain,
                        is_direct: check_is_direct(&outbound, &node),
                        is_final: check_is_final(&outbound, &c.rule),
                        outbound,
                        node,
                        up: c.upload,
                        dn: c.download,
                    });
                }
                return out;
            }
        }

        Vec::new()
    }
}

/// Minimal pure-tokio HTTP/1.1 GET deserializing directly into a typed struct `T`
/// without building an intermediate `serde_json::Value` DOM.
pub async fn http_get_typed<T: DeserializeOwned>(
    addr: &str,
    path: &str,
    secret: &str,
) -> Result<T, HonkError> {
    let body = http_get_bytes(addr, path, secret, HTTP_TIMEOUT).await?;
    Ok(serde_json::from_slice(&body)?)
}

/// Minimal pure-tokio HTTP/1.1 GET returning parsed JSON (`1.5s` timeout, supports
/// `Content-Length`, `Transfer-Encoding: chunked`, and `Connection: close` EOF).
pub async fn http_get_json(addr: &str, path: &str, secret: &str) -> Result<Value, HonkError> {
    http_get_typed(addr, path, secret).await
}

pub async fn http_get_bytes(
    addr: &str,
    path: &str,
    secret: &str,
    dur: Duration,
) -> Result<Vec<u8>, HonkError> {
    let fut = async {
        let mut stream = TcpStream::connect(addr).await?;
        let mut req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
        if !secret.is_empty() {
            req.push_str(&format!("Authorization: Bearer {secret}\r\n"));
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).await?;

        let mut raw = Vec::with_capacity(8192);
        let mut buf = [0u8; 8192];
        loop {
            let n = stream.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            if raw.len() + n > MAX_HTTP_BODY_BYTES + 65536 {
                return Err(HonkError::Malformed("response exceeds 4MB limit".into()));
            }
            raw.extend_from_slice(&buf[..n]);
        }
        parse_http_response(&raw)
    };

    timeout(dur, fut).await.map_err(|_| HonkError::Timeout)?
}

/// Parse an HTTP/1.x response buffer into its decoded body bytes.
pub fn parse_http_response(raw: &[u8]) -> Result<Vec<u8>, HonkError> {
    let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err(HonkError::Malformed("missing header terminator".into()));
    };
    let hdr_bytes = &raw[..hdr_end];
    let body_raw = &raw[hdr_end + 4..];

    let hdr_str = std::str::from_utf8(hdr_bytes)
        .map_err(|_| HonkError::Malformed("non-utf8 headers".into()))?;
    let mut lines = hdr_str.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| HonkError::Malformed("empty status line".into()))?;
    let status_code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| HonkError::Malformed("invalid status code".into()))?;

    if !(200..300).contains(&status_code) {
        return Err(HonkError::HttpStatus(status_code));
    }

    let mut content_length: Option<usize> = None;
    let mut is_chunked = false;
    for line in lines {
        if let Some((name, val)) = line.split_once(':') {
            let lname = name.trim().to_ascii_lowercase();
            let lval = val.trim().to_ascii_lowercase();
            if lname == "transfer-encoding" && lval.contains("chunked") {
                is_chunked = true;
            } else if lname == "content-length" {
                content_length = lval.parse::<usize>().ok();
            }
        }
    }

    if is_chunked {
        decode_chunked(body_raw)
    } else if let Some(len) = content_length {
        if body_raw.len() < len {
            return Err(HonkError::Malformed("truncated Content-Length body".into()));
        }
        Ok(body_raw[..len].to_vec())
    } else {
        Ok(body_raw.to_vec())
    }
}

/// Decode HTTP/1.1 `Transfer-Encoding: chunked` body.
pub fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, HonkError> {
    let mut out = Vec::new();
    loop {
        let Some(crlf) = data.windows(2).position(|w| w == b"\r\n") else {
            return Err(HonkError::Malformed("missing chunk size CRLF".into()));
        };
        let size_line = std::str::from_utf8(&data[..crlf])
            .map_err(|_| HonkError::Malformed("non-utf8 chunk size".into()))?;
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(hex_part, 16)
            .map_err(|_| HonkError::Malformed(format!("bad chunk size: {hex_part}")))?;
        data = &data[crlf + 2..];
        if chunk_len == 0 {
            break;
        }
        if data.len() < chunk_len + 2 {
            return Err(HonkError::Malformed("truncated chunk payload".into()));
        }
        if out.len() + chunk_len > MAX_HTTP_BODY_BYTES {
            return Err(HonkError::Malformed("chunked body exceeds 4MB".into()));
        }
        out.extend_from_slice(&data[..chunk_len]);
        if &data[chunk_len..chunk_len + 2] != b"\r\n" {
            return Err(HonkError::Malformed("missing chunk trailing CRLF".into()));
        }
        data = &data[chunk_len + 2..];
    }
    Ok(out)
}

// ---------- Lean Typed Honk / Clash Response Structs (Zero Value DOM) ----------

#[derive(Default, Deserialize)]
struct HonkNodeHealthRaw {
    #[serde(default, deserialize_with = "de_opt_f64")]
    moving_avg_ms: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    avg10_ms: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    latency_ms: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    state: Option<String>,
}

#[derive(Default, Deserialize)]
struct HonkNodeRaw {
    #[serde(default, deserialize_with = "de_id_or_empty")]
    id: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    name: String,
    #[serde(default, deserialize_with = "de_opt_string")]
    protocol: Option<String>,
    #[serde(default, deserialize_with = "de_vec_or_empty")]
    health: Vec<MaybeObj<HonkNodeHealthRaw>>,
}

#[derive(Default, Deserialize)]
struct HonkNodesResp {
    #[serde(default, deserialize_with = "de_vec_or_empty")]
    nodes: Vec<MaybeObj<HonkNodeRaw>>,
}

#[derive(Default, Deserialize)]
struct HonkGroupSelectionRaw {
    #[serde(default, deserialize_with = "de_opt_id")]
    tcp_member_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_id")]
    udp_member_id: Option<String>,
}

#[derive(Default, Deserialize)]
struct HonkGroupRaw {
    #[serde(default, deserialize_with = "de_id_or_empty")]
    id: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    name: String,
    #[serde(default)]
    selection: MaybeObj<HonkGroupSelectionRaw>,
}

struct GroupVec(Vec<MaybeObj<HonkGroupRaw>>);

impl<'de> Deserialize<'de> for GroupVec {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        de_vec_or_empty(de).map(Self)
    }
}

/// Supports both `{ "groups": [...] }` and bare `[...]` from `/api/v1/groups`.
struct HonkGroupsResp(Vec<HonkGroupRaw>);

struct HonkGroupsRespVisitor;

impl<'de> Visitor<'de> for HonkGroupsRespVisitor {
    type Value = HonkGroupsResp;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a Honk groups object or array")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut out = Vec::new();
        while let Some(item) = seq.next_element::<MaybeObj<HonkGroupRaw>>()? {
            if let Some(g) = item.0 {
                out.push(g);
            }
        }
        Ok(HonkGroupsResp(out))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut out = Vec::new();
        while let Some(key) = map.next_key::<String>()? {
            if key == "groups" {
                let parsed: GroupVec = map.next_value()?;
                out = parsed.0.into_iter().filter_map(|m| m.0).collect();
            } else {
                let _: IgnoredAny = map.next_value()?;
            }
        }
        Ok(HonkGroupsResp(out))
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(HonkGroupsResp(Vec::new()))
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(HonkGroupsResp(Vec::new()))
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(HonkGroupsResp(Vec::new()))
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(HonkGroupsResp(Vec::new()))
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(HonkGroupsResp(Vec::new()))
    }
    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(HonkGroupsResp(Vec::new()))
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(HonkGroupsResp(Vec::new()))
    }
    fn visit_some<D: Deserializer<'de>>(self, de: D) -> Result<Self::Value, D::Error> {
        de.deserialize_any(self)
    }
}

impl<'de> Deserialize<'de> for HonkGroupsResp {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        de.deserialize_any(HonkGroupsRespVisitor)
    }
}

#[derive(Default, Deserialize)]
struct HonkConnRaw {
    #[serde(default, deserialize_with = "de_id_or_empty")]
    id: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    src: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    dst: String,
    #[serde(default, deserialize_with = "de_opt_string")]
    network: Option<String>,
    #[serde(default, deserialize_with = "de_string_or_default")]
    outbound: String,
    #[serde(default, deserialize_with = "de_id_vec_or_empty")]
    chain: Vec<String>,
    #[serde(default, deserialize_with = "de_string_or_default")]
    domain: String,
    #[serde(default, deserialize_with = "de_opt_string")]
    rule: Option<String>,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    upload_bytes: u64,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    download_bytes: u64,
}

#[derive(Default, Deserialize)]
struct HonkConnsResp {
    #[serde(default, deserialize_with = "de_vec_or_empty")]
    tcp: Vec<MaybeObj<HonkConnRaw>>,
    #[serde(default, deserialize_with = "de_vec_or_empty")]
    udp: Vec<MaybeObj<HonkConnRaw>>,
}

#[derive(Default, Deserialize)]
struct ClashMetadataRaw {
    #[serde(default, rename = "sourceIP", deserialize_with = "de_opt_string")]
    source_ip: Option<String>,
    #[serde(default, rename = "destinationIP", deserialize_with = "de_opt_string")]
    destination_ip: Option<String>,
    #[serde(default, rename = "sourcePort", deserialize_with = "de_u16_lenient")]
    source_port: u16,
    #[serde(
        default,
        rename = "destinationPort",
        deserialize_with = "de_u16_lenient"
    )]
    destination_port: u16,
    #[serde(default, deserialize_with = "de_string_or_default")]
    host: String,
    #[serde(default, rename = "sniffHost", deserialize_with = "de_string_or_default")]
    sniff_host: String,
    #[serde(default, deserialize_with = "de_opt_string")]
    network: Option<String>,
}

#[derive(Default, Deserialize)]
struct ClashConnRaw {
    #[serde(default, deserialize_with = "de_id_or_empty")]
    id: String,
    #[serde(default, deserialize_with = "de_str_vec_or_empty")]
    chains: Vec<String>,
    #[serde(default, deserialize_with = "de_string_or_default")]
    rule: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    upload: u64,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    download: u64,
    #[serde(default)]
    metadata: MaybeObj<ClashMetadataRaw>,
}

#[derive(Default, Deserialize)]
struct ClashConnsResp {
    #[serde(default, deserialize_with = "de_vec_or_empty")]
    connections: Vec<MaybeObj<ClashConnRaw>>,
}

// ---------- Internal Parsing Helpers ----------

struct ClashMeta {
    leaf: String,
    group: String,
    host: String,
    rule: String,
}

fn build_clash_4tuple_map(doc: Option<ClashConnsResp>) -> HashMap<String, ClashMeta> {
    let mut map = HashMap::new();
    let Some(resp) = doc else {
        return map;
    };
    for c in resp.connections.into_iter().filter_map(|m| m.0) {
        let Some(m) = c.metadata.0 else { continue };
        let Some(sip) = m.source_ip else {
            continue;
        };
        let Some(dip) = m.destination_ip else {
            continue;
        };
        let sp = m.source_port;
        let dp = m.destination_port;
        let host = if !m.host.is_empty() {
            m.host
        } else {
            m.sniff_host
        };
        let leaf = c.chains.first().cloned().unwrap_or_default();
        let group = c.chains.last().cloned().unwrap_or_default();
        map.insert(
            format!("{sip}:{sp}|{dip}:{dp}"),
            ClashMeta {
                leaf,
                group,
                host,
                rule: c.rule,
            },
        );
    }
    map
}

fn resolve_honk_member(
    node_by_id: &HashMap<String, String>,
    group_by_id: &HashMap<String, &HonkGroupRaw>,
    id: &str,
    net: &str,
    depth: usize,
    visited: &mut HashSet<String>,
) -> String {
    if id.is_empty() || depth > 8 || !visited.insert(id.to_string()) {
        return String::new();
    }
    if let Some(name) = node_by_id.get(id) {
        return name.clone();
    }
    if let Some(sel) = group_by_id.get(id).and_then(|g| g.selection.0.as_ref()) {
        let next_id = if net == "udp" {
            sel.udp_member_id
                .as_deref()
                .or(sel.tcp_member_id.as_deref())
        } else {
            sel.tcp_member_id
                .as_deref()
                .or(sel.udp_member_id.as_deref())
        };
        if let Some(nid) = next_id {
            if !nid.is_empty() {
                return resolve_honk_member(
                    node_by_id,
                    group_by_id,
                    nid,
                    net,
                    depth + 1,
                    visited,
                );
            }
        }
    }
    String::new()
}

fn parse_honk_health(n: &HonkNodeRaw) -> (Option<f64>, Option<String>) {
    let Some(h1) = n.health.first().and_then(|m| m.0.as_ref()) else {
        return (None, None);
    };
    let raw_ms = h1
        .moving_avg_ms
        .or(h1.avg10_ms)
        .or(h1.latency_ms)
        .filter(|ms| ms.is_finite() && *ms > 0.0)
        .map(|ms| (ms * 10.0).round() / 10.0);
    let state = h1
        .state
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (raw_ms, state)
}

fn is_builtin_node(name: &str, proto: &str) -> bool {
    let nl = name.to_ascii_lowercase();
    let pl = proto.to_ascii_lowercase();
    nl == "block" || nl == "direct" || pl == "block" || pl == "direct"
}

fn check_is_direct(outbound: &str, node: &str) -> bool {
    let obl = outbound.to_ascii_lowercase();
    let ndl = node.to_ascii_lowercase();
    obl == "direct"
        || obl == "autodirect"
        || ndl == "direct"
        || (obl == "d1rect" && (ndl.is_empty() || ndl == "direct"))
}

fn check_is_final(outbound: &str, rule: &str) -> bool {
    outbound.to_ascii_lowercase().contains("final") || rule.eq_ignore_ascii_case("match")
}

fn split_host_port(hp: &str) -> (String, u16) {
    let s = hp.trim();
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((ip, tail)) = rest.split_once(']') {
            let port = tail
                .strip_prefix(':')
                .and_then(|p| p.parse().ok())
                .unwrap_or(0);
            return (ip.to_string(), port);
        }
    }
    if let Some((ip, p)) = s.rsplit_once(':') {
        if let Ok(port) = p.parse::<u16>() {
            return (ip.to_string(), port);
        }
    }
    (s.to_string(), 0)
}

fn normalize_host_port(url: &str) -> String {
    let mut s = url.trim();
    if let Some(rest) = s.strip_prefix("http://") {
        s = rest;
    } else if let Some(rest) = s.strip_prefix("https://") {
        s = rest;
    }
    s = s.trim_end_matches('/');
    if s.is_empty() {
        return String::new();
    }
    if let Some(rest) = s.strip_prefix(':') {
        return format!("127.0.0.1:{rest}");
    }
    if let Some(rest) = s.strip_prefix("0.0.0.0:") {
        return format!("127.0.0.1:{rest}");
    }
    if let Some(rest) = s.strip_prefix("[::]:") {
        return format!("127.0.0.1:{rest}");
    }
    s.to_string()
}

fn extract_dae_secret(raw: &str) -> Option<String> {
    for line in raw.lines() {
        let t = line.trim();
        if let Some(pos) = t.find("secret:") {
            let rest = t[pos + 7..].trim();
            for quote in ['\'', '"'] {
                if let Some(inner) = rest.strip_prefix(quote) {
                    if let Some((val, _)) = inner.split_once(quote) {
                        if !val.is_empty() {
                            return Some(val.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}
