//! Pure-Rust Aya TCX loader, interface safety filter, and in-memory DNS cache.
//!
//! Safety guarantees:
//! - Hard-rejects `lo`, `pppoe-wan`, `pppoe-*`, `ifb-*`, `dae*`, `sit*`, `teql*`,
//!   and any bridge slave port (`/sys/class/net/<iface>/master` exists).
//! - Classifies `ARPHRD_ETHER` (type=1) as L2 and `ARPHRD_NONE` (type=65534) as L3.
//! - Uses TCX `LinkOrder::first()` (`BPF_F_BEFORE`) on Linux 6.6+ without ever
//!   creating a `clsact` qdisc.
//! - Gracefully degrades (`active: false`, `degraded_reason: Some(...)`) when
//!   disabled, missing BTF, missing `.bpf.o`, or lacking kernel/permission support.
//! - Keeps DNS samples strictly in memory in M1 (never writes `/tmp/zora-dns-ips.json`).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tracing::warn;

use crate::dns::DnsParsed;

const ARPHRD_ETHER: u16 = 1;
const ARPHRD_NONE: u16 = 65534;

const DEFAULT_DNS_CACHE_MAX: usize = 4096;
const DEFAULT_DNS_TTL_SECS: u64 = 86_400;

#[cfg(zora_has_ebpf_obj)]
mod embedded {
    #[repr(C, align(32))]
    struct Aligned<T: ?Sized>(T);

    static DATA: &Aligned<[u8]> = &Aligned(*include_bytes!(concat!(
        env!("OUT_DIR"),
        "/zora_tcx.bpf.o"
    )));

    pub fn bytes() -> &'static [u8] {
        &DATA.0
    }
}

#[cfg(not(zora_has_ebpf_obj))]
mod embedded {
    pub fn bytes() -> &'static [u8] {
        &[]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IfaceMode {
    L2,
    L3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EbpfConfig {
    pub enabled: bool,
    /// Explicit interface names to inspect. Empty = auto-discover safe L2/L3 interfaces.
    pub interfaces: Vec<String>,
    pub attach_ingress: bool,
    pub attach_egress: bool,
    pub dns_cache_max: usize,
    pub dns_ttl_secs: u64,
    pub sys_net_dir: PathBuf,
    pub btf_path: PathBuf,
}

impl Default for EbpfConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            interfaces: Vec::new(),
            attach_ingress: true,
            attach_egress: true,
            dns_cache_max: DEFAULT_DNS_CACHE_MAX,
            dns_ttl_secs: DEFAULT_DNS_TTL_SECS,
            sys_net_dir: PathBuf::from("/sys/class/net"),
            btf_path: PathBuf::from("/sys/kernel/btf/vmlinux"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachedIface {
    pub name: String,
    pub mode: IfaceMode,
    pub ingress: bool,
    pub egress: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpByteCounter {
    pub ip: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_pkts: u64,
    pub tx_pkts: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsSample {
    pub ip: String,
    pub host: String,
    pub cnames: Vec<String>,
    pub ts: u64,
    pub ifindex: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EbpfStatsSnapshot {
    pub active: bool,
    pub degraded_reason: Option<String>,
    pub attached: Vec<AttachedIface>,
    pub l2_packets: u64,
    pub l3_packets: u64,
    pub dns_events_sent: u64,
    pub dns_events_dropped: u64,
    pub dns_cache_entries: usize,
    pub ip_counters: Vec<IpByteCounter>,
}

/// Hard safety filter: interfaces that must NEVER receive a Zora TCX attachment.
pub fn is_forbidden_interface(iface: &str) -> bool {
    let name = iface.trim();
    if name.is_empty() || name.contains('/') || name.contains("..") {
        return true;
    }
    name == "lo"
        || name == "pppoe-wan"
        || name.starts_with("pppoe-")
        || name.starts_with("ifb-")
        || name.starts_with("dae")
        || name.starts_with("sit")
        || name.starts_with("teql")
}

/// Inspect `<sys_net_dir>/<iface>` to enforce the hard safety filter, bridge-slave
/// exclusion, and L2 (`ARPHRD_ETHER=1`) vs L3 (`ARPHRD_NONE=65534`) classification.
pub fn classify_interface(sys_net_dir: &Path, iface: &str) -> Option<IfaceMode> {
    if is_forbidden_interface(iface) {
        return None;
    }

    let iface_dir = sys_net_dir.join(iface);
    if !iface_dir.exists() {
        return None;
    }

    // Never attach to a bridge slave port (e.g. eth0 mastered by br-lan).
    if iface_dir.join("master").exists() {
        return None;
    }

    let raw_type = fs::read_to_string(iface_dir.join("type")).ok()?;
    let arp_type: u16 = raw_type.trim().parse().ok()?;
    match arp_type {
        ARPHRD_ETHER => Some(IfaceMode::L2),
        ARPHRD_NONE => Some(IfaceMode::L3),
        _ => None,
    }
}

pub fn discover_interfaces(cfg: &EbpfConfig) -> Vec<(String, IfaceMode)> {
    let names: Vec<String> = if cfg.interfaces.is_empty() {
        let mut discovered = Vec::new();
        if let Ok(rd) = fs::read_dir(&cfg.sys_net_dir) {
            for entry in rd.flatten() {
                if let Some(name) = entry.file_name().to_str() {
                    discovered.push(name.to_string());
                }
            }
        }
        discovered.sort();
        discovered
    } else {
        cfg.interfaces.clone()
    };

    let mut result = Vec::new();
    for name in names {
        if let Some(mode) = classify_interface(&cfg.sys_net_dir, &name) {
            result.push((name, mode));
        }
    }
    result
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Debug)]
struct DnsCache {
    max_entries: usize,
    ttl_secs: u64,
    entries: HashMap<String, DnsSample>,
}

impl DnsCache {
    fn new(max_entries: usize, ttl_secs: u64) -> Self {
        Self {
            max_entries: max_entries.max(1),
            ttl_secs: ttl_secs.max(1),
            entries: HashMap::new(),
        }
    }

    fn purge_expired(&mut self, now: u64) {
        let ttl = self.ttl_secs;
        self.entries
            .retain(|_, v| now.saturating_sub(v.ts) <= ttl);
    }

    fn insert_parsed(&mut self, ifindex: u32, parsed: &DnsParsed, now: u64) {
        if parsed.qname.is_empty() {
            return;
        }
        let host = parsed.qname.clone();
        let cnames = parsed.cnames.clone();

        for ip in parsed
            .ipv4
            .iter()
            .map(ToString::to_string)
            .chain(parsed.ipv6.iter().map(ToString::to_string))
        {
            if !self.entries.contains_key(&ip) && self.entries.len() >= self.max_entries {
                self.purge_expired(now);
                if self.entries.len() >= self.max_entries {
                    if let Some(oldest_key) = self
                        .entries
                        .iter()
                        .min_by_key(|(_, v)| v.ts)
                        .map(|(k, _)| k.clone())
                    {
                        self.entries.remove(&oldest_key);
                    }
                }
            }
            self.entries.insert(
                ip.clone(),
                DnsSample {
                    ip,
                    host: host.clone(),
                    cnames: cnames.clone(),
                    ts: now,
                    ifindex,
                },
            );
        }
    }

    fn lookup(&self, ip: &str, now: u64) -> Option<DnsSample> {
        let sample = self.entries.get(ip)?;
        if now.saturating_sub(sample.ts) > self.ttl_secs {
            return None;
        }
        Some(sample.clone())
    }

    fn snapshot(&self, limit: usize, now: u64) -> Vec<DnsSample> {
        let mut items: Vec<DnsSample> = self
            .entries
            .values()
            .filter(|v| now.saturating_sub(v.ts) <= self.ttl_secs)
            .cloned()
            .collect();
        items.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| a.ip.cmp(&b.ip)));
        if limit > 0 && items.len() > limit {
            items.truncate(limit);
        }
        items
    }

    fn len_live(&self, now: u64) -> usize {
        self.entries
            .values()
            .filter(|v| now.saturating_sub(v.ts) <= self.ttl_secs)
            .count()
    }
}

pub struct EbpfRuntime {
    active: bool,
    degraded_reason: Option<String>,
    attached: Vec<AttachedIface>,
    dns_cache: Arc<RwLock<DnsCache>>,
    #[cfg(target_os = "linux")]
    ebpf: Option<Arc<std::sync::Mutex<aya::Ebpf>>>,
    ringbuf_task: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for EbpfRuntime {
    fn drop(&mut self) {
        if let Some(handle) = self.ringbuf_task.take() {
            handle.abort();
        }
    }
}

const MAX_DEGRADED_REASON_CHARS: usize = 300;

fn truncate_reason(reason: &str, max_chars: usize) -> String {
    if reason.chars().count() <= max_chars {
        return reason.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let mut out: String = reason.chars().take(keep).collect();
    out.push_str("...");
    out
}

impl EbpfRuntime {
    fn degraded(cfg: &EbpfConfig, reason: impl Into<String>) -> Self {
        let full_reason = reason.into();
        warn!(reason = %full_reason, "zora-ebpf running in degraded mode");
        let capped = truncate_reason(&full_reason, MAX_DEGRADED_REASON_CHARS);
        Self {
            active: false,
            degraded_reason: Some(capped),
            attached: Vec::new(),
            dns_cache: Arc::new(RwLock::new(DnsCache::new(
                cfg.dns_cache_max,
                cfg.dns_ttl_secs,
            ))),
            #[cfg(target_os = "linux")]
            ebpf: None,
            ringbuf_task: None,
        }
    }

    /// Start the eBPF TCX runtime. Never panics or crashes the daemon: any missing
    /// capability, embedded object, or load/attach error degrades gracefully.
    pub async fn start(cfg: EbpfConfig, shutdown: watch::Receiver<bool>) -> Self {
        if !cfg.enabled {
            return Self::degraded(&cfg, "disabled by configuration (--no-ebpf)");
        }

        let obj_bytes = embedded::bytes();
        if obj_bytes.is_empty() {
            return Self::degraded(&cfg, "no eBPF object embedded in binary");
        }

        #[cfg(target_os = "linux")]
        {
            linux::start_linux(cfg, obj_bytes, shutdown).await
        }

        #[cfg(not(target_os = "linux"))]
        {
            let _ = shutdown;
            Self::degraded(&cfg, "eBPF TCX is only supported on Linux")
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn degraded_reason(&self) -> Option<&str> {
        self.degraded_reason.as_deref()
    }

    pub fn stats(&self) -> EbpfStatsSnapshot {
        let now = now_unix_secs();
        let dns_cache_entries = self
            .dns_cache
            .read()
            .map(|c| c.len_live(now))
            .unwrap_or(0);

        #[cfg(target_os = "linux")]
        if let Some(ref ebpf_lock) = self.ebpf {
            if let Ok(ebpf) = ebpf_lock.lock() {
                let (l2, l3, sent, dropped, ip_counters) = linux::read_kernel_stats(&ebpf);
                return EbpfStatsSnapshot {
                    active: self.active,
                    degraded_reason: self.degraded_reason.clone(),
                    attached: self.attached.clone(),
                    l2_packets: l2,
                    l3_packets: l3,
                    dns_events_sent: sent,
                    dns_events_dropped: dropped,
                    dns_cache_entries,
                    ip_counters,
                };
            }
        }

        EbpfStatsSnapshot {
            active: self.active,
            degraded_reason: self.degraded_reason.clone(),
            attached: self.attached.clone(),
            l2_packets: 0,
            l3_packets: 0,
            dns_events_sent: 0,
            dns_events_dropped: 0,
            dns_cache_entries,
            ip_counters: Vec::new(),
        }
    }

    pub fn dns_lookup(&self, ip: &str) -> Option<DnsSample> {
        let now = now_unix_secs();
        self.dns_cache
            .read()
            .ok()
            .and_then(|c| c.lookup(ip.trim(), now))
    }

    pub fn dns_snapshot(&self, limit: usize) -> Vec<DnsSample> {
        let now = now_unix_secs();
        self.dns_cache
            .read()
            .map(|c| c.snapshot(limit, now))
            .unwrap_or_default()
    }

    /// Record a parsed DNS response into the bounded in-memory cache.
    pub fn record_dns_sample(&self, ifindex: u32, parsed: &DnsParsed) {
        let now = now_unix_secs();
        if let Ok(mut cache) = self.dns_cache.write() {
            cache.insert_parsed(ifindex, parsed, now);
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashSet;
    use std::ffi::CString;
    use std::net::Ipv4Addr;
    use std::sync::{Arc, Mutex, RwLock};

    use aya::maps::{Array, HashMap as BpfHashMap, MapData, RingBuf};
    use aya::programs::{LinkOrder, SchedClassifier, TcAttach, TcAttachType};
    use aya::{Ebpf, EbpfLoader, Pod};
    use tokio::io::unix::AsyncFd;
    use tokio::io::Interest;
    use tokio::sync::watch;
    use tracing::{debug, info, warn};

    use super::{
        discover_interfaces, now_unix_secs, AttachedIface, DnsCache, EbpfConfig, EbpfRuntime,
        IfaceMode, IpByteCounter,
    };
    use crate::dns::parse_dns_response;

    const DNS_EVENT_HDR_LEN: usize = 16;
    const DNS_EVENT_MAX_PAYLOAD: usize = 512;

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default)]
    struct Ip4Key {
        addr: u32,
    }
    unsafe impl Pod for Ip4Key {}

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default)]
    struct IpCounters {
        rx_bytes: u64,
        tx_bytes: u64,
        rx_pkts: u64,
        tx_pkts: u64,
    }
    unsafe impl Pod for IpCounters {}

    fn attach_prog(
        ebpf: &mut Ebpf,
        loaded: &mut HashSet<&'static str>,
        prog_name: &'static str,
        iface: &str,
        attach_type: TcAttachType,
    ) -> Result<(), String> {
        let prog_ref = ebpf
            .program_mut(prog_name)
            .ok_or_else(|| format!("missing BPF program '{prog_name}'"))?;
        let prog: &mut SchedClassifier = prog_ref
            .try_into()
            .map_err(|e| format!("program '{prog_name}' is not a SchedClassifier: {e}"))?;

        if loaded.insert(prog_name) {
            prog.load()
                .map_err(|e| format!("failed to load '{prog_name}': {e}"))?;
        }

        let iface_cstr = CString::new(iface)
            .map_err(|e| format!("invalid interface name '{iface}': {e}"))?;

        // Attach via TCX BPF_F_BEFORE so Zora observes before honk without clsact.
        prog.attach(
            iface_cstr.as_c_str(),
            TcAttach::Tcx {
                attach_type,
                order: LinkOrder::first(),
            },
        )
        .map_err(|e| format!("TCX attach '{prog_name}' on '{iface}' failed: {e}"))?;
        Ok(())
    }

    pub async fn start_linux(
        cfg: EbpfConfig,
        obj_bytes: &[u8],
        mut shutdown: watch::Receiver<bool>,
    ) -> EbpfRuntime {
        let candidates = discover_interfaces(&cfg);
        if candidates.is_empty() {
            return EbpfRuntime::degraded(&cfg, "no safe L2/L3 network interfaces found");
        }

        // aya 0.16 EbpfLoader::new() uses TargetBtf::System lazily and only opens
        // /sys/kernel/btf/vmlinux if the ELF has CO-RE relocations or typed ksyms.
        let mut ebpf = match EbpfLoader::new().load(obj_bytes) {
            Ok(e) => e,
            Err(e) => {
                return EbpfRuntime::degraded(&cfg, format!("EbpfLoader::load failed: {e}"))
            }
        };

        let mut loaded_progs: HashSet<&'static str> = HashSet::new();
        let mut attached: Vec<AttachedIface> = Vec::new();
        let mut last_err: Option<String> = None;

        for (iface, mode) in candidates {
            let (in_prog, eg_prog) = match mode {
                IfaceMode::L2 => ("tcx_l2_ingress", "tcx_l2_egress"),
                IfaceMode::L3 => ("tcx_l3_ingress", "tcx_l3_egress"),
            };

            let mut did_ingress = false;
            let mut did_egress = false;

            if cfg.attach_ingress {
                match attach_prog(
                    &mut ebpf,
                    &mut loaded_progs,
                    in_prog,
                    &iface,
                    TcAttachType::Ingress,
                ) {
                    Ok(()) => did_ingress = true,
                    Err(e) => {
                        warn!(iface = %iface, error = %e, "TCX ingress attach failed");
                        last_err = Some(e);
                    }
                }
            }

            if cfg.attach_egress {
                match attach_prog(
                    &mut ebpf,
                    &mut loaded_progs,
                    eg_prog,
                    &iface,
                    TcAttachType::Egress,
                ) {
                    Ok(()) => did_egress = true,
                    Err(e) => {
                        warn!(iface = %iface, error = %e, "TCX egress attach failed");
                        last_err = Some(e);
                    }
                }
            }

            if did_ingress || did_egress {
                info!(
                    iface = %iface,
                    mode = ?mode,
                    ingress = did_ingress,
                    egress = did_egress,
                    "attached Zora TCX observer"
                );
                attached.push(AttachedIface {
                    name: iface,
                    mode,
                    ingress: did_ingress,
                    egress: did_egress,
                });
            }
        }

        if attached.is_empty() {
            let reason = last_err.unwrap_or_else(|| "no TCX attachments succeeded".to_string());
            return EbpfRuntime::degraded(&cfg, reason);
        }

        let dns_cache = Arc::new(RwLock::new(DnsCache::new(
            cfg.dns_cache_max,
            cfg.dns_ttl_secs,
        )));

        let ringbuf_task = match ebpf.take_map("DNS_EVENTS") {
            Some(map) => match RingBuf::try_from(map) {
                Ok(rb) => {
                    #[allow(deprecated)]
                    let async_fd_res = AsyncFd::with_interest(rb, Interest::READABLE);
                    match async_fd_res {
                        Ok(mut async_fd) => {
                            let cache_clone = Arc::clone(&dns_cache);
                            Some(tokio::spawn(async move {
                                loop {
                                    tokio::select! {
                                        changed = shutdown.changed() => {
                                            if changed.is_err() || *shutdown.borrow() {
                                                break;
                                            }
                                        }
                                        ready = async_fd.readable_mut() => {
                                            let mut guard = match ready {
                                                Ok(g) => g,
                                                Err(e) => {
                                                    warn!(error = %e, "DNS_EVENTS AsyncFd error");
                                                    break;
                                                }
                                            };
                                            let rb = guard.get_inner_mut();
                                            while let Some(item) = rb.next() {
                                                handle_dns_ringbuf_item(&item, &cache_clone);
                                            }
                                            guard.clear_ready();
                                        }
                                    }
                                }
                                debug!("DNS_EVENTS ringbuf consumer stopped");
                            }))
                        }
                        Err(e) => {
                            warn!(error = %e, "failed to wrap DNS_EVENTS RingBuf in AsyncFd");
                            None
                        }
                    }
                }
                Err(e) => {
                    warn!(error = %e, "failed to open DNS_EVENTS as RingBuf");
                    None
                }
            },
            None => {
                warn!("DNS_EVENTS map missing from eBPF object");
                None
            }
        };

        EbpfRuntime {
            active: true,
            degraded_reason: None,
            attached,
            dns_cache,
            ebpf: Some(Arc::new(Mutex::new(ebpf))),
            ringbuf_task,
        }
    }

    fn handle_dns_ringbuf_item(buf: &[u8], cache: &Arc<RwLock<DnsCache>>) {
        if buf.len() < DNS_EVENT_HDR_LEN {
            return;
        }
        let ifindex = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let len = u16::from_ne_bytes([buf[12], buf[13]]) as usize;
        let avail = buf.len() - DNS_EVENT_HDR_LEN;
        let pay_len = len.min(DNS_EVENT_MAX_PAYLOAD).min(avail);
        if pay_len < 12 {
            return;
        }
        let payload = &buf[DNS_EVENT_HDR_LEN..DNS_EVENT_HDR_LEN + pay_len];
        if let Ok(parsed) = parse_dns_response(payload) {
            if !parsed.ipv4.is_empty() || !parsed.ipv6.is_empty() {
                let now = now_unix_secs();
                if let Ok(mut guard) = cache.write() {
                    guard.insert_parsed(ifindex, &parsed, now);
                }
            }
        }
    }

    pub fn read_kernel_stats(ebpf: &Ebpf) -> (u64, u64, u64, u64, Vec<IpByteCounter>) {
        let mut l2 = 0u64;
        let mut l3 = 0u64;
        let mut sent = 0u64;
        let mut dropped = 0u64;

        if let Some(map) = ebpf.map("GLOBAL_STATS") {
            if let Ok(arr) = Array::<&MapData, u64>::try_from(map) {
                l2 = arr.get(&0, 0).unwrap_or(0);
                l3 = arr.get(&1, 0).unwrap_or(0);
                sent = arr.get(&2, 0).unwrap_or(0);
                dropped = arr.get(&3, 0).unwrap_or(0);
            }
        }

        let mut counters = Vec::new();
        if let Some(map) = ebpf.map("IP_STATS") {
            if let Ok(ip_map) = BpfHashMap::<&MapData, Ip4Key, IpCounters>::try_from(map) {
                for item in ip_map.iter().flatten() {
                    let (k, v) = item;
                    let ip = Ipv4Addr::from(k.addr.to_ne_bytes()).to_string();
                    counters.push(IpByteCounter {
                        ip,
                        rx_bytes: v.rx_bytes,
                        tx_bytes: v.tx_bytes,
                        rx_pkts: v.rx_pkts,
                        tx_pkts: v.tx_pkts,
                    });
                }
            }
        }
        counters.sort_by(|a, b| a.ip.cmp(&b.ip));

        (l2, l3, sent, dropped, counters)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn make_temp_sys_net(tag: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "zora-ebpf-test-{}-{}",
            std::process::id(),
            tag
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        base
    }

    fn add_fake_iface(root: &Path, name: &str, arp_type: u16, has_master: bool) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("type"), format!("{arp_type}\n")).unwrap();
        if has_master {
            fs::create_dir_all(dir.join("master")).unwrap();
        }
    }

    #[test]
    fn forbidden_interface_safety_filter() {
        assert!(is_forbidden_interface("lo"));
        assert!(is_forbidden_interface("pppoe-wan"));
        assert!(is_forbidden_interface("pppoe-wan2"));
        assert!(is_forbidden_interface("ifb-pppoe-wan"));
        assert!(is_forbidden_interface("dae0"));
        assert!(is_forbidden_interface("daed"));
        assert!(is_forbidden_interface("sit0"));
        assert!(is_forbidden_interface("teql0"));
        assert!(is_forbidden_interface(""));
        assert!(is_forbidden_interface("../etc"));

        assert!(!is_forbidden_interface("br-lan"));
        assert!(!is_forbidden_interface("wg0"));
        assert!(!is_forbidden_interface("wg-home"));
        assert!(!is_forbidden_interface("eth0"));
    }

    #[test]
    fn classifies_l2_l3_and_skips_bridge_slaves_and_forbidden() {
        let root = make_temp_sys_net("classify");
        add_fake_iface(&root, "lo", 772, false);
        add_fake_iface(&root, "pppoe-wan", 512, false);
        add_fake_iface(&root, "ifb-pppoe-wan", 1, false);
        add_fake_iface(&root, "dae0", 1, false);
        add_fake_iface(&root, "eth0", 1, true); // bridge slave -> must skip!
        add_fake_iface(&root, "br-lan", 1, false); // ARPHRD_ETHER -> L2
        add_fake_iface(&root, "wg0", 65534, false); // ARPHRD_NONE -> L3
        add_fake_iface(&root, "gre0", 778, false); // unsupported type -> skip

        assert_eq!(classify_interface(&root, "lo"), None);
        assert_eq!(classify_interface(&root, "pppoe-wan"), None);
        assert_eq!(classify_interface(&root, "ifb-pppoe-wan"), None);
        assert_eq!(classify_interface(&root, "dae0"), None);
        assert_eq!(classify_interface(&root, "eth0"), None);
        assert_eq!(classify_interface(&root, "gre0"), None);
        assert_eq!(classify_interface(&root, "br-lan"), Some(IfaceMode::L2));
        assert_eq!(classify_interface(&root, "wg0"), Some(IfaceMode::L3));

        let cfg = EbpfConfig {
            sys_net_dir: root.clone(),
            ..EbpfConfig::default()
        };
        let found = discover_interfaces(&cfg);
        assert_eq!(
            found,
            vec![
                ("br-lan".to_string(), IfaceMode::L2),
                ("wg0".to_string(), IfaceMode::L3),
            ]
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn disabled_runtime_degrades_gracefully_and_dns_cache_works() {
        let (_tx, rx) = watch::channel(false);
        let cfg = EbpfConfig {
            enabled: false,
            dns_cache_max: 2,
            dns_ttl_secs: 60,
            ..EbpfConfig::default()
        };
        let rt = EbpfRuntime::start(cfg, rx).await;
        assert!(!rt.is_active());
        assert!(rt.degraded_reason().is_some());

        let parsed = DnsParsed {
            txid: 1,
            qname: "api.example.com".to_string(),
            cnames: vec!["edge.example.com".to_string()],
            ipv4: vec![Ipv4Addr::new(1, 1, 1, 1), Ipv4Addr::new(8, 8, 8, 8)],
            ipv6: vec![],
        };
        rt.record_dns_sample(5, &parsed);

        let s1 = rt.dns_lookup("1.1.1.1").expect("cached ip must exist");
        assert_eq!(s1.host, "api.example.com");
        assert_eq!(s1.ifindex, 5);
        assert_eq!(rt.dns_snapshot(10).len(), 2);

        // Inserting a 3rd IP must respect max_entries = 2.
        let parsed2 = DnsParsed {
            txid: 2,
            qname: "third.example.com".to_string(),
            cnames: vec![],
            ipv4: vec![Ipv4Addr::new(9, 9, 9, 9)],
            ipv6: vec![],
        };
        rt.record_dns_sample(5, &parsed2);
        assert_eq!(rt.dns_snapshot(10).len(), 2);
        assert!(rt.dns_lookup("9.9.9.9").is_some());

        let snap = rt.stats();
        assert!(!snap.active);
        assert_eq!(snap.dns_cache_entries, 2);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn embedded_ebpf_elf_parses_with_aya_obj() {
        use aya_obj::{Object, ProgramSection};

        let bytes = embedded::bytes();
        if bytes.is_empty() {
            return;
        }

        let obj = Object::parse(bytes).expect("aya_obj::Object::parse must accept zora_tcx.bpf.o");

        for prog_name in [
            "tcx_l2_ingress",
            "tcx_l2_egress",
            "tcx_l3_ingress",
            "tcx_l3_egress",
        ] {
            let prog = obj
                .programs
                .get(prog_name)
                .unwrap_or_else(|| panic!("missing BPF program '{prog_name}' in ELF"));
            assert!(
                matches!(prog.section, ProgramSection::SchedClassifier),
                "program '{prog_name}' has unexpected section {:?}",
                prog.section
            );
        }

        for map_name in ["IP_STATS", "GLOBAL_STATS", "DNS_EVENTS"] {
            assert!(
                obj.maps.contains_key(map_name),
                "missing BPF map '{map_name}' in ELF"
            );
        }

        // Guard Optimization #2: aya 0.16 lazily skips /sys/kernel/btf/vmlinux
        // only when the ELF contains neither CO-RE relocations nor typed ksyms.
        assert!(
            !obj.has_btf_relocations(),
            "zora_tcx.bpf.o must have zero CO-RE relocations to avoid vmlinux BTF VmHWM spike"
        );
        assert!(
            !obj.has_typed_ksyms(),
            "zora_tcx.bpf.o must have zero typed ksyms to avoid vmlinux BTF VmHWM spike"
        );
    }
}
