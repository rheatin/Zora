//! Runtime bridge wiring `zora-device-id` (`DeviceResolver` + `emit_nft_match`)
//! into `ZoraDispatcher`, `history.db` `device_aliases`, and `nft_batch`.

use std::time::Instant;

use serde_json::{json, Value};
use zora_device_id::{
    emit_nft_match, parse_ipv4, parse_ipv6, parse_mac, DeviceId, DeviceRecord, DeviceResolver,
    IdentityMode, NftRuleTarget,
};

use crate::history_db::DeviceAliasRow;
use crate::nft_batch::validate_nft_mac;

/// Hydrate persisted reversible merge aliases from `history.db` into `DeviceResolver`.
pub(crate) fn hydrate_aliases(resolver: &mut DeviceResolver, rows: &[DeviceAliasRow]) {
    let now = Instant::now();
    for row in rows {
        let (Ok(src), Ok(dst)) = (DeviceId::parse(&row.src_id), DeviceId::parse(&row.dst_id)) else {
            continue;
        };
        if resolver.resolve_record(&src).is_some() && resolver.resolve_record(&dst).is_some() {
            let _ = resolver.merge(&src, &dst, now);
        }
    }
}

/// Feed IPv4/MAC and IPv6/MAC observations from ARP/DHCP/NDP into `DeviceResolver`.
pub(crate) fn observe_device_ip(
    resolver: &mut DeviceResolver,
    mac_raw: &str,
    ip_raw: &str,
    now: Instant,
) -> Option<DeviceId> {
    let mac = parse_mac(mac_raw).ok()?;
    if let Ok(v4) = parse_ipv4(ip_raw) {
        return Some(resolver.observe_ipv4(mac, v4, now));
    }
    if let Ok(v6) = parse_ipv6(ip_raw) {
        return Some(resolver.observe_ipv6(mac, v6, now));
    }
    None
}

/// Emit safe per-family nftables match expressions for a device MAC/ID via
/// `zora_device_id::emit_nft_match`.
///
/// Guarantees:
/// - `IdentityMode::Ip` (Docker `02:42:*`, shared AP/repeater MAC, or IP-pinned)
///   ALWAYS emits per-family `ip saddr` / `ip6 saddr` expressions and NEVER `ether saddr`.
/// - `IdentityMode::Mac` emits `ether saddr` (including `{ m1, m2 }` for merged aliases).
/// - Unrecorded non-Docker MACs fall back cleanly to validated `ether saddr {mac}`.
pub(crate) fn resolve_nft_matches_for_mac(
    resolver: &DeviceResolver,
    mac_or_id: &str,
) -> Result<Vec<String>, String> {
    let trimmed = mac_or_id.trim();
    // 1. Direct DeviceId lookup (e.g. `dev_...`)
    if let Ok(dev_id) = DeviceId::parse(trimmed) {
        if let Some(rec) = resolver.resolve_record(&dev_id) {
            return emit_nft_match(rec, &NftRuleTarget::none()).map_err(|e| e.to_string());
        }
    }
    // 2. MAC lookup -> emit match expressions for all canonical records holding this MAC
    if let Ok(mac) = parse_mac(trimmed) {
        let recs = resolver.records_for_mac(&mac);
        if !recs.is_empty() {
            let mut exprs = Vec::new();
            for rec in recs {
                let mut part =
                    emit_nft_match(rec, &NftRuleTarget::none()).map_err(|e| e.to_string())?;
                exprs.append(&mut part);
            }
            exprs.sort();
            exprs.dedup();
            return Ok(exprs);
        }
        // Unrecorded Docker bridge MAC (02:42:*): never emit unsafe L2 ether saddr.
        if mac.is_docker() {
            return Err(format!(
                "refusing ether saddr match for unrecorded Docker MAC {}",
                mac
            ));
        }
        let norm = validate_nft_mac(&mac.to_string())?;
        return Ok(vec![format!("ether saddr {norm}")]);
    }
    Err(format!("invalid device identifier or MAC: {trimmed}"))
}

/// Serialize a `DeviceRecord` into a compact JSON view for RPC responses.
pub(crate) fn record_to_json(rec: &DeviceRecord) -> Value {
    let mode_str = match rec.identity_mode {
        IdentityMode::Mac => "mac",
        IdentityMode::Ip => "ip",
    };
    let pinned_str = rec.pinned_mode.map(|m| match m {
        IdentityMode::Mac => "mac",
        IdentityMode::Ip => "ip",
    });
    let mut macs: Vec<String> = vec![rec.primary_mac.to_string()];
    macs.extend(rec.alias_macs.iter().map(ToString::to_string));
    let ipv4s: Vec<String> = rec.ipv4s.iter().map(ToString::to_string).collect();
    let ipv6s: Vec<String> = rec.ipv6s.iter().map(ToString::to_string).collect();
    json!({
        "device_id": rec.device_id.as_str(),
        "identity_mode": mode_str,
        "pinned_mode": pinned_str,
        "macs": macs,
        "ipv4s": ipv4s,
        "ipv6s": ipv6s,
    })
}

pub(crate) fn parse_pin_mode(raw: &str) -> Result<Option<IdentityMode>, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" | "none" => Ok(None),
        "mac" => Ok(Some(IdentityMode::Mac)),
        "ip" => Ok(Some(IdentityMode::Ip)),
        other => Err(format!("invalid pin mode '{other}': expected mac, ip, or auto")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_docker_and_shared_mac_never_emit_ether_saddr() {
        let mut resolver = DeviceResolver::new();
        let now = Instant::now();

        // Docker 02:42:* automatically selects IdentityMode::Ip -> ip saddr only.
        let d_id = observe_device_ip(&mut resolver, "02:42:ac:11:00:02", "172.17.0.2", now).unwrap();
        let exprs = resolve_nft_matches_for_mac(&resolver, d_id.as_str()).unwrap();
        assert_eq!(exprs, vec!["ip saddr 172.17.0.2"]);
        assert!(exprs.iter().all(|e| !e.contains("ether saddr")));

        // Private Wi-Fi LAA stays IdentityMode::Mac unless shared.
        let laa_id =
            observe_device_ip(&mut resolver, "0a:11:22:33:44:55", "192.168.1.50", now).unwrap();
        let laa_exprs = resolve_nft_matches_for_mac(&resolver, laa_id.as_str()).unwrap();
        assert_eq!(laa_exprs, vec!["ether saddr 0a:11:22:33:44:55"]);

        // Pinning a MAC device to IP switches emitted match to ip saddr immediately.
        resolver
            .set_pinned_mode(&laa_id, Some(IdentityMode::Ip), now)
            .unwrap();
        let pinned_exprs = resolve_nft_matches_for_mac(&resolver, "0a:11:22:33:44:55").unwrap();
        assert_eq!(pinned_exprs, vec!["ip saddr 192.168.1.50"]);
        assert!(pinned_exprs.iter().all(|e| !e.contains("ether saddr")));
    }

    #[test]
    fn test_merge_and_undo_emit_combined_then_restored_matches() {
        let mut resolver = DeviceResolver::new();
        let now = Instant::now();
        let a = observe_device_ip(&mut resolver, "aa:bb:cc:dd:ee:01", "192.168.1.11", now).unwrap();
        let b = observe_device_ip(&mut resolver, "aa:bb:cc:dd:ee:02", "192.168.1.11", now).unwrap();

        let rec = resolver.merge(&a, &b, now).unwrap();
        let merged_exprs = resolve_nft_matches_for_mac(&resolver, b.as_str()).unwrap();
        assert_eq!(
            merged_exprs,
            vec!["ether saddr { aa:bb:cc:dd:ee:01, aa:bb:cc:dd:ee:02 }"]
        );

        resolver.undo_merge(&rec.alias_key).unwrap();
        assert_eq!(
            resolve_nft_matches_for_mac(&resolver, a.as_str()).unwrap(),
            vec!["ether saddr aa:bb:cc:dd:ee:01"]
        );
        assert_eq!(
            resolve_nft_matches_for_mac(&resolver, b.as_str()).unwrap(),
            vec!["ether saddr aa:bb:cc:dd:ee:02"]
        );
    }
}
