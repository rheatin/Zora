//! `zora-core`: Strictly read-only M1 RPC dispatcher, parameter compatibility layer,
//! stat-keyed JSON file cache, and zero-dependency Honk HTTP/1.1 client.

pub mod honk;
pub mod netlink;
pub mod params;
pub mod rpc;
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

/// Known write/mutating RPCs (matching `root/usr/share/rpcd/acl.d/zora-core.json`).
/// In M1 these are classified as write methods (`is_write_method == true`) and are not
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

/// External API allowlist + hard blocklist.
/// Always returns `false` for all 10 `INTERNAL_ONLY_RPCS`, and `true` for the 18 M1 RPCs.
pub fn is_allowed_external(method: &str) -> bool {
    if is_internal_only_rpc(method) {
        return false;
    }
    is_m1_rpc(method)
}

/// Read/write RPC classification.
/// All 18 M1 RPCs return `false`; known M3 mutating RPCs return `true`.
pub fn is_write_method(method: &str) -> bool {
    if is_m1_rpc(method) {
        return false;
    }
    KNOWN_WRITE_RPCS.contains(&method)
}

/// Returns `MethodSpec` definitions for all 18 M1 ubus methods with accurate parameter types.
pub fn ubus_method_specs() -> Vec<MethodSpec> {
    let s = |name: &str| (name.to_string(), BlobMsgType::String);
    vec![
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
        "engine": "zorad-v4-m1",
        "read_only": true,
        "methods": Value::Object(methods),
    })
}
