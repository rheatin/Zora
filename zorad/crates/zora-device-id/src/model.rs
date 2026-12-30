//! Opaque device IDs, strict MAC/IP parsers, identity modes and shared-MAC
//! (AP/repeater) detection.

use std::collections::HashMap;
use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::error::DeviceError;

pub const SHARED_MAC_GRACE_DEFAULT: Duration = Duration::from_secs(30);
pub const SHARED_MAC_ACTIVE_TTL_DEFAULT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdentityMode {
    Mac,
    Ip,
}

impl IdentityMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mac => "mac",
            Self::Ip => "ip",
        }
    }
}

impl fmt::Display for IdentityMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for IdentityMode {
    type Err = DeviceError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mac" => Ok(Self::Mac),
            "ip" => Ok(Self::Ip),
            other => Err(DeviceError::InvalidDeviceId(format!(
                "invalid identity mode '{other}'"
            ))),
        }
    }
}

/// Stable opaque device identifier (`dev_<32 lowercase hex>`). Never derived
/// directly from a raw MAC/IP string as a foreign key; SHA-256 canonical seed
/// hashing keeps it opaque and fixed-width.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId(String);

impl DeviceId {
    fn from_seed(seed: &str) -> Self {
        let digest = Sha256::digest(seed.as_bytes());
        let mut out = String::from("dev_");
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for b in digest.iter().take(16) {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
        Self(out)
    }

    pub fn for_mac(mac: MacAddr) -> Self {
        Self::from_seed(&format!("mac:{}", mac.as_canonical()))
    }

    pub fn for_ipv4(ip: Ipv4Addr) -> Self {
        Self::from_seed(&format!("ipv4:{ip}"))
    }

    pub fn for_ipv6(ip: Ipv6Addr) -> Self {
        Self::from_seed(&format!("ipv6:{ip}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn parse(raw: &str) -> Result<Self, DeviceError> {
        let v = raw;
        if v.len() != 36 || !v.starts_with("dev_") {
            return Err(DeviceError::InvalidDeviceId(raw.to_string()));
        }
        if !v[4..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(DeviceError::InvalidDeviceId(raw.to_string()));
        }
        Ok(Self(v.to_string()))
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for DeviceId {
    type Err = DeviceError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Strict 48-bit MAC address parser/normalizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MacAddr([u8; 6]);

impl MacAddr {
    pub fn new(octets: [u8; 6]) -> Self {
        Self(octets)
    }

    pub fn octets(&self) -> [u8; 6] {
        self.0
    }

    pub fn parse(raw: &str) -> Result<Self, DeviceError> {
        let s = raw;
        if s.len() != 17 || s.chars().any(char::is_whitespace) {
            return Err(DeviceError::InvalidMac(raw.to_string()));
        }
        let sep = s.as_bytes()[2];
        if sep != b':' && sep != b'-' {
            return Err(DeviceError::InvalidMac(raw.to_string()));
        }
        let mut octets = [0u8; 6];
        for (i, chunk) in s.split(sep as char).enumerate() {
            if i >= 6 || chunk.len() != 2 {
                return Err(DeviceError::InvalidMac(raw.to_string()));
            }
            if !chunk.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(DeviceError::InvalidMac(raw.to_string()));
            }
            octets[i] = u8::from_str_radix(chunk, 16)
                .map_err(|_| DeviceError::InvalidMac(raw.to_string()))?;
        }
        // Reject mixed separators / extra groups.
        if s.matches(sep as char).count() != 5 {
            return Err(DeviceError::InvalidMac(raw.to_string()));
        }
        Ok(Self(octets))
    }

    /// Locally administered address bit (`(mac[0] & 0x02) != 0`).
    pub fn is_laa(&self) -> bool {
        (self.0[0] & 0x02) != 0
    }

    /// Multicast/broadcast bit.
    pub fn is_multicast(&self) -> bool {
        (self.0[0] & 0x01) != 0
    }

    /// Docker bridge default `02:42:*` locally-administered address family.
    pub fn is_docker(&self) -> bool {
        self.0[0] == 0x02 && self.0[1] == 0x42
    }

    pub fn as_canonical(&self) -> String {
        format!(
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            self.0[0], self.0[1], self.0[2], self.0[3], self.0[4], self.0[5]
        )
    }
}

impl fmt::Display for MacAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_canonical())
    }
}

impl FromStr for MacAddr {
    type Err = DeviceError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

pub fn parse_mac(raw: &str) -> Result<MacAddr, DeviceError> {
    MacAddr::parse(raw)
}

pub fn parse_ipv4(raw: &str) -> Result<Ipv4Addr, DeviceError> {
    let s = raw;
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return Err(DeviceError::InvalidIpv4(raw.to_string()));
    }
    s.parse::<Ipv4Addr>()
        .map_err(|_| DeviceError::InvalidIpv4(raw.to_string()))
}

pub fn parse_ipv6(raw: &str) -> Result<Ipv6Addr, DeviceError> {
    let s = raw;
    if s.is_empty() || s.chars().any(char::is_whitespace) || s.contains('%') {
        return Err(DeviceError::InvalidIpv6(raw.to_string()));
    }
    s.parse::<Ipv6Addr>()
        .map_err(|_| DeviceError::InvalidIpv6(raw.to_string()))
}

/// One resolved device record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRecord {
    pub device_id: DeviceId,
    pub primary_mac: MacAddr,
    pub alias_macs: Vec<MacAddr>,
    pub ipv4s: Vec<Ipv4Addr>,
    pub ipv6s: Vec<Ipv6Addr>,
    pub identity_mode: IdentityMode,
    pub pinned_mode: Option<IdentityMode>,
    pub first_seen: Instant,
    pub last_seen: Instant,
}

impl DeviceRecord {
    pub fn has_laa_primary(&self) -> bool {
        self.primary_mac.is_laa()
    }

    pub fn is_docker(&self) -> bool {
        self.primary_mac.is_docker() || self.alias_macs.iter().any(MacAddr::is_docker)
    }

    /// Recompute the effective identity mode from pinned override + MAC class.
    /// Shared-MAC switching is applied by `DeviceResolver`.
    pub fn effective_mode(&self, shared_mac: bool) -> IdentityMode {
        if let Some(pinned) = self.pinned_mode {
            return pinned;
        }
        if shared_mac || self.primary_mac.is_laa() {
            IdentityMode::Ip
        } else {
            IdentityMode::Mac
        }
    }

    pub fn sort_dedup(&mut self) {
        self.alias_macs.sort();
        self.alias_macs.dedup();
        self.ipv4s.sort();
        self.ipv4s.dedup();
        self.ipv6s.sort();
        self.ipv6s.dedup();
    }
}

/// Configurable shared-MAC / AP-repeater detector using monotonic `Instant`.
#[derive(Debug, Clone)]
pub struct SharedMacDetector {
    grace: Duration,
    active_ttl: Duration,
    by_mac: HashMap<MacAddr, MacShareState>,
}

#[derive(Debug, Clone, Default)]
struct MacShareState {
    active_ips: HashMap<Ipv4Addr, Instant>,
    shared_since: Option<Instant>,
}

impl Default for SharedMacDetector {
    fn default() -> Self {
        Self::new(SHARED_MAC_GRACE_DEFAULT, SHARED_MAC_ACTIVE_TTL_DEFAULT)
    }
}

impl SharedMacDetector {
    pub fn new(grace: Duration, active_ttl: Duration) -> Self {
        Self {
            grace,
            active_ttl,
            by_mac: HashMap::new(),
        }
    }

    pub fn grace(&self) -> Duration {
        self.grace
    }

    pub fn active_ttl(&self) -> Duration {
        self.active_ttl
    }

    fn prune_state(state: &mut MacShareState, now: Instant, ttl: Duration) {
        state
            .active_ips
            .retain(|_, last| now.saturating_duration_since(*last) <= ttl);
        if state.active_ips.len() <= 1 {
            state.shared_since = None;
        }
    }

    /// Record an active IPv4 lease/neighbor observation for `mac`.
    pub fn observe_ipv4(&mut self, mac: MacAddr, ip: Ipv4Addr, now: Instant) -> bool {
        let state = self.by_mac.entry(mac).or_default();
        state.active_ips.insert(ip, now);
        Self::prune_state(state, now, self.active_ttl);
        if state.active_ips.len() > 1 {
            if state.shared_since.is_none() {
                state.shared_since = Some(now);
            }
        } else {
            state.shared_since = None;
        }
        self.is_shared(&mac, now)
    }

    /// Whether `mac` currently has >1 active IPv4 beyond the grace threshold.
    pub fn is_shared(&mut self, mac: &MacAddr, now: Instant) -> bool {
        let Some(state) = self.by_mac.get_mut(mac) else {
            return false;
        };
        Self::prune_state(state, now, self.active_ttl);
        if state.active_ips.len() <= 1 {
            return false;
        }
        state
            .shared_since
            .map(|since| now.saturating_duration_since(since) > self.grace)
            .unwrap_or(false)
    }

    /// Active IPv4 set for `mac` after pruning stale observations.
    pub fn active_ipv4s(&mut self, mac: &MacAddr, now: Instant) -> Vec<Ipv4Addr> {
        let Some(state) = self.by_mac.get_mut(mac) else {
            return Vec::new();
        };
        Self::prune_state(state, now, self.active_ttl);
        let mut ips: Vec<Ipv4Addr> = state.active_ips.keys().copied().collect();
        ips.sort();
        ips
    }

    /// Macs currently tracked (after pruning) whose active IPv4 count is >1.
    pub fn candidate_shared_macs(&mut self, now: Instant) -> Vec<MacAddr> {
        let ttl = self.active_ttl;
        let mut macs = Vec::new();
        for (mac, state) in self.by_mac.iter_mut() {
            Self::prune_state(state, now, ttl);
            if state.active_ips.len() > 1 {
                macs.push(*mac);
            }
        }
        macs.sort();
        macs
    }

    pub fn forget_mac(&mut self, mac: &MacAddr) {
        self.by_mac.remove(mac);
    }
}
