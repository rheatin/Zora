//! `zora-core`: Strictly read-only M1+M2 RPC dispatcher (64 read-only RPCs),
//! parameter compatibility layer, stat-keyed JSON file cache, and zero-dependency Honk HTTP/1.1 client.

pub mod honk;
pub mod netlink;
pub mod params;
pub mod rpc;
pub mod rpc_appid;
pub mod rpc_policy;
pub mod rpc_security;
pub mod rpc_system;
pub mod rpc_telemetry;
pub mod snapshot;
pub mod state;
pub mod wal;

pub use rpc::{ZoraConfig, ZoraDispatcher};
pub use snapshot::{SnapshotHub, SNAPSHOT_TTL};
pub use state::{MemoryCredibility, HARD_MEMORY_LIMIT_KB, SOFT_MEMORY_LIMIT_KB};
pub use wal::{WalConfig, WalStatus, WalStore};

use serde_json::{json, Map, Value};
use zora_ubus::{BlobMsgType, MethodSpec};

/// Hard-blocked internal-only RPCs that must NEVER be exposed over the external API.
pub const INTERNAL_ONLY_RPCS: &[&str] = &[
    "tick",
    "honkpoll",
    "qosrefresh",
    "wanpulsesample",
    "ouienrich",
    "feedrefreshdue",
    "ensure_dnsmasq",
    "exportfile",
    "logevent",
    "probe",
];

/// All 18 strictly read-only M1 RPCs implemented by `zorad`.
pub const M1_READ_ONLY_RPCS: &[&str] = &[
    "status",
    "capabilities",
    "syshealth",
    "ipv6get",
    "trafficlive",
    "liveflows",
    "proxymap",
    "modules_snapshot",
    "devicetimeline",
    "dashboard",
    "selfcheck",
    "feedlist",
    "feedpresets",
    "geoipstatus",
    "wgget",
    "tunnelsget",
    "list",
    "ebpfstats",
];

/// All 46 strictly read-only M2 RPCs implemented across the 5 modular M2 files.
pub const M2_READ_ONLY_RPCS: &[&str] = &[
    // Telemetry (7) — rpc_telemetry.rs
    "trafficseries",
    "trend",
    "devicetraffic",
    "wanpulse",
    "wanpulseseries",
    "proxyledger",
    "flows",
    // AppID (5) — rpc_appid.rs
    "applist",
    "appstats",
    "appendpoints",
    "devapps",
    "siglist",
    // Security / DNS / Ingress (7) — rpc_security.rs
    "dnsradar",
    "domainhits",
    "domainlist",
    "ingressradar",
    "iplist",
    "blockaudit",
    "loglist",
    // Policy / QoS / Access (12) — rpc_policy.rs
    "grouplist",
    "schedlist",
    "portlist",
    "portpresets",
    "qoslist",
    "gameqosget",
    "tagview",
    "wllist",
    "knownlist",
    "proxylist",
    "autoget",
    "autodirectview",
    // System / Storage / STUN / Update (15) — rpc_system.rs
    "storagestatus",
    "evloglist",
    "prefsget",
    "featuresget",
    "customiconsget",
    "iconsearch",
    "notifyget",
    "alertcfgget",
    "dailyreportpreview",
    "exportconfig",
    "adguardstatus",
    "stuncheck",
    "updatecheck",
    "updatestatus",
    "wallpaperget",
];

/// Known write/mutating RPCs (matching `root/usr/share/rpcd/acl.d/zora-core.json`).
/// In M1/M2 these are classified as write methods (`is_write_method == true`) and are not
/// implemented or allowed yet (reserved for M3).
pub const KNOWN_WRITE_RPCS: &[&str] = &[
    "block",
    "unblock",
    "unblock_all",
    "rename",
    "deviceiconset",
    "customiconset",
    "ipadd",
    "ipdel",
    "ipflush",
    "sync",
    "scan",
    "autoset",
    "schedadd",
    "schedset",
    "scheddel",
    "schedtoggle",
    "schedeval",
    "notifyadd",
    "notifydel",
    "notifytoggle",
    "notifyevents",
    "notifychannelset",
    "notifytest",
    "gameqosset",
    "expire",
    "groupadd",
    "groupdel",
    "groupset",
    "curfew",
    "portadd",
    "portdel",
    "porttoggle",
    "wladd",
    "wldel",
    "panic",
    "ipv6set",
    "porttemplate",
    "feedadd",
    "feeddel",
    "feedrefresh",
    "feedset",
    "importconfig",
    "knownadd",
    "proxyadd",
    "proxydel",
    "domainadd",
    "domaindel",
    "domainallow",
    "domainallowdel",
    "domaintoggle",
    "appdel",
    "qosadd",
    "qosdel",
    "sigadd",
    "sigdel",
    "sigrestore",
    "domaintogglelog",
    "importfile",
    "fix",
    "wgadd",
    "wgdel",
    "wgservice",
    "wgset",
    "wgpeerips",
    "wgrename",
    "limitset",
    "limitdel",
    "trafficreset",
    "alertcfgset",
    "dailyreporttest",
    "prefsset",
    "appseed",
    "proxybudgetset",
    "proxyselect",
    "autodirectact",
    "updateapply",
    "wallpaperrefresh",
    "evlogclear",
    "evlogdebug",
    "proxyledgerprune",
    "storageclean",
    "storagepolicyset",
    "wallpaperupload",
    "domainpause",
    "featuresset",
    "geoipset",
    "geoipdownload",
    "geoipdel",
];

/// Returns `true` if `method` is in the hard-blocked internal-only list.
pub fn is_internal_only_rpc(method: &str) -> bool {
    INTERNAL_ONLY_RPCS.contains(&method)
}

/// Returns `true` if `method` is one of the 18 M1 read-only RPCs.
pub fn is_m1_rpc(method: &str) -> bool {
    M1_READ_ONLY_RPCS.contains(&method)
}

/// Returns `true` if `method` is one of the 46 M2 read-only RPCs.
pub fn is_m2_rpc(method: &str) -> bool {
    M2_READ_ONLY_RPCS.contains(&method)
}

/// Returns `true` if `method` is one of the 64 read-only RPCs (18 M1 + 46 M2).
pub fn is_read_only_rpc(method: &str) -> bool {
    is_m1_rpc(method) || is_m2_rpc(method)
}

/// External API allowlist + hard blocklist.
/// Always returns `false` for all 10 `INTERNAL_ONLY_RPCS` and all 88 `KNOWN_WRITE_RPCS`,
/// and `true` for all 64 M1+M2 read-only RPCs.
pub fn is_allowed_external(method: &str) -> bool {
    if is_internal_only_rpc(method) {
        return false;
    }
    is_read_only_rpc(method)
}

/// Read/write RPC classification.
/// All 64 M1+M2 read-only RPCs return `false`; known M3 mutating RPCs return `true`.
pub fn is_write_method(method: &str) -> bool {
    if is_read_only_rpc(method) {
        return false;
    }
    KNOWN_WRITE_RPCS.contains(&method)
}

/// Returns `MethodSpec` definitions for all 64 M1+M2 read-only ubus methods with exact v3
/// `IDX.RPC_SCHEMA` parameter names.
pub fn ubus_method_specs() -> Vec<MethodSpec> {
    let s = |name: &str| (name.to_string(), BlobMsgType::String);
    vec![
        // M1 Read-Only Core (18)
        MethodSpec::new("status", vec![]),
        MethodSpec::new("capabilities", vec![]),
        MethodSpec::new("syshealth", vec![]),
        MethodSpec::new("ipv6get", vec![]),
        MethodSpec::new(
            "trafficlive",
            vec![
                s("range"),
                s("day"),
                s("start_at"),
                s("end_at"),
                s("start_ts"),
                s("end_ts"),
            ],
        ),
        MethodSpec::new("liveflows", vec![s("limit"), s("mode"), s("ip")]),
        MethodSpec::new("proxymap", vec![]),
        MethodSpec::new("modules_snapshot", vec![s("wants")]),
        MethodSpec::new("devicetimeline", vec![]),
        MethodSpec::new("dashboard", vec![]),
        MethodSpec::new("selfcheck", vec![]),
        MethodSpec::new("feedlist", vec![]),
        MethodSpec::new("feedpresets", vec![]),
        MethodSpec::new("geoipstatus", vec![]),
        MethodSpec::new("wgget", vec![]),
        MethodSpec::new("tunnelsget", vec![]),
        MethodSpec::new("list", vec![s("probe")]),
        MethodSpec::new("ebpfstats", vec![]),
        // M2 Telemetry (7)
        MethodSpec::new(
            "trafficseries",
            vec![s("span"), s("start_ts"), s("end_ts"), s("max_points")],
        ),
        MethodSpec::new("trend", vec![]),
        MethodSpec::new("devicetraffic", vec![s("ip"), s("day")]),
        MethodSpec::new("wanpulse", vec![]),
        MethodSpec::new(
            "wanpulseseries",
            vec![s("span"), s("start_ts"), s("end_ts"), s("max_points")],
        ),
        MethodSpec::new("proxyledger", vec![s("range"), s("show_stale")]),
        MethodSpec::new("flows", vec![]),
        // M2 AppID (5)
        MethodSpec::new("applist", vec![]),
        MethodSpec::new("appstats", vec![s("range")]),
        MethodSpec::new("appendpoints", vec![s("app"), s("ip"), s("mac")]),
        MethodSpec::new("devapps", vec![s("ip"), s("mac"), s("range")]),
        MethodSpec::new("siglist", vec![s("name")]),
        // M2 Security / DNS / Ingress (7)
        MethodSpec::new("dnsradar", vec![s("range")]),
        MethodSpec::new("domainhits", vec![s("limit"), s("range")]),
        MethodSpec::new("domainlist", vec![s("q"), s("limit")]),
        MethodSpec::new("ingressradar", vec![]),
        MethodSpec::new("iplist", vec![s("limit"), s("cat")]),
        MethodSpec::new("blockaudit", vec![s("limit")]),
        MethodSpec::new("loglist", vec![s("limit")]),
        // M2 Policy / QoS / Access (12)
        MethodSpec::new("grouplist", vec![]),
        MethodSpec::new("schedlist", vec![]),
        MethodSpec::new("portlist", vec![]),
        MethodSpec::new("portpresets", vec![]),
        MethodSpec::new("qoslist", vec![]),
        MethodSpec::new("gameqosget", vec![]),
        MethodSpec::new("tagview", vec![]),
        MethodSpec::new("wllist", vec![]),
        MethodSpec::new("knownlist", vec![]),
        MethodSpec::new("proxylist", vec![]),
        MethodSpec::new("autoget", vec![]),
        MethodSpec::new("autodirectview", vec![]),
        // M2 System / Storage / STUN / Update (15)
        MethodSpec::new("storagestatus", vec![]),
        MethodSpec::new("evloglist", vec![s("level"), s("source"), s("q"), s("limit")]),
        MethodSpec::new("prefsget", vec![]),
        MethodSpec::new("featuresget", vec![]),
        MethodSpec::new("customiconsget", vec![]),
        MethodSpec::new("iconsearch", vec![s("q"), s("limit")]),
        MethodSpec::new("notifyget", vec![]),
        MethodSpec::new("alertcfgget", vec![]),
        MethodSpec::new("dailyreportpreview", vec![s("report_opts")]),
        MethodSpec::new("exportconfig", vec![]),
        MethodSpec::new("adguardstatus", vec![]),
        MethodSpec::new("stuncheck", vec![]),
        MethodSpec::new("updatecheck", vec![s("force")]),
        MethodSpec::new("updatestatus", vec![]),
        MethodSpec::new("wallpaperget", vec![]),
    ]
}

/// Build the JSON schema descriptor returned by `GET /api/v1/schema`.
pub fn rpc_schema_json() -> Value {
    let mut methods = Map::new();
    for spec in ubus_method_specs() {
        let mut params = Map::new();
        for (pname, ptype) in spec.params {
            let tname = match ptype {
                BlobMsgType::String => "string",
                BlobMsgType::Int32 | BlobMsgType::Int64 | BlobMsgType::Int16 => "integer",
                BlobMsgType::Int8 => "boolean",
                BlobMsgType::Double => "number",
                BlobMsgType::Array => "array",
                BlobMsgType::Table => "object",
                BlobMsgType::Unspec => "any",
            };
            params.insert(pname, Value::String(tname.to_string()));
        }
        methods.insert(
            spec.name.clone(),
            json!({
                "read_only": !is_write_method(&spec.name),
                "params": Value::Object(params),
            }),
        );
    }
    json!({
        "success": true,
        "engine": "zorad-v4-m2",
        "milestone": "M2",
        "read_only": true,
        "read_only_count": 64,
        "methods": Value::Object(methods),
    })
}
