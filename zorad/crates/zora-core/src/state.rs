//! Strictly read-only JSON file cache (keyed by `(mtime, size, ino)` with 512 KB cap)
//! and pure `/proc`, `/sys`, `/etc`, and `statvfs` readers (zero shell forks).

use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum JSON file size eligible for in-memory caching (matches `json.lua`'s 512 KB cap).
pub const MAX_CACHE_BYTES: u64 = 512 * 1024;
/// Maximum number of cached JSON documents (bounded LRU, matches `json.lua`).
pub const MAX_CACHE_ENTRIES: usize = 64;
/// Safety cap for uncached JSON reads so corrupt/huge files cannot OOM a 2 GB router.
pub const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StatKey {
    mtime_sec: i64,
    mtime_nsec: i64,
    size: u64,
    ino: u64,
}

#[derive(Debug)]
struct CacheEntry {
    key: StatKey,
    val: Arc<Value>,
    seq: u64,
}

#[derive(Debug)]
struct CacheInner {
    map: HashMap<PathBuf, CacheEntry>,
    seq: u64,
}

/// Read-only stat-keyed JSON file cache with a 512 KB per-file cap and 64-entry LRU.
#[derive(Debug, Clone)]
pub struct JsonFileCache {
    inner: Arc<Mutex<CacheInner>>,
}

impl Default for JsonFileCache {
    fn default() -> Self {
        Self::new()
    }
}

impl JsonFileCache {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(CacheInner {
                map: HashMap::new(),
                seq: 0,
            })),
        }
    }

    /// Load and parse a JSON file using `(mtime, size, ino)` validation.
    /// Files larger than `MAX_CACHE_BYTES` bypass the cache so multi-MB files are never pinned.
    pub fn load(&self, path: &Path) -> Option<Arc<Value>> {
        let meta = match fs::metadata(path) {
            Ok(m) if m.is_file() => m,
            _ => {
                if let Ok(mut g) = self.inner.lock() {
                    g.map.remove(path);
                }
                return None;
            }
        };

        let size = meta.size();
        if size > MAX_READ_BYTES {
            if let Ok(mut g) = self.inner.lock() {
                g.map.remove(path);
            }
            return None;
        }

        let key = StatKey {
            mtime_sec: meta.mtime(),
            mtime_nsec: meta.mtime_nsec(),
            size,
            ino: meta.ino(),
        };

        if size > MAX_CACHE_BYTES {
            if let Ok(mut g) = self.inner.lock() {
                g.map.remove(path);
            }
            let raw = read_string_bounded(path, MAX_READ_BYTES as usize)?;
            let parsed: Value = serde_json::from_str(&raw).ok()?;
            return Some(Arc::new(parsed));
        }

        if let Ok(mut g) = self.inner.lock() {
            let hit = g.map.get(path).map(|e| e.key == key).unwrap_or(false);
            if hit {
                g.seq = g.seq.wrapping_add(1);
                let seq = g.seq;
                if let Some(entry) = g.map.get_mut(path) {
                    entry.seq = seq;
                    return Some(Arc::clone(&entry.val));
                }
            }
        }

        let raw = read_string_bounded(path, MAX_CACHE_BYTES as usize + 1)?;
        let parsed: Value = serde_json::from_str(&raw).ok()?;
        let arc = Arc::new(parsed);

        if raw.len() as u64 <= MAX_CACHE_BYTES {
            if let Ok(mut g) = self.inner.lock() {
                if !g.map.contains_key(path) && g.map.len() >= MAX_CACHE_ENTRIES {
                    if let Some(oldest) = g
                        .map
                        .iter()
                        .min_by_key(|(_, e)| e.seq)
                        .map(|(k, _)| k.clone())
                    {
                        g.map.remove(&oldest);
                    }
                }
                g.seq = g.seq.wrapping_add(1);
                let seq = g.seq;
                g.map.insert(
                    path.to_path_buf(),
                    CacheEntry {
                        key,
                        val: Arc::clone(&arc),
                        seq,
                    },
                );
            }
        }

        Some(arc)
    }

    /// Load a JSON file or return an empty JSON object if missing/unparseable.
    pub fn load_object_or_empty(&self, path: &Path) -> Arc<Value> {
        self.load(path)
            .filter(|v| v.is_object())
            .unwrap_or_else(|| Arc::new(Value::Object(serde_json::Map::new())))
    }

    /// Number of currently cached entries (for diagnostics/tests).
    pub fn len(&self) -> usize {
        self.inner.lock().map(|g| g.map.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Read up to `max_bytes` from a file as UTF-8 text (lossy fallback). Strictly read-only.
pub fn read_string_bounded(path: &Path, max_bytes: usize) -> Option<String> {
    let f = fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    f.take(max_bytes as u64).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

pub fn read_trimmed(path: &Path) -> Option<String> {
    read_string_bounded(path, 4096).map(|s| s.trim().to_string())
}

pub fn read_u64_file(path: &Path) -> Option<u64> {
    read_trimmed(path)?.split_whitespace().next()?.parse().ok()
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Format a Unix timestamp in local time as `YYYY-MM-DD`, `YYYY-MM-DD HH`, or `HH`/`MM-DD`.
#[allow(deprecated)]
pub fn local_tm(ts: i64) -> (i32, u32, u32, u32, u32) {
    let t = ts as libc::time_t;
    let mut out: libc::tm = unsafe { std::mem::zeroed() };
    let ptr = unsafe { libc::localtime_r(&t, &mut out) };
    if ptr.is_null() {
        return (1970, 1, 1, 0, 1);
    }
    (
        out.tm_year + 1900,
        (out.tm_mon + 1) as u32,
        out.tm_mday as u32,
        out.tm_hour as u32,
        out.tm_wday as u32, // 0=Sun..6=Sat
    )
}

pub fn format_local_day(ts: i64) -> String {
    let (y, m, d, _, _) = local_tm(ts);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn format_local_hour(ts: i64) -> String {
    let (y, m, d, h, _) = local_tm(ts);
    format!("{y:04}-{m:02}-{d:02} {h:02}")
}

#[allow(deprecated)]
pub fn local_day_start_ts(ts: i64) -> i64 {
    let t = ts as libc::time_t;
    let mut out: libc::tm = unsafe { std::mem::zeroed() };
    let ptr = unsafe { libc::localtime_r(&t, &mut out) };
    if ptr.is_null() {
        return ts - (ts.rem_euclid(86400));
    }
    out.tm_hour = 0;
    out.tm_min = 0;
    out.tm_sec = 0;
    out.tm_isdst = -1;
    let start = unsafe { libc::mktime(&mut out) };
    if start < 0 {
        ts - (ts.rem_euclid(86400))
    } else {
        start as i64
    }
}

pub fn parse_day_ts(day: &str) -> Option<i64> {
    let parts: Vec<&str> = day.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i32 = parts[0].parse().ok()?;
    let m: i32 = parts[1].parse().ok()?;
    let d: i32 = parts[2].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = y - 1900;
    tm.tm_mon = m - 1;
    tm.tm_mday = d;
    tm.tm_isdst = -1;
    let ts = unsafe { libc::mktime(&mut tm) };
    if ts < 0 {
        None
    } else {
        Some(ts as i64)
    }
}

// ---------- Memory / Load / Uptime / Storage ----------

#[derive(Debug, Clone, Default, Serialize)]
pub struct MemInfo {
    pub total_kb: u64,
    pub avail_kb: u64,
    pub used_kb: u64,
    pub pct: f64,
    pub total_mb: u64,
}

pub fn read_meminfo() -> MemInfo {
    let raw = match read_string_bounded(Path::new("/proc/meminfo"), 16384) {
        Some(r) => r,
        None => return MemInfo::default(),
    };
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    let mut free_kb = 0u64;
    let mut buffers_kb = 0u64;
    let mut cached_kb = 0u64;

    for line in raw.lines() {
        let mut parts = line.split_whitespace();
        let Some(k) = parts.next() else { continue };
        let Some(v) = parts.next().and_then(|n| n.parse::<u64>().ok()) else {
            continue;
        };
        match k {
            "MemTotal:" => total_kb = v,
            "MemAvailable:" => avail_kb = v,
            "MemFree:" => free_kb = v,
            "Buffers:" => buffers_kb = v,
            "Cached:" => cached_kb = v,
            _ => {}
        }
    }
    if avail_kb == 0 && total_kb > 0 {
        avail_kb = free_kb.saturating_add(buffers_kb).saturating_add(cached_kb);
    }
    let used_kb = total_kb.saturating_sub(avail_kb);
    let pct = if total_kb > 0 {
        ((used_kb as f64 * 1000.0 / total_kb as f64).floor()) / 10.0
    } else {
        0.0
    };
    MemInfo {
        total_kb,
        avail_kb,
        used_kb,
        pct,
        total_mb: total_kb / 1024,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LoadAvg {
    pub load1: String,
    pub load5: String,
    pub load15: String,
}

impl Default for LoadAvg {
    fn default() -> Self {
        Self {
            load1: "0".to_string(),
            load5: "0".to_string(),
            load15: "0".to_string(),
        }
    }
}

pub fn read_loadavg() -> LoadAvg {
    let raw = match read_string_bounded(Path::new("/proc/loadavg"), 256) {
        Some(r) => r,
        None => return LoadAvg::default(),
    };
    let mut it = raw.split_whitespace();
    LoadAvg {
        load1: it.next().unwrap_or("0").to_string(),
        load5: it.next().unwrap_or("0").to_string(),
        load15: it.next().unwrap_or("0").to_string(),
    }
}

pub fn read_uptime_secs() -> u64 {
    let raw = match read_string_bounded(Path::new("/proc/uptime"), 128) {
        Some(r) => r,
        None => return 0,
    };
    raw.split_whitespace()
        .next()
        .and_then(|s| s.split('.').next())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct StorageInfo {
    pub total_kb: u64,
    pub used_kb: u64,
    pub avail_kb: u64,
    pub pct: f64,
}

pub fn statvfs_storage(path: &str) -> Option<StorageInfo> {
    let cpath = CString::new(path).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut st) };
    if rc != 0 {
        return None;
    }
    let frsize = if st.f_frsize > 0 {
        st.f_frsize as u64
    } else {
        st.f_bsize as u64
    };
    let total_bytes = (st.f_blocks as u64).saturating_mul(frsize);
    let avail_bytes = (st.f_bavail as u64).saturating_mul(frsize);
    let free_bytes = (st.f_bfree as u64).saturating_mul(frsize);
    let used_bytes = total_bytes.saturating_sub(free_bytes);
    let total_kb = total_bytes / 1024;
    let used_kb = used_bytes / 1024;
    let avail_kb = avail_bytes / 1024;
    let pct = if total_kb > 0 {
        ((used_kb as f64 * 1000.0 / total_kb as f64).floor()) / 10.0
    } else {
        0.0
    };
    Some(StorageInfo {
        total_kb,
        used_kb,
        avail_kb,
        pct,
    })
}

// ---------- Conntrack / ARP / Leases / Routes / IPv6 ----------

#[derive(Debug, Clone, Default, Serialize)]
pub struct ConntrackStat {
    pub drop: u64,
    pub early_drop: u64,
    pub insert_failed: u64,
}

pub fn read_conntrack_stat() -> ConntrackStat {
    let raw = match read_string_bounded(Path::new("/proc/net/stat/nf_conntrack"), 16384) {
        Some(r) => r,
        None => return ConntrackStat::default(),
    };
    let mut out = ConntrackStat::default();
    for line in raw.lines().skip(1) {
        let cols: Vec<u64> = line
            .split_whitespace()
            .map(|t| u64::from_str_radix(t, 16).unwrap_or(0))
            .collect();
        if cols.len() >= 12 {
            out.insert_failed = out.insert_failed.saturating_add(cols[9]);
            out.drop = out.drop.saturating_add(cols[10]);
            out.early_drop = out.early_drop.saturating_add(cols[11]);
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct ConntrackEntry {
    pub proto: String,
    pub orig_src: String,
    pub orig_dst: String,
    pub rep_src: String,
    pub orig_sport: u16,
    pub orig_dport: u16,
    pub orig_bytes: u64,
    pub rep_bytes: u64,
}

pub fn read_conntrack_entries(path: &Path) -> Vec<ConntrackEntry> {
    let raw = match read_string_bounded(path, 4 * 1024 * 1024) {
        Some(r) => r,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let mut tokens = line.split_whitespace();
        let Some(family) = tokens.next() else {
            continue;
        };
        if family != "ipv4" {
            continue;
        }
        let _l3_num = tokens.next();
        let Some(proto) = tokens.next() else { continue };
        if proto != "tcp" && proto != "udp" && proto != "icmp" {
            continue;
        }

        let mut orig_src = None;
        let mut orig_dst = None;
        let mut rep_src = None;
        let mut orig_sport = 0u16;
        let mut orig_dport = 0u16;
        let mut orig_bytes = 0u64;
        let mut rep_bytes = 0u64;
        let mut src_idx = 0u8;
        let mut bytes_idx = 0u8;
        let mut got_sport = false;
        let mut got_dport = false;

        for tok in tokens {
            if let Some(v) = tok.strip_prefix("src=") {
                src_idx += 1;
                if src_idx == 1 {
                    orig_src = Some(v);
                } else if src_idx == 2 {
                    rep_src = Some(v);
                }
            } else if let Some(v) = tok.strip_prefix("dst=") {
                if orig_dst.is_none() {
                    orig_dst = Some(v);
                }
            } else if let Some(v) = tok.strip_prefix("sport=") {
                if !got_sport {
                    orig_sport = v.parse().unwrap_or(0);
                    got_sport = true;
                }
            } else if let Some(v) = tok.strip_prefix("dport=") {
                if !got_dport {
                    orig_dport = v.parse().unwrap_or(0);
                    got_dport = true;
                }
            } else if let Some(v) = tok.strip_prefix("bytes=") {
                bytes_idx += 1;
                if bytes_idx == 1 {
                    orig_bytes = v.parse().unwrap_or(0);
                } else if bytes_idx == 2 {
                    rep_bytes = v.parse().unwrap_or(0);
                }
            }
        }

        if let (Some(os), Some(od)) = (orig_src, orig_dst) {
            if orig_bytes + rep_bytes > 0 {
                out.push(ConntrackEntry {
                    proto: proto.to_string(),
                    orig_src: os.to_string(),
                    orig_dst: od.to_string(),
                    rep_src: rep_src.unwrap_or("").to_string(),
                    orig_sport,
                    orig_dport,
                    orig_bytes,
                    rep_bytes,
                });
            }
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct ArpEntry {
    pub ip: String,
    pub flags: String,
    pub mac: String,
    pub dev: String,
}

pub fn read_arp_entries(path: &Path) -> Vec<ArpEntry> {
    let raw = match read_string_bounded(path, 512 * 1024) {
        Some(r) => r,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    for line in raw.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 {
            continue;
        }
        let flags = cols[2];
        if flags == "0x0" {
            continue;
        }
        let Some(mac) = normalize_mac(cols[3]) else {
            continue;
        };
        out.push(ArpEntry {
            ip: cols[0].to_string(),
            flags: flags.to_string(),
            mac,
            dev: cols[5].to_string(),
        });
    }
    out
}

#[derive(Debug, Clone)]
pub struct DhcpLease {
    pub expiry: u64,
    pub mac: String,
    pub ip: String,
    pub host: String,
}

pub fn read_dhcp_leases(path: &Path) -> Vec<DhcpLease> {
    let raw = match read_string_bounded(path, 512 * 1024) {
        Some(r) => r,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let Some(mac) = normalize_mac(cols[1]) else {
            continue;
        };
        let host = if cols[3] == "*" { "" } else { cols[3] };
        out.push(DhcpLease {
            expiry: cols[0].parse().unwrap_or(0),
            mac,
            ip: cols[2].to_string(),
            host: host.to_string(),
        });
    }
    out
}

pub fn detect_wan_dev() -> String {
    if let Some(raw) = read_string_bounded(Path::new("/proc/net/route"), 64 * 1024) {
        for line in raw.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 4 && cols[1] == "00000000" {
                let flags = u32::from_str_radix(cols[3], 16).unwrap_or(0);
                let iface = cols[0];
                if (flags & 1) == 1 && !iface.is_empty() && iface != "lo" {
                    return iface.to_string();
                }
            }
        }
    }
    if let Some(dev) = read_uci_option(Path::new("/etc/config/network"), "wan", "device")
        .or_else(|| read_uci_option(Path::new("/etc/config/network"), "wan", "ifname"))
    {
        if !dev.is_empty() && dev != "lo" && !dev.starts_with('@') {
            return dev;
        }
    }
    if Path::new("/sys/class/net/pppoe-wan").exists() {
        return "pppoe-wan".to_string();
    }
    "eth1".to_string()
}

/// Read global unicast IPv6 addresses from `/proc/net/if_inet6` (pure `/proc`, zero forks).
/// Returns `(dev, canonical_ipv6_string)` pairs.
pub fn read_global_ipv6(dev_filter: Option<&str>) -> Vec<(String, String)> {
    read_global_ipv6_from_path(Path::new("/proc/net/if_inet6"), dev_filter)
}

pub fn read_global_ipv6_from_path(path: &Path, dev_filter: Option<&str>) -> Vec<(String, String)> {
    let raw = match read_string_bounded(path, 64 * 1024) {
        Some(r) => r,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 {
            continue;
        }
        let hex = cols[0];
        let scope = u8::from_str_radix(cols[3], 16).unwrap_or(0xff);
        let dev = cols[5];
        if let Some(want) = dev_filter {
            if dev != want {
                continue;
            }
        }
        // Scope 0x00 is RT_SCOPE_UNIVERSE (global)
        if scope != 0 || hex.len() != 32 {
            continue;
        }
        let mut bytes = [0u8; 16];
        let mut ok = true;
        for (i, slot) in bytes.iter_mut().enumerate() {
            match u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16) {
                Ok(b) => *slot = b,
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        let addr = Ipv6Addr::from(bytes);
        if is_private_or_special_ipv6(&addr) {
            continue;
        }
        out.push((dev.to_string(), addr.to_string()));
    }
    out
}

/// Pure read-only OpenWrt `/etc/config/*` option reader (supports named sections and `@type[idx]`).
pub fn read_uci_option(config_path: &Path, section_spec: &str, option_name: &str) -> Option<String> {
    let raw = read_string_bounded(config_path, 128 * 1024)?;
    let (want_type, want_idx, want_name) = parse_uci_section_spec(section_spec);
    let mut type_counts: HashMap<String, usize> = HashMap::new();
    let mut in_target = false;

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("config ") {
            let mut parts = rest.split_whitespace();
            let stype = parts.next().map(unquote_uci).unwrap_or_default();
            let sname = parts.next().map(unquote_uci);
            let idx = *type_counts.entry(stype.clone()).or_insert(0);
            *type_counts.get_mut(&stype).unwrap() += 1;

            in_target = if let Some(ref wn) = want_name {
                sname.as_deref() == Some(wn.as_str())
            } else if let Some(ref wt) = want_type {
                stype == *wt && idx == want_idx
            } else {
                false
            };
        } else if in_target {
            if let Some(rest) = line.strip_prefix("option ") {
                let mut parts = rest.splitn(2, char::is_whitespace);
                let key = parts.next().map(unquote_uci).unwrap_or_default();
                let val = parts.next().map(|v| unquote_uci(v.trim())).unwrap_or_default();
                if key == option_name {
                    return Some(val);
                }
            }
        }
    }
    None
}

pub fn read_uci_section_exists(config_path: &Path, section_name: &str) -> bool {
    let Some(raw) = read_string_bounded(config_path, 128 * 1024) else {
        return false;
    };
    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if let Some(rest) = line.strip_prefix("config ") {
            let mut parts = rest.split_whitespace();
            let _stype = parts.next();
            if let Some(name) = parts.next() {
                if unquote_uci(name) == section_name {
                    return true;
                }
            }
        }
    }
    false
}

fn parse_uci_section_spec(spec: &str) -> (Option<String>, usize, Option<String>) {
    if let Some(rest) = spec.strip_prefix('@') {
        if let Some((t, idx_part)) = rest.split_once('[') {
            let idx = idx_part
                .trim_end_matches(']')
                .parse::<usize>()
                .unwrap_or(0);
            return (Some(t.to_string()), idx, None);
        }
        return (Some(rest.to_string()), 0, None);
    }
    (None, 0, Some(spec.to_string()))
}

fn unquote_uci(s: &str) -> String {
    let s = s.trim();
    if (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
        || (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

// ---------- Pure `/proc` Process Scan & `/sys/class/net` ----------

#[derive(Debug, Clone)]
pub struct ProcEntry {
    pub pid: u32,
    pub ppid: u32,
    pub comm: String,
    pub cmdline: String,
}

/// Scan `/proc/[0-9]*` without spawning `ps`, `pidof`, or `pgrep`.
pub fn scan_procs() -> Vec<ProcEntry> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return out;
    };
    for ent in entries.flatten() {
        let fname = ent.file_name();
        let Some(s) = fname.to_str() else { continue };
        let Ok(pid) = s.parse::<u32>() else { continue };
        let base = ent.path();
        let comm = read_trimmed(&base.join("comm")).unwrap_or_default();
        let cmdline = read_string_bounded(&base.join("cmdline"), 4096)
            .map(|c| c.replace('\0', " ").trim().to_string())
            .unwrap_or_default();
        let ppid = read_string_bounded(&base.join("stat"), 512)
            .and_then(|st| {
                let after = st.rsplit_once(')')?.1;
                let mut cols = after.split_whitespace();
                let _state = cols.next()?;
                cols.next()?.parse::<u32>().ok()
            })
            .unwrap_or(0);
        out.push(ProcEntry {
            pid,
            ppid,
            comm,
            cmdline,
        });
    }
    out
}

pub fn proc_matches_name(p: &ProcEntry, name: &str) -> bool {
    if p.comm == name {
        return true;
    }
    if let Some(arg0) = p.cmdline.split_whitespace().next() {
        let base = arg0.rsplit('/').next().unwrap_or(arg0);
        if base == name {
            return true;
        }
    }
    false
}

pub fn proc_find_pid_by_name(procs: &[ProcEntry], name: &str) -> Option<u32> {
    procs.iter().find(|p| proc_matches_name(p, name)).map(|p| p.pid)
}

pub fn proc_find_pid_by_cmdline(procs: &[ProcEntry], needle: &str) -> Option<u32> {
    procs
        .iter()
        .find(|p| p.cmdline.contains(needle))
        .map(|p| p.pid)
}

pub fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let proc_dir = PathBuf::from(format!("/proc/{pid}"));
    if proc_dir.exists() {
        return true;
    }
    // Fallback for non-Linux hosts (e.g. macOS unit tests): kill(pid, 0)
    #[cfg(not(target_os = "linux"))]
    {
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
    }
    #[cfg(target_os = "linux")]
    {
        false
    }
}

pub fn list_sys_net_devs() -> Vec<String> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return out;
    };
    for ent in entries.flatten() {
        if let Some(name) = ent.file_name().to_str() {
            out.push(name.to_string());
        }
    }
    out.sort();
    out
}

pub fn read_sys_net_attr(dev: &str, attr: &str) -> Option<String> {
    if dev.is_empty() || dev.contains('/') || dev.contains("..") {
        return None;
    }
    read_trimmed(&PathBuf::from(format!("/sys/class/net/{dev}/{attr}")))
}

pub fn read_sys_br_ports(dev: &str) -> Vec<String> {
    let mut out = Vec::new();
    if dev.is_empty() || dev.contains('/') || dev.contains("..") {
        return out;
    }
    let p = PathBuf::from(format!("/sys/class/net/{dev}/brif"));
    let dir = if p.is_dir() {
        Some(p)
    } else if let Some((base, _)) = dev.rsplit_once('.') {
        let bp = PathBuf::from(format!("/sys/class/net/{base}/brif"));
        if bp.is_dir() {
            Some(bp)
        } else {
            None
        }
    } else {
        None
    };
    if let Some(d) = dir {
        if let Ok(entries) = fs::read_dir(d) {
            for ent in entries.flatten() {
                if let Some(n) = ent.file_name().to_str() {
                    out.push(n.to_string());
                }
            }
        }
    }
    out.sort();
    out
}

// ---------- Gateway Static Metadata & Temp ----------

#[derive(Debug, Clone, Default, Serialize)]
pub struct GatewayStatic {
    pub hostname: String,
    pub model: String,
    pub arch: String,
    pub cpu_model: String,
    pub cpu_cores: usize,
    pub openwrt_ver: String,
    pub kernel: String,
}

pub fn read_gateway_static() -> GatewayStatic {
    let hostname = read_trimmed(Path::new("/proc/sys/kernel/hostname")).unwrap_or_default();
    let kernel = read_trimmed(Path::new("/proc/sys/kernel/osrelease")).unwrap_or_default();
    let model = read_trimmed(Path::new("/tmp/sysinfo/model"))
        .or_else(|| read_trimmed(Path::new("/sys/devices/virtual/dmi/id/product_name")))
        .unwrap_or_default();

    let mut cpu_cores = 0usize;
    let mut cpu_model = String::new();
    if let Some(raw) = read_string_bounded(Path::new("/proc/cpuinfo"), 64 * 1024) {
        for line in raw.lines() {
            if line.starts_with("processor") {
                cpu_cores += 1;
            } else if cpu_model.is_empty()
                && (line.starts_with("model name") || line.starts_with("Model"))
            {
                if let Some((_, v)) = line.split_once(':') {
                    cpu_model = v.trim().to_string();
                }
            }
        }
    }
    if cpu_cores == 0 {
        cpu_cores = 1;
    }

    let mut openwrt_ver = String::new();
    let mut arch = std::env::consts::ARCH.to_string();
    if let Some(raw) = read_string_bounded(Path::new("/etc/openwrt_release"), 4096) {
        for line in raw.lines() {
            if let Some(v) = line.strip_prefix("DISTRIB_RELEASE=") {
                openwrt_ver = unquote_uci(v);
            } else if let Some(v) = line.strip_prefix("DISTRIB_ARCH=") {
                arch = unquote_uci(v);
            }
        }
    }

    GatewayStatic {
        hostname,
        model,
        arch,
        cpu_model,
        cpu_cores,
        openwrt_ver,
        kernel,
    }
}

pub fn read_temp_c() -> Option<f64> {
    if let Ok(entries) = fs::read_dir("/sys/class/thermal") {
        for ent in entries.flatten() {
            let name = ent.file_name();
            if name.to_string_lossy().starts_with("thermal_zone") {
                if let Some(raw) = read_trimmed(&ent.path().join("temp")) {
                    if let Ok(milli) = raw.parse::<f64>() {
                        let c = if milli > 200.0 { milli / 1000.0 } else { milli };
                        if c > 0.0 && c < 130.0 {
                            return Some((c * 10.0).round() / 10.0);
                        }
                    }
                }
            }
        }
    }
    None
}

// ---------- Network Normalization Helpers ----------

pub fn normalize_mac(raw: &str) -> Option<String> {
    let s = raw.trim().to_ascii_lowercase().replace('-', ":");
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 6 || s == "00:00:00:00:00:00" {
        return None;
    }
    for p in &parts {
        if p.len() != 2 || !p.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
    }
    Some(s)
}

pub fn clean_geo_ip(raw: &str) -> String {
    let mut s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((v6, _)) = rest.split_once(']') {
            s = v6;
        }
    } else if let Some((v4, port)) = s.rsplit_once(':') {
        if v4.parse::<Ipv4Addr>().is_ok() && port.chars().all(|c| c.is_ascii_digit()) {
            s = v4;
        }
    }
    if let Some((base, _)) = s.split_once('/') {
        s = base;
    }
    if let Some((base, _)) = s.split_once('%') {
        s = base;
    }
    s.trim().to_string()
}

pub fn extract_ep_ip(ep: &str) -> String {
    let s = ep.trim();
    if s.is_empty() || s == "(none)" {
        return String::new();
    }
    let c = clean_geo_ip(s);
    if c.parse::<IpAddr>().is_ok() {
        c
    } else {
        String::new()
    }
}

pub fn is_private_or_special_ip(ip: &str) -> bool {
    let cleaned = clean_geo_ip(ip);
    let Ok(addr) = cleaned.parse::<IpAddr>() else {
        return true;
    };
    match addr {
        IpAddr::V4(v4) => is_private_or_special_ipv4(&v4),
        IpAddr::V6(v6) => is_private_or_special_ipv6(&v6),
    }
}

pub fn is_private_or_special_ipv4(v4: &Ipv4Addr) -> bool {
    let [a, b, _, _] = v4.octets();
    a == 0
        || a == 10
        || a == 127
        || a >= 224
        || (a == 192 && b == 168)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 100 && (64..=127).contains(&b))
        || (a == 169 && b == 254)
}

pub fn is_private_or_special_ipv6(v6: &Ipv6Addr) -> bool {
    if let Some(v4) = v6.to_ipv4_mapped() {
        return is_private_or_special_ipv4(&v4);
    }
    if v6.is_unspecified() || v6.is_loopback() || v6.is_multicast() {
        return true;
    }
    let seg0 = v6.segments()[0];
    // Link-local fe80::/10, ULA fc00::/7, unspecified/reserved 0000::/16
    seg0 == 0 || (0xfe80..=0xfebf).contains(&seg0) || (0xfc00..=0xfdff).contains(&seg0)
}

// ---------- WireGuard INI + UAPI Read-Only Helpers ----------

#[derive(Debug, Clone, Default)]
pub struct WgConfPeer {
    pub public_key: String,
    pub allowed_ips: Vec<String>,
    pub endpoint: String,
    pub description: String,
}

#[derive(Debug, Clone, Default)]
pub struct WgConf {
    pub listen_port: Option<u16>,
    pub addresses: Vec<String>,
    pub mtu: Option<u16>,
    pub peers: Vec<WgConfPeer>,
}

pub fn parse_wg_ini(raw: &str) -> WgConf {
    let mut conf = WgConf::default();
    let mut section = String::new();
    let mut cur_peer: Option<WgConfPeer> = None;

    for raw_line in raw.lines() {
        let line = raw_line
            .split('#')
            .next()
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if let Some(p) = cur_peer.take() {
                if !p.public_key.is_empty() {
                    conf.peers.push(p);
                }
            }
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            if section == "peer" {
                cur_peer = Some(WgConfPeer::default());
            }
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if section == "interface" {
                match key.as_str() {
                    "listenport" => conf.listen_port = val.parse().ok(),
                    "address" => {
                        for a in val.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()) {
                            conf.addresses.push(a.to_string());
                        }
                    }
                    "mtu" => conf.mtu = val.parse().ok(),
                    _ => {}
                }
            } else if section == "peer" {
                if let Some(ref mut p) = cur_peer {
                    match key.as_str() {
                        "publickey" => p.public_key = val.to_string(),
                        "allowedips" => {
                            for a in val.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()) {
                                p.allowed_ips.push(a.to_string());
                            }
                        }
                        "endpoint" => p.endpoint = val.to_string(),
                        _ => {}
                    }
                }
            }
        }
    }
    if let Some(p) = cur_peer.take() {
        if !p.public_key.is_empty() {
            conf.peers.push(p);
        }
    }
    conf
}

#[derive(Debug, Clone, Default)]
pub struct WgUapiPeer {
    pub public_key: String,
    pub endpoint: String,
    pub last_handshake: u64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub allowed_ips: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct WgUapiState {
    pub listen_port: Option<u16>,
    pub peers: HashMap<String, WgUapiPeer>,
}

pub fn parse_wg_uapi_get(raw: &str) -> WgUapiState {
    let mut st = WgUapiState::default();
    let mut cur_key: Option<String> = None;
    for line in raw.lines() {
        let Some((k, v)) = line.trim_end_matches('\r').split_once('=') else {
            continue;
        };
        if k == "public_key" {
            if let Some(b64) = hex_to_base64(v) {
                st.peers.insert(
                    b64.clone(),
                    WgUapiPeer {
                        public_key: b64.clone(),
                        ..Default::default()
                    },
                );
                cur_key = Some(b64);
            } else {
                cur_key = None;
            }
        } else if k == "errno" {
            cur_key = None;
        } else if let Some(ref pk) = cur_key {
            if let Some(p) = st.peers.get_mut(pk) {
                match k {
                    "endpoint" => {
                        if !v.is_empty() && v != "(none)" {
                            p.endpoint = v.to_string();
                        }
                    }
                    "last_handshake_time_sec" => p.last_handshake = v.parse().unwrap_or(0),
                    "rx_bytes" => p.rx_bytes = v.parse().unwrap_or(0),
                    "tx_bytes" => p.tx_bytes = v.parse().unwrap_or(0),
                    "allowed_ip" if !v.is_empty() => p.allowed_ips.push(v.to_string()),
                    _ => {}
                }
            }
        } else if k == "listen_port" {
            st.listen_port = v.parse().ok();
        }
    }
    st
}

/// Query a live WireGuard UAPI Unix socket with `get=1\n\n` (strictly read-only).
pub async fn read_wg_uapi_socket(sock_path: &Path) -> Option<WgUapiState> {
    if !sock_path.exists() {
        return None;
    }
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream;
    use tokio::time::{timeout, Duration};

    let fut = async {
        let mut stream = UnixStream::connect(sock_path).await.ok()?;
        stream.write_all(b"get=1\n\n").await.ok()?;
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.windows(2).any(|w| w == b"\n\n") || buf.len() > 256 * 1024 {
                break;
            }
        }
        Some(parse_wg_uapi_get(&String::from_utf8_lossy(&buf)))
    };

    timeout(Duration::from_millis(500), fut).await.ok().flatten()
}

pub fn hex_to_base64(hex: &str) -> Option<String> {
    let h = hex.trim();
    if h.len() % 2 != 0 || h.is_empty() {
        return None;
    }
    let mut bytes = Vec::with_capacity(h.len() / 2);
    for i in (0..h.len()).step_by(2) {
        bytes.push(u8::from_str_radix(&h[i..i + 2], 16).ok()?);
    }
    Some(encode_base64(&bytes))
}

fn encode_base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let v = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((v >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((v >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((v >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(v & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Check `/proc/net/udp` and `/proc/net/udp6` for a bound local UDP port (pure `/proc`).
pub fn udp_port_listening(port: u16) -> bool {
    let want_hex = format!("{port:04X}");
    for path in ["/proc/net/udp", "/proc/net/udp6"] {
        if let Some(raw) = read_string_bounded(Path::new(path), 128 * 1024) {
            for line in raw.lines().skip(1) {
                let mut cols = line.split_whitespace();
                let _sl = cols.next();
                if let Some(local) = cols.next() {
                    if let Some((_, phex)) = local.rsplit_once(':') {
                        if phex.eq_ignore_ascii_case(&want_hex) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}
