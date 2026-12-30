//! Safe nftables match emitter.
//!
//! Emits either `ether saddr` (only for safe non-shared, non-LAA MAC identity)
//! or `ip saddr` / `ip6 saddr` sets (IdentityMode::Ip). When IdentityMode::Ip
//! has no addresses it fails closed with a typed error and NEVER falls back to
//! `ether saddr` (which could block an entire AP/repeater or Docker host).

use std::net::{Ipv4Addr, Ipv6Addr};

use crate::error::DeviceError;
use crate::model::{DeviceRecord, IdentityMode};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NftRuleTarget {
    pub ipv4: Option<Ipv4Addr>,
    pub ipv6: Option<Ipv6Addr>,
}

impl NftRuleTarget {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn ipv4(ip: Ipv4Addr) -> Self {
        Self {
            ipv4: Some(ip),
            ipv6: None,
        }
    }

    pub fn ipv6(ip: Ipv6Addr) -> Self {
        Self {
            ipv4: None,
            ipv6: Some(ip),
        }
    }

    pub fn both(ipv4: Ipv4Addr, ipv6: Ipv6Addr) -> Self {
        Self {
            ipv4: Some(ipv4),
            ipv6: Some(ipv6),
        }
    }
}

fn format_ipv4_set(addrs: &[Ipv4Addr]) -> Option<String> {
    match addrs.len() {
        0 => None,
        1 => Some(format!("ip saddr {}", addrs[0])),
        _ => {
            let list = addrs
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            Some(format!("ip saddr {{ {list} }}"))
        }
    }
}

fn format_ipv6_set(addrs: &[Ipv6Addr]) -> Option<String> {
    match addrs.len() {
        0 => None,
        1 => Some(format!("ip6 saddr {}", addrs[0])),
        _ => {
            let list = addrs
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            Some(format!("ip6 saddr {{ {list} }}"))
        }
    }
}

/// Emit a safe nft match expression for `record` honoring optional target
/// address filters.
pub fn emit_nft_match(
    record: &DeviceRecord,
    target: &NftRuleTarget,
) -> Result<String, DeviceError> {
    match record.identity_mode {
        IdentityMode::Ip => {
            if record.ipv4s.is_empty() && record.ipv6s.is_empty() {
                return Err(DeviceError::NoAddressesForIpMode(format!(
                    "device {} has zero IPv4/IPv6 addresses",
                    record.device_id
                )));
            }
            let all_targets = target.ipv4.is_none() && target.ipv6.is_none();
            let v4: Vec<Ipv4Addr> = match target.ipv4 {
                Some(ip) => {
                    if !record.ipv4s.contains(&ip) {
                        return Err(DeviceError::InvalidTargetAddress(format!(
                            "{ip} is not assigned to device {}",
                            record.device_id
                        )));
                    }
                    vec![ip]
                }
                None if all_targets => record.ipv4s.clone(),
                None => Vec::new(),
            };
            let v6: Vec<Ipv6Addr> = match target.ipv6 {
                Some(ip) => {
                    if !record.ipv6s.contains(&ip) {
                        return Err(DeviceError::InvalidTargetAddress(format!(
                            "{ip} is not assigned to device {}",
                            record.device_id
                        )));
                    }
                    vec![ip]
                }
                None if all_targets => record.ipv6s.clone(),
                None => Vec::new(),
            };
            let mut parts = Vec::new();
            if let Some(v) = format_ipv4_set(&v4) {
                parts.push(v);
            }
            if let Some(v) = format_ipv6_set(&v6) {
                parts.push(v);
            }
            if parts.is_empty() {
                return Err(DeviceError::NoAddressesForIpMode(format!(
                    "device {} has no selected IPv4/IPv6 target",
                    record.device_id
                )));
            }
            Ok(parts.join(" "))
        }
        IdentityMode::Mac => {
            // Safety: LAA (Docker/container) MACs default to IP mode. Only an
            // explicit user pin to Mac may emit ether saddr for LAA.
            let explicitly_pinned_mac = record.pinned_mode == Some(IdentityMode::Mac);
            if record.primary_mac.is_laa() && !explicitly_pinned_mac {
                return Err(DeviceError::UnsafeMacMode(format!(
                    "device {} has a locally-administered MAC but is not pinned to Mac",
                    record.device_id
                )));
            }
            let mac = record.primary_mac;
            let mut parts = vec![format!("ether saddr {mac}")];
            if let Some(ip) = target.ipv4 {
                if !record.ipv4s.contains(&ip) {
                    return Err(DeviceError::InvalidTargetAddress(format!(
                        "{ip} is not assigned to device {}",
                        record.device_id
                    )));
                }
                parts.push(format!("ip saddr {ip}"));
            }
            if let Some(ip) = target.ipv6 {
                if !record.ipv6s.contains(&ip) {
                    return Err(DeviceError::InvalidTargetAddress(format!(
                        "{ip} is not assigned to device {}",
                        record.device_id
                    )));
                }
                parts.push(format!("ip6 saddr {ip}"));
            }
            Ok(parts.join(" "))
        }
    }
}

/// Emit match using all known addresses on the record (default target).
pub fn emit_match(record: &DeviceRecord) -> Result<String, DeviceError> {
    emit_nft_match(record, &NftRuleTarget::default())
}
