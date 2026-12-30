//! Dual-stack device resolver and reversible merge engine.
//!
//! All observations use monotonic `std::time::Instant` timestamps. Device IDs
//! are opaque hashes; merge aliases are reversible links so historical byte
//! keys are never rewritten destructively. Base observations remain immutable
//! across merges, so canonical records are recomputed from active links and
//! undo works in any order while restoring the exact original split.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use crate::error::DeviceError;
use crate::model::{
    DeviceId, DeviceRecord, IdentityMode, MacAddr, SharedMacDetector,
    SHARED_MAC_ACTIVE_TTL_DEFAULT, SHARED_MAC_GRACE_DEFAULT,
};

#[derive(Debug, Clone)]
pub struct ResolverConfig {
    pub shared_mac_grace: Duration,
    pub shared_mac_active_ttl: Duration,
}

impl Default for ResolverConfig {
    fn default() -> Self {
        Self {
            shared_mac_grace: SHARED_MAC_GRACE_DEFAULT,
            shared_mac_active_ttl: SHARED_MAC_ACTIVE_TTL_DEFAULT,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeUndoSnapshot {
    pub src_record: DeviceRecord,
    pub dst_record: DeviceRecord,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeRecord {
    pub alias_key: String,
    pub src_id: DeviceId,
    pub dst_id: DeviceId,
    pub undo_snapshot: MergeUndoSnapshot,
    pub merged_at: Instant,
}

pub struct DeviceResolver {
    config: ResolverConfig,
    /// Immutable pre-merge observations keyed by opaque DeviceId.
    base_records: BTreeMap<DeviceId, DeviceRecord>,
    /// Effective view: raw base records for aliases + recomputed merged roots.
    records: BTreeMap<DeviceId, DeviceRecord>,
    /// Active merge edges: src -> dst (canonical resolution follows to root).
    parents: HashMap<DeviceId, DeviceId>,
    merges: HashMap<String, MergeRecord>,
    detector: SharedMacDetector,
}

impl Default for DeviceResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceResolver {
    pub fn new() -> Self {
        Self::with_config(ResolverConfig::default())
    }

    pub fn with_config(config: ResolverConfig) -> Self {
        let detector =
            SharedMacDetector::new(config.shared_mac_grace, config.shared_mac_active_ttl);
        Self {
            config,
            base_records: BTreeMap::new(),
            records: BTreeMap::new(),
            parents: HashMap::new(),
            merges: HashMap::new(),
            detector,
        }
    }

    pub fn config(&self) -> &ResolverConfig {
        &self.config
    }

    pub fn record(&self, id: &DeviceId) -> Option<&DeviceRecord> {
        self.records.get(id)
    }

    /// Resolve `id` to its canonical merge root, then return that record.
    pub fn resolve_record(&self, id: &DeviceId) -> Option<&DeviceRecord> {
        let root = self.canonical_id(id);
        self.records.get(&root)
    }

    pub fn canonical_records(&self) -> Vec<&DeviceRecord> {
        self.records
            .iter()
            .filter(|(id, _)| self.canonical_id(id) == **id)
            .map(|(_, rec)| rec)
            .collect()
    }

    pub fn all_records(&self) -> impl Iterator<Item = &DeviceRecord> {
        self.records.values()
    }

    pub fn len(&self) -> usize {
        self.canonical_records().len()
    }

    pub fn is_empty(&self) -> bool {
        self.canonical_records().is_empty()
    }

    pub fn records_for_mac(&self, mac: &MacAddr) -> Vec<&DeviceRecord> {
        let mut out: Vec<&DeviceRecord> = self
            .records
            .iter()
            .filter(|(id, _)| self.canonical_id(id) == **id)
            .map(|(_, rec)| rec)
            .filter(|r| r.primary_mac == *mac || r.alias_macs.contains(mac))
            .collect();
        out.sort_by(|a, b| a.device_id.cmp(&b.device_id));
        out
    }

    pub fn record_by_ipv4(&self, ip: Ipv4Addr) -> Option<&DeviceRecord> {
        self.canonical_records()
            .into_iter()
            .find(|r| r.ipv4s.contains(&ip))
    }

    pub fn record_by_ipv6(&self, ip: Ipv6Addr) -> Option<&DeviceRecord> {
        self.canonical_records()
            .into_iter()
            .find(|r| r.ipv6s.contains(&ip))
    }

    /// Follow merge links to the current canonical root (cycle-safe, no rewrite).
    pub fn canonical_id(&self, id: &DeviceId) -> DeviceId {
        let mut cur = id.clone();
        let mut seen = HashSet::new();
        while let Some(parent) = self.parents.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            cur = parent.clone();
        }
        cur
    }

    /// Observe an IPv4 lease/neighbor for a MAC at monotonic time `now`.
    pub fn observe_ipv4(&mut self, mac: MacAddr, ip: Ipv4Addr, now: Instant) -> DeviceId {
        self.detector.observe_ipv4(mac, ip, now);
        let active_ips = self.detector.active_ipv4s(&mac, now);
        let shared = self.detector.is_shared(&mac, now);

        if shared || mac.is_laa() {
            self.apply_ip_split(mac, &active_ips, now);
            if let Some(rec) = self.base_records.values().find(|r| r.ipv4s.contains(&ip)) {
                return rec.device_id.clone();
            }
        }

        // Non-shared, non-LAA MAC: one record per MAC (multiple IPv4s stay
        // together until the shared-MAC grace threshold triggers IP split).
        if let Some(id) = self.find_id_by_mac(mac) {
            if let Some(mut rec) = self.base_records.get(&id).cloned() {
                if !rec.ipv4s.contains(&ip) {
                    rec.ipv4s.push(ip);
                }
                rec.last_seen = rec.last_seen.max(now);
                rec.sort_dedup();
                self.upsert_observed(rec);
                return id;
            }
        }

        let id = DeviceId::for_mac(mac);
        let identity_mode = if mac.is_laa() {
            IdentityMode::Ip
        } else {
            IdentityMode::Mac
        };
        let record = DeviceRecord {
            device_id: id.clone(),
            primary_mac: mac,
            alias_macs: Vec::new(),
            ipv4s: vec![ip],
            ipv6s: Vec::new(),
            identity_mode,
            pinned_mode: None,
            first_seen: now,
            last_seen: now,
        };
        self.upsert_observed(record);
        id
    }

    /// Observe an IPv6 SLAAC/privacy address for a MAC at monotonic time `now`.
    pub fn observe_ipv6(&mut self, mac: MacAddr, ip: Ipv6Addr, now: Instant) -> DeviceId {
        let shared = self.detector.is_shared(&mac, now);
        if shared {
            if let Some(rec) = self
                .base_records
                .values_mut()
                .find(|r| r.ipv6s.contains(&ip))
            {
                rec.last_seen = rec.last_seen.max(now);
                let id = rec.device_id.clone();
                let rec_clone = rec.clone();
                self.upsert_observed(rec_clone);
                return id;
            }
            let id = DeviceId::for_ipv6(ip);
            let record = DeviceRecord {
                device_id: id.clone(),
                primary_mac: mac,
                alias_macs: Vec::new(),
                ipv4s: Vec::new(),
                ipv6s: vec![ip],
                identity_mode: IdentityMode::Ip,
                pinned_mode: None,
                first_seen: now,
                last_seen: now,
            };
            self.upsert_observed(record);
            return id;
        }

        if mac.is_laa() {
            // Docker/LAA: default IP mode; attach IPv6 to an existing same-MAC
            // record if present, otherwise derive an IP-mode record.
            if let Some(id) = self.find_id_by_mac(mac) {
                if let Some(mut rec) = self.base_records.get(&id).cloned() {
                    if !rec.ipv6s.contains(&ip) {
                        rec.ipv6s.push(ip);
                    }
                    rec.last_seen = rec.last_seen.max(now);
                    rec.sort_dedup();
                    self.upsert_observed(rec);
                    return id;
                }
            }
            let id = DeviceId::for_ipv6(ip);
            let record = DeviceRecord {
                device_id: id.clone(),
                primary_mac: mac,
                alias_macs: Vec::new(),
                ipv4s: Vec::new(),
                ipv6s: vec![ip],
                identity_mode: IdentityMode::Ip,
                pinned_mode: None,
                first_seen: now,
                last_seen: now,
            };
            self.upsert_observed(record);
            return id;
        }

        // Non-shared, non-LAA MAC: all rotating RFC 4941 privacy addresses
        // share the same link-layer MAC and collapse into ONE DeviceId.
        if let Some(id) = self.find_id_by_mac(mac) {
            if let Some(mut rec) = self.base_records.get(&id).cloned() {
                if !rec.ipv6s.contains(&ip) {
                    rec.ipv6s.push(ip);
                }
                rec.last_seen = rec.last_seen.max(now);
                rec.sort_dedup();
                self.upsert_observed(rec);
                return id;
            }
        }
        let id = DeviceId::for_mac(mac);
        let record = DeviceRecord {
            device_id: id.clone(),
            primary_mac: mac,
            alias_macs: Vec::new(),
            ipv4s: Vec::new(),
            ipv6s: vec![ip],
            identity_mode: IdentityMode::Mac,
            pinned_mode: None,
            first_seen: now,
            last_seen: now,
        };
        self.upsert_observed(record);
        id
    }

    /// Observe optional IPv4 + IPv6 at once, correlating dual-stack addresses
    /// for a non-shared MAC into one DeviceRecord/DeviceId.
    pub fn observe_dual(
        &mut self,
        mac: MacAddr,
        ipv4: Option<Ipv4Addr>,
        ipv6: Option<Ipv6Addr>,
        now: Instant,
    ) -> Option<DeviceId> {
        let id = match (ipv4, ipv6) {
            (Some(v4), _) => self.observe_ipv4(mac, v4, now),
            (None, Some(v6)) => self.observe_ipv6(mac, v6, now),
            (None, None) => return None,
        };
        if let (Some(_), Some(v6)) = (ipv4, ipv6) {
            if let Some(mut rec) = self.base_records.get(&id).cloned() {
                if !rec.ipv6s.contains(&v6) {
                    rec.ipv6s.push(v6);
                }
                rec.last_seen = rec.last_seen.max(now);
                rec.sort_dedup();
                self.upsert_observed(rec);
            }
        }
        Some(id)
    }

    /// Re-evaluate shared-MAC grace timers at monotonic `now`, splitting any
    /// MAC whose >1 active IPv4 observation has crossed the grace threshold.
    pub fn refresh_modes(&mut self, now: Instant) {
        let macs = self.detector.candidate_shared_macs(now);
        for mac in macs {
            if self.detector.is_shared(&mac, now) {
                let ips = self.detector.active_ipv4s(&mac, now);
                self.apply_ip_split(mac, &ips, now);
            }
        }
    }

    /// Pin or unpin a device's identity mode. Explicit pins override LAA/shared
    /// auto-detection until cleared.
    pub fn set_pinned_mode(
        &mut self,
        id: &DeviceId,
        pinned: Option<IdentityMode>,
        now: Instant,
    ) -> Result<(), DeviceError> {
        let root = self.canonical_id(id);
        let Some(mut rec) = self.base_records.get(&root).cloned() else {
            return Err(DeviceError::DeviceNotFound(id.to_string()));
        };
        let mac = rec.primary_mac;
        let shared = self.detector.is_shared(&mac, now);
        rec.pinned_mode = pinned;
        rec.identity_mode = pinned.unwrap_or_else(|| {
            if shared || mac.is_laa() {
                IdentityMode::Ip
            } else {
                IdentityMode::Mac
            }
        });
        self.base_records.insert(root.clone(), rec.clone());
        self.records.insert(root.clone(), rec);
        self.recompute_root(&root);
        Ok(())
    }

    pub fn pin_mode(
        &mut self,
        id: &DeviceId,
        mode: IdentityMode,
        now: Instant,
    ) -> Result<(), DeviceError> {
        self.set_pinned_mode(id, Some(mode), now)
    }

    pub fn unpin_mode(&mut self, id: &DeviceId, now: Instant) -> Result<(), DeviceError> {
        self.set_pinned_mode(id, None, now)
    }

    /// Reversible merge `src_id -> dst_id`. Base observations are never
    /// rewritten; callers resolve historical keys through [`Self::canonical_id`]
    /// and `undo_merge` restores the exact original split in any order.
    pub fn merge(
        &mut self,
        src_id: &DeviceId,
        dst_id: &DeviceId,
        merged_at: Instant,
    ) -> Result<MergeRecord, DeviceError> {
        if src_id == dst_id {
            return Err(DeviceError::SelfMerge);
        }
        if !self.base_records.contains_key(src_id) {
            return Err(DeviceError::DeviceNotFound(src_id.to_string()));
        }
        if !self.base_records.contains_key(dst_id) {
            return Err(DeviceError::DeviceNotFound(dst_id.to_string()));
        }
        let src_root = self.canonical_id(src_id);
        let dst_root = self.canonical_id(dst_id);
        if src_root == dst_root {
            return Err(DeviceError::MergeCycle);
        }
        self.recompute_root(&src_root);
        self.recompute_root(&dst_root);
        let Some(src_record) = self.records.get(&src_root).cloned() else {
            return Err(DeviceError::DeviceNotFound(src_root.to_string()));
        };
        let Some(dst_record) = self.records.get(&dst_root).cloned() else {
            return Err(DeviceError::DeviceNotFound(dst_root.to_string()));
        };

        let alias_key = format!("merge:{}->{}", src_root.as_str(), dst_root.as_str());
        if self.merges.contains_key(&alias_key) {
            return Err(DeviceError::MergeCycle);
        }

        let snapshot = MergeUndoSnapshot {
            src_record,
            dst_record,
        };
        self.parents.insert(src_root.clone(), dst_root.clone());
        self.recompute_root(&dst_root);
        let record = MergeRecord {
            alias_key: alias_key.clone(),
            src_id: src_root,
            dst_id: dst_root,
            undo_snapshot: snapshot,
            merged_at,
        };
        self.merges.insert(alias_key, record.clone());
        Ok(record)
    }

    /// Undo a merge by alias key. Base records are untouched, so canonical
    /// views are recomputed and the exact original split is restored even when
    /// undoing an older link in a chain or sibling merge.
    pub fn undo_merge(&mut self, alias_key: &str) -> Result<(), DeviceError> {
        let Some(record) = self.merges.get(alias_key).cloned() else {
            return Err(DeviceError::UndoNotFound(alias_key.to_string()));
        };
        self.parents.remove(&record.src_id);
        self.merges.remove(alias_key);
        // src_id becomes the root of its own sub-tree; dst_id's tree may have
        // its own root above it.
        self.recompute_root(&record.src_id);
        let dst_root = self.canonical_id(&record.dst_id);
        self.recompute_root(&dst_root);
        Ok(())
    }

    pub fn merge_record(&self, alias_key: &str) -> Option<&MergeRecord> {
        self.merges.get(alias_key)
    }

    pub fn active_merge_count(&self) -> usize {
        self.merges.len()
    }

    fn find_id_by_mac(&self, mac: MacAddr) -> Option<DeviceId> {
        self.base_records
            .values()
            .find(|r| r.primary_mac == mac || r.alias_macs.contains(&mac))
            .map(|r| r.device_id.clone())
    }

    fn upsert_observed(&mut self, record: DeviceRecord) {
        let id = record.device_id.clone();
        self.base_records.insert(id.clone(), record.clone());
        if self.parents.is_empty() {
            self.records.insert(id, record);
            return;
        }
        let root = self.canonical_id(&id);
        self.recompute_root(&root);
    }

    fn remove_base_record(&mut self, id: &DeviceId) {
        self.base_records.remove(id);
        self.records.remove(id);
        self.parents.retain(|src, dst| src != id && dst != id);
        self.merges
            .retain(|_, m| m.src_id != *id && m.dst_id != *id);
    }

    fn recompute_root(&mut self, root: &DeviceId) {
        let member_ids: Vec<DeviceId> = self
            .base_records
            .keys()
            .filter(|id| self.canonical_id(id) == *root)
            .cloned()
            .collect();
        if member_ids.is_empty() {
            self.records.remove(root);
            return;
        }
        let Some(root_base) = self.base_records.get(root).cloned() else {
            return;
        };
        if member_ids.len() == 1 {
            self.records.insert(root.clone(), root_base);
            return;
        }

        let mut merged = root_base.clone();
        merged.device_id = root.clone();
        let mut alias_set: BTreeSet<MacAddr> = root_base.alias_macs.iter().copied().collect();
        let mut v4: BTreeSet<Ipv4Addr> = root_base.ipv4s.iter().copied().collect();
        let mut v6: BTreeSet<Ipv6Addr> = root_base.ipv6s.iter().copied().collect();
        let mut pinned = root_base.pinned_mode;
        let mut any_ip =
            root_base.identity_mode == IdentityMode::Ip || root_base.primary_mac.is_laa();
        let mut first_seen = root_base.first_seen;
        let mut last_seen = root_base.last_seen;

        for id in &member_ids {
            let Some(rec) = self.base_records.get(id) else {
                continue;
            };
            if id != root {
                alias_set.extend(rec.alias_macs.iter().copied());
                alias_set.insert(rec.primary_mac);
                v4.extend(rec.ipv4s.iter().copied());
                v6.extend(rec.ipv6s.iter().copied());
                any_ip |= rec.identity_mode == IdentityMode::Ip || rec.primary_mac.is_laa();
                if pinned.is_none() {
                    pinned = rec.pinned_mode;
                }
                first_seen = first_seen.min(rec.first_seen);
                last_seen = last_seen.max(rec.last_seen);
            }
            if id != root {
                self.records.insert(id.clone(), rec.clone());
            }
        }
        alias_set.remove(&root_base.primary_mac);
        merged.alias_macs = alias_set.into_iter().collect();
        merged.ipv4s = v4.into_iter().collect();
        merged.ipv6s = v6.into_iter().collect();
        merged.pinned_mode = pinned;
        let auto_mode = if any_ip {
            IdentityMode::Ip
        } else {
            IdentityMode::Mac
        };
        merged.identity_mode = pinned.unwrap_or(auto_mode);
        merged.first_seen = first_seen;
        merged.last_seen = last_seen;
        merged.sort_dedup();
        self.records.insert(root.clone(), merged);
    }

    fn apply_ip_split(&mut self, mac: MacAddr, ips: &[Ipv4Addr], now: Instant) {
        if ips.is_empty() {
            return;
        }
        let existing: Vec<DeviceRecord> = self
            .base_records
            .values()
            .filter(|r| r.primary_mac == mac || r.alias_macs.contains(&mac))
            .cloned()
            .collect();
        let mut existing_by_ip: HashMap<Ipv4Addr, DeviceId> = HashMap::new();
        let mut legacy_mac_id: Option<DeviceId> = None;
        let mut first_seen = now;
        let mut last_seen = now;
        let mut extra_v6: BTreeSet<Ipv6Addr> = BTreeSet::new();
        let mut extra_aliases: BTreeSet<MacAddr> = BTreeSet::new();
        let mut pinned: Option<IdentityMode> = None;
        for rec in &existing {
            first_seen = first_seen.min(rec.first_seen);
            last_seen = last_seen.max(rec.last_seen);
            for a in &rec.alias_macs {
                if *a != mac {
                    extra_aliases.insert(*a);
                }
            }
            if (rec.identity_mode == IdentityMode::Mac || rec.ipv4s.is_empty())
                && legacy_mac_id.is_none()
            {
                legacy_mac_id = Some(rec.device_id.clone());
            }
            if rec.ipv4s.len() == 1 {
                existing_by_ip.insert(rec.ipv4s[0], rec.device_id.clone());
            }
            for v6 in &rec.ipv6s {
                extra_v6.insert(*v6);
            }
            if rec.pinned_mode.is_some() {
                pinned = rec.pinned_mode;
            }
        }
        for rec in &existing {
            self.remove_base_record(&rec.device_id);
        }

        let mut used: HashSet<DeviceId> = HashSet::new();
        for (idx, ip) in ips.iter().enumerate() {
            let mut id = existing_by_ip
                .get(ip)
                .cloned()
                .or_else(|| {
                    if idx == 0 {
                        legacy_mac_id.clone()
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| DeviceId::for_ipv4(*ip));
            if !used.insert(id.clone()) {
                id = DeviceId::for_ipv4(*ip);
                used.insert(id.clone());
            }
            let first = if idx == 0 { first_seen } else { now };
            let record = DeviceRecord {
                device_id: id.clone(),
                primary_mac: mac,
                alias_macs: if idx == 0 {
                    extra_aliases.iter().copied().collect()
                } else {
                    Vec::new()
                },
                ipv4s: vec![*ip],
                ipv6s: if idx == 0 {
                    extra_v6.iter().copied().collect()
                } else {
                    Vec::new()
                },
                identity_mode: pinned.unwrap_or(IdentityMode::Ip),
                pinned_mode: pinned,
                first_seen: first,
                last_seen,
            };
            self.records.insert(id.clone(), record.clone());
            self.base_records.insert(id, record);
        }
    }
}
