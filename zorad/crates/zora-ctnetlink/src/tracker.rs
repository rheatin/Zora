//! Delta and conservation engine for conntrack observations.
//!
//! The tracker keys entries by `(ct_id, tuple_orig)`, keeps reusable buffers,
//! uses `std::time::Instant` for staleness/rates (immune to NTP wall-clock
//! jumps), and handles counter resets/CT ID reuse and full-dump pruning.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::proto::{CtCounters, CtEntry, CtEventKind, CtTuple};

/// Stable identity for a tracked conntrack entry: `(ct_id, orig tuple)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlowKey {
    pub ct_id: u32,
    pub tuple_orig: CtTuple,
}

impl FlowKey {
    pub fn from_entry(entry: &CtEntry) -> Self {
        Self {
            ct_id: entry.id,
            tuple_orig: entry.tuple_orig,
        }
    }
}

#[derive(Debug, Clone)]
struct TrackedEntry {
    counters_orig: CtCounters,
    counters_reply: CtCounters,
    tuple_reply: Option<CtTuple>,
    mark: u32,
    status: u32,
    timeout: u32,
    tcp_state: Option<u8>,
    first_seen: Instant,
    last_seen: Instant,
    last_dump_generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowDelta {
    pub key: FlowKey,
    pub ct_id: u32,
    pub tuple_orig: CtTuple,
    pub tuple_reply: Option<CtTuple>,
    pub mark: u32,
    pub event: CtEventKind,
    pub delta_packets: u64,
    pub delta_bytes: u64,
    /// True when the counter decreased (reset/CT reuse) and delta was taken from zero.
    pub counter_reset: bool,
    pub observed_at: Instant,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackerBufferStats {
    pub active_entries: usize,
    pub entries_capacity: usize,
    pub deltas_capacity: usize,
    pub removed_capacity: usize,
}

/// Batch view backed by the tracker's reusable buffers. Valid until the next
/// mutable tracker call.
#[derive(Debug)]
pub struct TrackerBatch<'a> {
    pub deltas: &'a [FlowDelta],
    pub removed: &'a [FlowKey],
    pub active_entries: usize,
}

impl TrackerBatch<'_> {
    pub fn delta_bytes_sum(&self) -> u64 {
        self.deltas.iter().map(|d| d.delta_bytes).sum()
    }

    pub fn delta_packets_sum(&self) -> u64 {
        self.deltas.iter().map(|d| d.delta_packets).sum()
    }
}

#[derive(Debug, Default)]
pub struct Tracker {
    entries: HashMap<FlowKey, TrackedEntry>,
    deltas: Vec<FlowDelta>,
    removed: Vec<FlowKey>,
    dump_generation: u64,
}

impl Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn buffer_stats(&self) -> TrackerBufferStats {
        TrackerBufferStats {
            active_entries: self.entries.len(),
            entries_capacity: self.entries.capacity(),
            deltas_capacity: self.deltas.capacity(),
            removed_capacity: self.removed.capacity(),
        }
    }

    pub fn active_entries(&self) -> usize {
        self.entries.len()
    }

    pub fn active_keys(&self) -> impl Iterator<Item = FlowKey> + '_ {
        self.entries.keys().copied()
    }

    pub fn last_deltas(&self) -> &[FlowDelta] {
        &self.deltas
    }

    pub fn last_removed(&self) -> &[FlowKey] {
        &self.removed
    }

    pub fn entry_age(&self, key: &FlowKey, now: Instant) -> Option<Duration> {
        self.entries
            .get(key)
            .map(|entry| now.saturating_duration_since(entry.last_seen))
    }

    pub fn entry_first_seen(&self, key: &FlowKey) -> Option<Instant> {
        self.entries.get(key).map(|e| e.first_seen)
    }

    pub fn entry_last_seen(&self, key: &FlowKey) -> Option<Instant> {
        self.entries.get(key).map(|e| e.last_seen)
    }

    pub fn entry_counters(&self, key: &FlowKey) -> Option<CtCounters> {
        self.entries.get(key).map(|e| e.counters_orig)
    }

    pub fn entry_reply_counters(&self, key: &FlowKey) -> Option<CtCounters> {
        self.entries.get(key).map(|e| e.counters_reply)
    }

    /// Clear active entries and retained buffers (capacities remain allocated).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.deltas.clear();
        self.removed.clear();
        self.dump_generation = 0;
    }

    /// Reconcile against a full conntrack dump: apply new/updated counters and
    /// prune entries absent from the dump. No extra delta is emitted for pruned
    /// entries (their last observed bytes were already accounted for).
    pub fn apply_dump(&mut self, entries: &[CtEntry], now: Instant) -> TrackerBatch<'_> {
        self.apply_dump_with_filter(entries, now, |_| true)
    }

    pub fn apply_dump_with_filter<F: Fn(&CtEntry) -> bool>(
        &mut self,
        entries: &[CtEntry],
        now: Instant,
        filter: F,
    ) -> TrackerBatch<'_> {
        self.deltas.clear();
        self.removed.clear();
        self.dump_generation = self.dump_generation.wrapping_add(1);
        let generation = self.dump_generation;
        for entry in entries {
            if !filter(entry) {
                continue;
            }
            let key = FlowKey::from_entry(entry);
            self.apply_upsert(entry, key, now, Some(generation));
        }
        // Any previously tracked key absent from this filtered full dump is pruned.
        let removed = &mut self.removed;
        self.entries.retain(|key, entry| {
            if entry.last_dump_generation == generation {
                true
            } else {
                removed.push(*key);
                false
            }
        });
        TrackerBatch {
            deltas: &self.deltas,
            removed: &self.removed,
            active_entries: self.entries.len(),
        }
    }

    /// Apply one NFCT new/update/destroy event. New/Update events infer actual
    /// event kind from whether the key already exists; Destroy removes the entry
    /// after accounting any final counter delta (zero when already up to date).
    pub fn apply_event(
        &mut self,
        event: CtEventKind,
        entry: Option<&CtEntry>,
        now: Instant,
    ) -> crate::Result<TrackerBatch<'_>> {
        self.apply_event_with_filter(event, entry, now, |_| true)
    }

    pub fn apply_event_with_filter<F: Fn(&CtEntry) -> bool>(
        &mut self,
        event: CtEventKind,
        entry: Option<&CtEntry>,
        now: Instant,
        filter: F,
    ) -> crate::Result<TrackerBatch<'_>> {
        self.deltas.clear();
        self.removed.clear();
        let Some(entry) = entry else {
            return Err(crate::Error::InvalidMessage(
                "conntrack event missing entry payload",
            ));
        };
        let key = FlowKey::from_entry(entry);
        match event {
            CtEventKind::New | CtEventKind::Update => {
                if filter(entry) {
                    self.apply_upsert(entry, key, now, None);
                }
            }
            CtEventKind::Destroy => {
                if let Some(prev) = self.entries.remove(&key) {
                    let (op, ob, o_reset) =
                        counter_diff(prev.counters_orig, entry.counters_orig);
                    let (rp, rb, r_reset) =
                        counter_diff(prev.counters_reply, entry.counters_reply);
                    let delta_packets = op.saturating_add(rp);
                    let delta_bytes = ob.saturating_add(rb);
                    let reset = o_reset || r_reset;
                    self.deltas.push(FlowDelta {
                        key,
                        ct_id: key.ct_id,
                        tuple_orig: entry.tuple_orig,
                        tuple_reply: entry.tuple_reply,
                        mark: entry.mark,
                        event: CtEventKind::Destroy,
                        delta_packets,
                        delta_bytes,
                        counter_reset: reset,
                        observed_at: now,
                    });
                    self.removed.push(key);
                }
            }
        }
        Ok(TrackerBatch {
            deltas: &self.deltas,
            removed: &self.removed,
            active_entries: self.entries.len(),
        })
    }

    fn apply_upsert(
        &mut self,
        entry: &CtEntry,
        key: FlowKey,
        now: Instant,
        dump_generation: Option<u64>,
    ) {
        if let Some(prev) = self.entries.get_mut(&key) {
            let (op, ob, o_reset) = counter_diff(prev.counters_orig, entry.counters_orig);
            let (rp, rb, r_reset) = counter_diff(prev.counters_reply, entry.counters_reply);
            let delta_packets = op.saturating_add(rp);
            let delta_bytes = ob.saturating_add(rb);
            let reset = o_reset || r_reset;
            prev.counters_orig = entry.counters_orig;
            prev.counters_reply = entry.counters_reply;
            prev.tuple_reply = entry.tuple_reply;
            prev.mark = entry.mark;
            prev.status = entry.status;
            prev.timeout = entry.timeout;
            prev.tcp_state = entry.tcp_state;
            prev.last_seen = now;
            if let Some(generation) = dump_generation {
                prev.last_dump_generation = generation;
            }
            if delta_packets > 0 || delta_bytes > 0 || reset {
                self.deltas.push(FlowDelta {
                    key,
                    ct_id: key.ct_id,
                    tuple_orig: entry.tuple_orig,
                    tuple_reply: entry.tuple_reply,
                    mark: entry.mark,
                    event: CtEventKind::Update,
                    delta_packets,
                    delta_bytes,
                    counter_reset: reset,
                    observed_at: now,
                });
            }
        } else {
            let orig = entry.counters_orig;
            let reply = entry.counters_reply;
            self.entries.insert(
                key,
                TrackedEntry {
                    counters_orig: orig,
                    counters_reply: reply,
                    tuple_reply: entry.tuple_reply,
                    mark: entry.mark,
                    status: entry.status,
                    timeout: entry.timeout,
                    tcp_state: entry.tcp_state,
                    first_seen: now,
                    last_seen: now,
                    last_dump_generation: dump_generation.unwrap_or(0),
                },
            );
            self.deltas.push(FlowDelta {
                key,
                ct_id: key.ct_id,
                tuple_orig: entry.tuple_orig,
                tuple_reply: entry.tuple_reply,
                mark: entry.mark,
                event: CtEventKind::New,
                delta_packets: orig.packets.saturating_add(reply.packets),
                delta_bytes: orig.bytes.saturating_add(reply.bytes),
                counter_reset: false,
                observed_at: now,
            });
        }
    }

    /// Remove entries idle longer than `max_age` without adding byte deltas.
    pub fn prune_stale(&mut self, now: Instant, max_age: Duration) -> TrackerBatch<'_> {
        self.deltas.clear();
        self.removed.clear();
        for (key, entry) in &self.entries {
            if now.saturating_duration_since(entry.last_seen) > max_age {
                self.removed.push(*key);
            }
        }
        for key in &self.removed {
            self.entries.remove(key);
        }
        TrackerBatch {
            deltas: &self.deltas,
            removed: &self.removed,
            active_entries: self.entries.len(),
        }
    }
}

fn counter_diff(prev: CtCounters, cur: CtCounters) -> (u64, u64, bool) {
    let reset_packets = cur.packets < prev.packets;
    let reset_bytes = cur.bytes < prev.bytes;
    let delta_packets = if reset_packets {
        cur.packets
    } else {
        cur.packets - prev.packets
    };
    let delta_bytes = if reset_bytes {
        cur.bytes
    } else {
        cur.bytes - prev.bytes
    };
    (delta_packets, delta_bytes, reset_packets || reset_bytes)
}

/// Flow-offload detection from a flag string or an nftables ruleset fragment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FlowOffloadInfo {
    pub software_offload: bool,
    pub hardware_offload: bool,
    pub offload_active: bool,
}

/// Detect software/hardware flow offload from an nftables ruleset fragment or
/// an explicit flag (`"1"`, `"true"`, `"flow_offload"`, `"hw_offload"`, ...).
pub fn detect_flow_offload(nft_ruleset_or_flag: &str) -> FlowOffloadInfo {
    let lower = nft_ruleset_or_flag.to_ascii_lowercase();
    let trimmed = lower.trim();
    let flag_true = matches!(trimmed, "1" | "true" | "on" | "yes" | "enabled");
    let software_offload = flag_true
        || lower.contains("flow add")
        || lower.contains("flow_offload")
        || lower.contains("flow offload")
        || lower.contains("flowtable");
    let hardware_offload = lower.contains("hw offload")
        || lower.contains("hardware offload")
        || lower.contains("hw_offload")
        || lower.contains("flags offload");
    FlowOffloadInfo {
        software_offload,
        hardware_offload,
        offload_active: software_offload || hardware_offload,
    }
}

/// Accounting guidance for callers when flow offload or honk TPROXY is active:
/// offloaded flows may bypass conntrack counter updates/destroy events, and honk
/// intercepted flows also bypass conntrack. Reconcile the remainder against WAN
/// interface statistics instead of adding conntrack bytes on top of honk bytes.
pub const FLOW_OFFLOAD_ACCOUNTING_NOTE: &str = "Flow-offloaded or honk TPROXY flows bypass normal conntrack counter updates: use this collector for conntrack-visible flows, exclude honk-proxied tuples from direct accounting, and reconcile the residual against WAN interface statistics to avoid 2x double-counting.";
