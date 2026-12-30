use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use zora_device_id::{
    emit_match, emit_nft_match, parse_ipv4, parse_ipv6, parse_mac, DeviceError, DeviceId,
    DeviceRecord, DeviceResolver, IdentityMode, MacAddr, NftRuleTarget,
};

fn bytes_grouped_by_canonical(
    resolver: &DeviceResolver,
    history: &HashMap<DeviceId, u64>,
) -> HashMap<DeviceId, u64> {
    let mut out: HashMap<DeviceId, u64> = HashMap::new();
    for (id, bytes) in history {
        let root = resolver.canonical_id(id);
        *out.entry(root).or_insert(0) += *bytes;
    }
    out
}

#[test]
fn strict_parsers_and_opaque_device_ids() {
    let mac = parse_mac("AA-BB-CC-DD-EE-FF").unwrap();
    assert_eq!(mac.as_canonical(), "aa:bb:cc:dd:ee:ff");
    assert!(parse_mac("02:42:ac:11:00:02").unwrap().is_laa());
    assert!(parse_mac("02:42:ac:11:00:02").unwrap().is_docker());
    assert!(!parse_mac("00:11:22:33:44:55").unwrap().is_laa());

    for bad in [
        "",
        "aa:bb:cc:dd:ee",
        "aa:bb:cc:dd:ee:ff:00",
        "aa:bb:cc:dd:ee:gg",
        "aa:bb:cc:dd:ee:ff; drop",
        "aa:bb:cc:dd-ee:ff",
        " aabbccddeeff ",
        " aa:bb:cc:dd:ee:ff ",
    ] {
        assert!(parse_mac(bad).is_err(), "bad MAC accepted: {bad:?}");
    }
    assert!(parse_ipv4("192.168.1.10").is_ok());
    for bad in [
        "",
        "999.1.1.1",
        "1.2.3.4; drop",
        "1.2.3",
        "1.2.3.4 extra",
        " 1.2.3.4 ",
    ] {
        assert!(parse_ipv4(bad).is_err(), "bad IPv4 accepted: {bad:?}");
    }
    assert!(parse_ipv6("2001:db8::1").is_ok());
    for bad in [
        "",
        "2001:db8::1%eth0",
        "gggg::1",
        "2001:db8::1; drop",
        " 2001:db8::1 ",
    ] {
        assert!(parse_ipv6(bad).is_err(), "bad IPv6 accepted: {bad:?}");
    }

    let id = DeviceId::for_mac(mac);
    assert!(id.as_str().starts_with("dev_"));
    assert_eq!(id.as_str().len(), 36);
    assert!(!id.as_str().contains("aa:bb"));
    assert!(!id.as_str().contains("aa") || id.as_str().find("aa").unwrap() >= 4);
    assert_eq!(DeviceId::parse(id.as_str()).unwrap(), id);
    assert_eq!(id.as_str().parse::<DeviceId>().unwrap(), id);
    assert!(DeviceId::parse("aa:bb:cc:dd:ee:ff").is_err());
    assert!(DeviceId::parse("dev_short").is_err());
    assert_eq!(id, DeviceId::for_mac(mac), "DeviceId must be stable");
}

#[test]
fn five_clients_behind_repeater_mac_split_to_ip_mode_after_grace() {
    let t0 = Instant::now();
    let repeater = parse_mac("00:11:22:33:44:55").unwrap(); // non-LAA unicast
    let ips: Vec<Ipv4Addr> = (10..15)
        .map(|last| format!("192.168.1.{last}").parse().unwrap())
        .collect();
    let mut resolver = DeviceResolver::new();

    for ip in &ips {
        resolver.observe_ipv4(repeater, *ip, t0);
    }
    // Within grace threshold: still one MAC-keyed record, not yet switched.
    resolver.refresh_modes(t0 + Duration::from_secs(10));
    let early = resolver.records_for_mac(&repeater);
    assert_eq!(early.len(), 1);
    assert_eq!(early[0].identity_mode, IdentityMode::Mac);
    assert_eq!(early[0].ipv4s.len(), 5);

    // Beyond 30s monotonic grace: all 5 clients split and switch to Ip mode.
    resolver.refresh_modes(t0 + Duration::from_secs(31));
    let records = resolver.records_for_mac(&repeater);
    assert_eq!(
        records.len(),
        5,
        "one record per IPv4 client behind repeater"
    );
    for rec in &records {
        assert_eq!(rec.identity_mode, IdentityMode::Ip);
        assert_eq!(rec.primary_mac, repeater);
        assert_eq!(rec.ipv4s.len(), 1);
        assert_eq!(rec.pinned_mode, None);
        let expr = emit_match(rec).unwrap();
        assert!(expr.contains("ip saddr"), "{expr}");
        assert!(
            !expr.contains("ether saddr"),
            "must never block whole AP: {expr}"
        );
    }
    // Blocking one specific client targets only its IP.
    let one = resolver.record_by_ipv4(ips[2]).unwrap();
    let expr = emit_nft_match(one, &NftRuleTarget::ipv4(ips[2])).unwrap();
    assert_eq!(expr, format!("ip saddr {}", ips[2]));
    assert!(!expr.contains("ether saddr"));
    // All five IPs are covered exactly once.
    let mut all_ips: Vec<Ipv4Addr> = records.iter().map(|r| r.ipv4s[0]).collect();
    all_ips.sort();
    assert_eq!(all_ips, ips);
}

#[test]
fn rotating_ipv6_slaac_privacy_addresses_correlate_to_one_device_id() {
    let t0 = Instant::now();
    let mac = parse_mac("00:11:22:33:44:55").unwrap();
    let mut resolver = DeviceResolver::new();
    let mut first_id: Option<DeviceId> = None;
    for i in 0..10u16 {
        let ip: Ipv6Addr = format!("2001:db8::{:x}", 0x1000 + i).parse().unwrap();
        let id = resolver.observe_ipv6(mac, ip, t0 + Duration::from_secs(i as u64));
        if let Some(prev) = &first_id {
            assert_eq!(
                &id, prev,
                "rotating RFC 4941 addresses must stay one DeviceId"
            );
        } else {
            first_id = Some(id.clone());
        }
    }
    assert_eq!(resolver.len(), 1, "zero ghost device explosion");
    let id = first_id.unwrap();
    let rec = resolver.record(&id).unwrap();
    assert_eq!(rec.ipv6s.len(), 10);
    assert_eq!(rec.identity_mode, IdentityMode::Mac);
    assert_eq!(rec.primary_mac, mac);
    // Dual-stack IPv4 + IPv6 observation also keeps the same MAC identity.
    let v4: Ipv4Addr = "192.168.1.20".parse().unwrap();
    let id2 = resolver
        .observe_dual(mac, Some(v4), Some("2001:db8::ffff".parse().unwrap()), t0)
        .unwrap();
    assert_eq!(id2, id);
    let rec = resolver.record(&id).unwrap();
    assert_eq!(rec.ipv4s, vec![v4]);
    assert_eq!(rec.ipv6s.len(), 11);
}

#[test]
fn docker_laa_macs_default_to_ip_mode_with_ip_only_matching() {
    let t0 = Instant::now();
    let mut resolver = DeviceResolver::new();
    let mut count = 0usize;
    for i in 0..50u8 {
        let last = i + 1;
        let mac = parse_mac(&format!("02:42:ac:11:00:{:02x}", 0x10 + i)).unwrap();
        assert!(mac.is_laa() && mac.is_docker());
        let ip: Ipv4Addr = format!("172.17.0.{last}").parse().unwrap();
        let id = resolver.observe_ipv4(mac, ip, t0);
        let rec = resolver.record(&id).unwrap();
        assert_eq!(
            rec.identity_mode,
            IdentityMode::Ip,
            "Docker LAA defaults to Ip"
        );
        assert_eq!(rec.primary_mac, mac);
        assert_eq!(rec.ipv4s, vec![ip]);
        let expr = emit_match(rec).unwrap();
        assert!(expr.contains("ip saddr"));
        assert!(
            !expr.contains("ether saddr"),
            "LAA must never emit ether saddr"
        );
        // Explicit pin to Mac is honored for user override.
        resolver.pin_mode(&id, IdentityMode::Mac, t0).unwrap();
        let pinned = resolver.record(&id).unwrap();
        assert_eq!(pinned.identity_mode, IdentityMode::Mac);
        assert_eq!(pinned.pinned_mode, Some(IdentityMode::Mac));
        assert!(emit_match(pinned).unwrap().contains("ether saddr"));
        resolver.unpin_mode(&id, t0).unwrap();
        assert_eq!(
            resolver.record(&id).unwrap().identity_mode,
            IdentityMode::Ip
        );
        count += 1;
    }
    assert_eq!(count, 50);
    assert_eq!(
        resolver.len(),
        50,
        "50 distinct Docker clients remain 50 records"
    );
    assert!(resolver
        .canonical_records()
        .iter()
        .all(|r| r.identity_mode == IdentityMode::Ip));
}

#[test]
fn reversible_merge_conservation_and_exact_undo_with_cycle_rejection() {
    let t0 = Instant::now();
    let mut resolver = DeviceResolver::new();
    let mac_a = parse_mac("00:11:22:33:44:01").unwrap();
    let mac_b = parse_mac("00:11:22:33:44:02").unwrap();
    let ip_a: Ipv4Addr = "192.168.1.101".parse().unwrap();
    let ip_b: Ipv4Addr = "192.168.1.102".parse().unwrap();
    let a = resolver
        .observe_dual(
            mac_a,
            Some(ip_a),
            Some("2001:db8::101".parse().unwrap()),
            t0,
        )
        .unwrap();
    let b = resolver
        .observe_dual(
            mac_b,
            Some(ip_b),
            Some("2001:db8::102".parse().unwrap()),
            t0,
        )
        .unwrap();

    let mut history: HashMap<DeviceId, u64> = HashMap::new();
    history.insert(a.clone(), 100);
    history.insert(b.clone(), 250);
    assert_eq!(bytes_grouped_by_canonical(&resolver, &history)[&b], 250);

    let merge = resolver.merge(&a, &b, t0 + Duration::from_secs(1)).unwrap();
    assert_eq!(merge.src_id, a);
    assert_eq!(merge.dst_id, b);
    assert!(merge.alias_key.contains(&a.to_string()));
    assert_eq!(merge.undo_snapshot.src_record.device_id, a);
    assert_eq!(merge.undo_snapshot.dst_record.device_id, b);
    assert_eq!(resolver.canonical_id(&a), b);
    assert_eq!(resolver.canonical_id(&b), b);
    let merged = resolver.resolve_record(&a).unwrap();
    assert_eq!(merged.device_id, b);
    assert!(merged.alias_macs.contains(&mac_a));
    assert!(merged.ipv4s.contains(&ip_a) && merged.ipv4s.contains(&ip_b));
    assert_eq!(merged.ipv6s.len(), 2);
    let grouped = bytes_grouped_by_canonical(&resolver, &history);
    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[&b], 350, "sum(merged) == sum(A) + sum(B)");
    assert_eq!(grouped.values().sum::<u64>(), 350);

    // Self-merge and reverse cycle are rejected.
    assert_eq!(
        resolver.merge(&a, &a, t0).unwrap_err(),
        DeviceError::SelfMerge
    );
    assert_eq!(
        resolver.merge(&b, &a, t0).unwrap_err(),
        DeviceError::MergeCycle
    );
    assert_eq!(
        resolver.canonical_id(&a),
        b,
        "rejected merge must not alter graph"
    );

    resolver.undo_merge(&merge.alias_key).unwrap();
    assert_eq!(resolver.canonical_id(&a), a);
    assert_eq!(resolver.canonical_id(&b), b);
    let grouped = bytes_grouped_by_canonical(&resolver, &history);
    assert_eq!(grouped[&a], 100, "exact original split restored for A");
    assert_eq!(grouped[&b], 250, "exact original split restored for B");
    let rec_a = resolver.record(&a).unwrap();
    let rec_b = resolver.record(&b).unwrap();
    assert_eq!(rec_a.ipv4s, vec![ip_a]);
    assert_eq!(rec_b.ipv4s, vec![ip_b]);
    assert_eq!(rec_b.alias_macs.len(), 0);
    assert!(resolver.undo_merge(&merge.alias_key).is_err());
}

#[test]
fn chain_merge_resolves_to_root_and_undo_restores_each_stage() {
    let t0 = Instant::now();
    let mut resolver = DeviceResolver::new();
    let macs = [
        parse_mac("00:11:22:33:44:11").unwrap(),
        parse_mac("00:11:22:33:44:12").unwrap(),
        parse_mac("00:11:22:33:44:13").unwrap(),
    ];
    let ips: Vec<Ipv4Addr> = ["192.168.1.11", "192.168.1.12", "192.168.1.13"]
        .iter()
        .map(|s| s.parse().unwrap())
        .collect();
    let a = resolver.observe_ipv4(macs[0], ips[0], t0);
    let b = resolver.observe_ipv4(macs[1], ips[1], t0);
    let c = resolver.observe_ipv4(macs[2], ips[2], t0);

    let m1 = resolver.merge(&a, &b, t0 + Duration::from_secs(1)).unwrap();
    let m2 = resolver.merge(&b, &c, t0 + Duration::from_secs(2)).unwrap();
    assert_eq!(resolver.canonical_id(&a), c);
    assert_eq!(resolver.canonical_id(&b), c);
    assert_eq!(resolver.canonical_id(&c), c);

    let mut history: HashMap<DeviceId, u64> = HashMap::new();
    history.insert(a.clone(), 10);
    history.insert(b.clone(), 20);
    history.insert(c.clone(), 30);
    let grouped = bytes_grouped_by_canonical(&resolver, &history);
    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[&c], 60);
    assert_eq!(resolver.resolve_record(&a).unwrap().ipv4s.len(), 3);

    // Undo an older link safely while B->C remains active: A separates,
    // B/C stay merged and the recomputed record contains B+C only.
    resolver.undo_merge(&m1.alias_key).unwrap();
    assert_eq!(resolver.canonical_id(&a), a);
    assert_eq!(resolver.canonical_id(&b), c);
    assert_eq!(resolver.canonical_id(&c), c);
    let grouped = bytes_grouped_by_canonical(&resolver, &history);
    assert_eq!(grouped[&a], 10);
    assert_eq!(grouped[&c], 50);
    assert_eq!(resolver.resolve_record(&b).unwrap().ipv4s.len(), 2);

    // Undo B->C: exact original A/B/C split restored.
    resolver.undo_merge(&m2.alias_key).unwrap();
    assert_eq!(resolver.canonical_id(&a), a);
    assert_eq!(resolver.canonical_id(&b), b);
    assert_eq!(resolver.canonical_id(&c), c);
    let grouped = bytes_grouped_by_canonical(&resolver, &history);
    assert_eq!(grouped[&a], 10);
    assert_eq!(grouped[&b], 20);
    assert_eq!(grouped[&c], 30);
    assert_eq!(resolver.active_merge_count(), 0);
}

#[test]
fn nft_emitter_fails_closed_for_ip_mode_without_addresses_and_validates_targets() {
    let now = Instant::now();
    let docker_mac = parse_mac("02:42:ac:11:00:99").unwrap();
    let empty_ip_record = DeviceRecord {
        device_id: DeviceId::for_mac(docker_mac),
        primary_mac: docker_mac,
        alias_macs: vec![],
        ipv4s: vec![],
        ipv6s: vec![],
        identity_mode: IdentityMode::Ip,
        pinned_mode: Some(IdentityMode::Ip),
        first_seen: now,
        last_seen: now,
    };
    let err = emit_match(&empty_ip_record).unwrap_err();
    assert!(matches!(err, DeviceError::NoAddressesForIpMode(_)));
    assert!(err.to_string().contains("refusing ether fallback"));

    // Unpinned LAA record forced to Mac mode is refused by emitter.
    let unsafe_mac_record = DeviceRecord {
        identity_mode: IdentityMode::Mac,
        pinned_mode: None,
        ..empty_ip_record.clone()
    };
    assert!(matches!(
        emit_match(&unsafe_mac_record).unwrap_err(),
        DeviceError::UnsafeMacMode(_)
    ));

    let ip4: Ipv4Addr = "192.168.1.50".parse().unwrap();
    let ip6: Ipv6Addr = "2001:db8::50".parse().unwrap();
    let ip_mode_record = DeviceRecord {
        ipv4s: vec![ip4],
        ipv6s: vec![ip6],
        identity_mode: IdentityMode::Ip,
        pinned_mode: None,
        ..empty_ip_record
    };
    let both = emit_nft_match(&ip_mode_record, &NftRuleTarget::default()).unwrap();
    assert_eq!(both, format!("ip saddr {ip4} ip6 saddr {ip6}"));
    assert!(!both.contains("ether saddr"));
    let v4_only = emit_nft_match(&ip_mode_record, &NftRuleTarget::ipv4(ip4)).unwrap();
    assert_eq!(v4_only, format!("ip saddr {ip4}"));
    assert!(emit_nft_match(
        &ip_mode_record,
        &NftRuleTarget::ipv4("192.168.1.51".parse().unwrap())
    )
    .is_err());

    // Safe Mac identity with optional target address filters.
    let safe_mac: MacAddr = parse_mac("00:11:22:33:44:55").unwrap();
    let mac_record = DeviceRecord {
        device_id: DeviceId::for_mac(safe_mac),
        primary_mac: safe_mac,
        alias_macs: vec![],
        ipv4s: vec![ip4],
        ipv6s: vec![ip6],
        identity_mode: IdentityMode::Mac,
        pinned_mode: None,
        first_seen: now,
        last_seen: now,
    };
    assert_eq!(
        emit_match(&mac_record).unwrap(),
        format!("ether saddr {safe_mac}")
    );
    assert_eq!(
        emit_nft_match(&mac_record, &NftRuleTarget::both(ip4, ip6)).unwrap(),
        format!("ether saddr {safe_mac} ip saddr {ip4} ip6 saddr {ip6}")
    );
}

#[test]
fn sibling_merge_undo_recomputes_remaining_children() {
    let t0 = Instant::now();
    let mut resolver = DeviceResolver::new();
    let macs = [
        parse_mac("00:11:22:33:44:21").unwrap(),
        parse_mac("00:11:22:33:44:22").unwrap(),
        parse_mac("00:11:22:33:44:23").unwrap(),
    ];
    let ips: Vec<Ipv4Addr> = ["192.168.1.21", "192.168.1.22", "192.168.1.23"]
        .iter()
        .map(|s| s.parse().unwrap())
        .collect();
    let a = resolver.observe_ipv4(macs[0], ips[0], t0);
    let b = resolver.observe_ipv4(macs[1], ips[1], t0);
    let x = resolver.observe_ipv4(macs[2], ips[2], t0);
    let m1 = resolver.merge(&a, &b, t0).unwrap();
    let m2 = resolver.merge(&x, &b, t0).unwrap();
    assert_eq!(resolver.canonical_id(&a), b);
    assert_eq!(resolver.canonical_id(&x), b);
    assert_eq!(resolver.resolve_record(&b).unwrap().ipv4s.len(), 3);

    // Undo A->B while X->B is still active: B keeps X and loses A.
    resolver.undo_merge(&m1.alias_key).unwrap();
    assert_eq!(resolver.canonical_id(&a), a);
    assert_eq!(resolver.canonical_id(&x), b);
    assert_eq!(resolver.canonical_id(&b), b);
    let rec_b = resolver.resolve_record(&b).unwrap();
    assert_eq!(rec_b.ipv4s, vec![ips[1], ips[2]]);
    assert!(!rec_b.ipv4s.contains(&ips[0]));

    resolver.undo_merge(&m2.alias_key).unwrap();
    let rec_b = resolver.resolve_record(&b).unwrap();
    assert_eq!(rec_b.ipv4s, vec![ips[1]]);
    assert_eq!(resolver.canonical_records().len(), 3);
}
