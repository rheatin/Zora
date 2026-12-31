//! Parental-control daily application duration quotas (`/etc/zora/app_quotas.json`).
//!
//! Supports flexible app grouping per device or device group:
//! 1. Individual / hand-picked apps (`apps: ["王者荣耀", "和平精英"]`)
//! 2. Whole app categories from `apps.json` (`categories: ["game"]`, `["social"]`, etc.)
//! 3. Custom mixed groups combining categories and specific apps (`categories: ["game"], apps: ["小红书"]`)
//!
//! Enforcement integrates declaratively with existing standalone reconcilers
//! (`zora_tag` app_block, `zora_limit` rate limit, `zora_block` device block) and
//! notification channels without ever running `fw4 reload` or `dnsmasq restart`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::params::{param_bool, param_str};
use crate::rpc::ZoraDispatcher;
use crate::state::{format_local_day, local_tm, normalize_mac, now_unix_secs, read_dhcp_leases};
use crate::write_util::{
    append_evlog, is_trusted_proxy_target, load_trusted_proxy_cidrs, read_json_object_fresh,
    write_json_atomic,
};

pub(crate) const APP_QUOTAS_FILE: &str = "app_quotas.json";
const MAX_QUOTA_RULES: usize = 128;
const MAX_RULE_APPS: usize = 64;
const MAX_RULE_CATS: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct AppQuotaRule {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// `"device"` (single MAC) or `"group"` (group id from `groups.json`).
    pub target_type: String,
    /// Canonical lowercase MAC (`aa:bb:cc:dd:ee:ff`) or group ID.
    pub target: String,
    /// App categories from `apps.json` (e.g. `["game"]`, `["social"]`).
    #[serde(default)]
    pub categories: Vec<String>,
    /// Explicit app names (e.g. `["王者荣耀", "小红书"]`).
    #[serde(default)]
    pub apps: Vec<String>,
    /// Daily active-minute budget (`5..=1440`).
    pub daily_limit_min: u32,
    /// Warning notification threshold in percent (`0` = off, or `50..=99`).
    #[serde(default = "default_warn_pct")]
    pub warn_pct: u8,
    /// Exceeded action: `"app_block"` | `"limit"` | `"block"` | `"notify"`.
    #[serde(default = "default_action")]
    pub action: String,
    /// Rate limit in kbps when `action == "limit"` (`16..=100000`).
    #[serde(default = "default_limit_kbps")]
    pub limit_kbps: u32,
    /// Active ISO weekdays (`1=Mon..=7=Sun`). Empty means every day.
    #[serde(default)]
    pub days: Vec<u8>,
    /// Local calendar day (`YYYY-MM-DD`) to which `bonus_min` applies.
    #[serde(default)]
    pub bonus_day: String,
    /// Temporary extra minutes granted for `bonus_day` (`0..=720`).
    #[serde(default)]
    pub bonus_min: u32,
}

fn default_true() -> bool {
    true
}

fn default_warn_pct() -> u8 {
    80
}

fn default_action() -> String {
    "app_block".to_string()
}

fn default_limit_kbps() -> u32 {
    128
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct AppQuotaDoc {
    #[serde(default = "default_ver")]
    pub v: u32,
    #[serde(default)]
    pub rules: Vec<AppQuotaRule>,
}

fn default_ver() -> u32 {
    1
}

/// Active kernel enforcement derived from exceeded app-duration quota rules.
/// Recomputed from scratch on every reconcile (never appended).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ActiveQuotaEnforcement {
    /// `(device_ipv4, app_name)` pairs injected into `zora_tag` app-block chains.
    pub app_blocks: BTreeSet<(String, String)>,
    /// `device_ipv4 -> rate_mbps` soft rate limits injected into `zora_limit`.
    pub limits: BTreeMap<String, f64>,
    /// `mac -> optional resolved_ip` temporary wan-only blocks injected into `zora_block`.
    pub block_macs: BTreeMap<String, Option<String>>,
}

impl ActiveQuotaEnforcement {
    fn fp_tag(&self) -> String {
        self.app_blocks
            .iter()
            .map(|(ip, app)| format!("{ip}={app}"))
            .collect::<Vec<_>>()
            .join("|")
    }

    fn fp_limit(&self) -> String {
        self.limits
            .iter()
            .map(|(ip, mbps)| format!("{ip}={:.3}", mbps))
            .collect::<Vec<_>>()
            .join("|")
    }

    fn fp_block(&self) -> String {
        self.block_macs
            .iter()
            .map(|(m, ip)| format!("{m}={}", ip.as_deref().unwrap_or("")))
            .collect::<Vec<_>>()
            .join("|")
    }
}

#[derive(Debug, Clone, Default)]
struct QuotaRuntimeState {
    day: String,
    notified: HashSet<String>,
    fp_tag: String,
    fp_limit: String,
    fp_block: String,
}

fn quota_runtime_map() -> &'static Mutex<HashMap<PathBuf, QuotaRuntimeState>> {
    static MAP: OnceLock<Mutex<HashMap<PathBuf, QuotaRuntimeState>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn iso_wday_from_ts(ts: i64) -> u8 {
    let (_, _, _, _, wday) = local_tm(ts);
    // local_tm wday: 0=Sun, 1=Mon..6=Sat -> ISO 1=Mon..7=Sun
    if wday == 0 {
        7
    } else {
        wday as u8
    }
}

fn is_safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_safe_category(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn is_safe_app_label(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | '"' | ';' | '{' | '}' | '$' | '`' | '#'))
}

fn parse_str_list(raw: Option<&Value>, max_items: usize) -> Vec<String> {
    let Some(val) = raw else {
        return Vec::new();
    };
    let mut out = Vec::new();
    match val {
        Value::Array(arr) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    let t = s.trim();
                    if !t.is_empty() {
                        out.push(t.to_string());
                    }
                }
                if out.len() >= max_items {
                    break;
                }
            }
        }
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with('[') {
                if let Ok(arr) = serde_json::from_str::<Vec<String>>(trimmed) {
                    for item in arr {
                        let t = item.trim();
                        if !t.is_empty() {
                            out.push(t.to_string());
                        }
                        if out.len() >= max_items {
                            break;
                        }
                    }
                    return out;
                }
            }
            for part in s.split([',', '\n']) {
                let t = part.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
                if out.len() >= max_items {
                    break;
                }
            }
        }
        _ => {}
    }
    out
}

fn parse_days_list(raw: Option<&Value>) -> Result<Vec<u8>, String> {
    let Some(val) = raw else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let mut set = BTreeSet::new();
    match val {
        Value::Array(arr) => {
            for item in arr {
                let n = item
                    .as_u64()
                    .or_else(|| item.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                    .ok_or_else(|| "days must contain integers 1..7".to_string())?;
                if !(1..=7).contains(&n) {
                    return Err(format!("invalid weekday {n} (expected 1..7)"));
                }
                set.insert(n as u8);
            }
        }
        Value::String(s) => {
            for part in s.split([',', ' ']) {
                let t = part.trim();
                if t.is_empty() {
                    continue;
                }
                let n: u64 = t
                    .parse()
                    .map_err(|_| format!("invalid weekday '{t}' (expected 1..7)"))?;
                if !(1..=7).contains(&n) {
                    return Err(format!("invalid weekday {n} (expected 1..7)"));
                }
                set.insert(n as u8);
            }
        }
        _ => return Err("days must be an array or comma-separated string".to_string()),
    }
    Ok(set.into_iter().collect())
}

fn parse_u32_param(params: &Value, key: &str, default: u32) -> u32 {
    let Some(v) = params.get(key) else {
        return default;
    };
    if let Some(n) = v.as_u64() {
        return n.min(u32::MAX as u64) as u32;
    }
    if let Some(s) = v.as_str() {
        if let Ok(n) = s.trim().parse::<u32>() {
            return n;
        }
    }
    default
}

/// Resolve the deduplicated list of matched app names for a rule from both
/// `categories` (expanded via `apps.json` classes) and explicit `apps`.
pub(crate) fn resolve_rule_apps(
    rule: &AppQuotaRule,
    cats_map: &BTreeMap<String, Vec<String>>,
) -> BTreeSet<String> {
    let mut matched = BTreeSet::new();
    for cat in &rule.categories {
        let key = cat.trim().to_ascii_lowercase();
        if let Some(list) = cats_map.get(&key) {
            for app in list {
                matched.insert(app.clone());
            }
        }
    }
    for app in &rule.apps {
        let t = app.trim();
        if !t.is_empty() {
            matched.insert(t.to_string());
        }
    }
    matched
}

struct EvaluatedRule {
    rule: AppQuotaRule,
    target_name: String,
    member_macs: Vec<String>,
    resolved_apps: BTreeSet<String>,
    used_min: u32,
    effective_limit_min: u32,
    pct: u32,
    active_today: bool,
    status: &'static str,
}

impl ZoraDispatcher {
    pub(crate) fn load_app_quotas_doc(&self) -> AppQuotaDoc {
        let raw = read_json_object_fresh(&self.state_path(APP_QUOTAS_FILE));
        if raw.is_empty() {
            return AppQuotaDoc::default();
        }
        serde_json::from_value::<AppQuotaDoc>(Value::Object(raw)).unwrap_or_default()
    }

    fn save_app_quotas_doc(&self, doc: &AppQuotaDoc) -> Result<(), String> {
        let path = self.state_path(APP_QUOTAS_FILE);
        let val = serde_json::to_value(doc).map_err(|e| format!("serialize app_quotas: {e}"))?;
        write_json_atomic(&path, &val, 0o600)?;
        self.invalidate_path(&path);
        Ok(())
    }

    /// Build a canonical lowercase `mac -> ipv4` map from live devices and DHCP leases.
    fn build_mac_to_ipv4_map(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        for l in read_dhcp_leases(&self.cfg.leases_path) {
            if let Some(m) = normalize_mac(&l.mac) {
                if !l.ip.is_empty() && l.ip.contains('.') && !l.ip.contains(':') {
                    map.insert(m, l.ip);
                }
            }
        }
        for dev in self.collect_devices_readonly() {
            if let Some(m) = normalize_mac(&dev.mac) {
                if !dev.ip.is_empty() && dev.ip.contains('.') && !dev.ip.contains(':') {
                    map.insert(m, dev.ip);
                }
            }
        }
        map
    }

    fn evaluate_quota_rules(
        &self,
        doc: &AppQuotaDoc,
        now_ts: i64,
    ) -> (String, BTreeMap<String, Vec<String>>, Vec<String>, Vec<EvaluatedRule>) {
        let today = format_local_day(now_ts);
        let wday = iso_wday_from_ts(now_ts);
        let matcher = self.summaries.apps_matcher(&self.state_path("apps.json"));
        let cats_map = matcher.categories_with_apps();
        let all_apps = matcher.all_app_names();

        if doc.rules.is_empty() {
            return (today, cats_map, all_apps, Vec::new());
        }

        let ledger = self.load_ledger_merged_range(&today, Some(&today), Some(&today));
        let dev_rows = ledger
            .days
            .get(&today)
            .map(|d| d.device_rows())
            .unwrap_or_default();

        // Build lookup maps: MAC -> { app -> mins } (plus IP fallback for ledger keys stored by IP).
        let mut mins_by_key: HashMap<String, HashMap<String, u64>> = HashMap::new();
        for (dev_key, apps) in dev_rows {
            let norm_key = normalize_mac(&dev_key).unwrap_or(dev_key);
            let slot = mins_by_key.entry(norm_key).or_default();
            for (app, row) in apps {
                if row.m > 0 {
                    *slot.entry(app).or_insert(0) += row.m;
                }
            }
        }

        let groups_doc = read_json_object_fresh(&self.state_path("groups.json"));
        let names_doc = read_json_object_fresh(&self.state_path("names.json"));
        let mac_to_ip = self.build_mac_to_ipv4_map();

        let mut group_map: HashMap<String, (String, Vec<String>)> = HashMap::new();
        if let Some(arr) = groups_doc.get("groups").and_then(Value::as_array) {
            for g in arr {
                let Some(gid) = g.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let gname = g
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(gid)
                    .to_string();
                let mut macs = Vec::new();
                if let Some(marr) = g.get("macs").and_then(Value::as_array) {
                    for mv in marr {
                        if let Some(m) = mv.as_str().and_then(normalize_mac) {
                            macs.push(m);
                        }
                    }
                }
                group_map.insert(gid.to_string(), (gname, macs));
            }
        }

        let mut out = Vec::with_capacity(doc.rules.len());
        for rule in &doc.rules {
            let (target_name, member_macs) = if rule.target_type == "group" {
                match group_map.get(&rule.target) {
                    Some((gn, ms)) => (gn.clone(), ms.clone()),
                    None => (rule.target.clone(), Vec::new()),
                }
            } else {
                let mac = normalize_mac(&rule.target).unwrap_or_else(|| rule.target.clone());
                let name = names_doc
                    .get(&mac)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| mac.clone());
                (name, vec![mac])
            };

            let resolved_apps = resolve_rule_apps(rule, &cats_map);
            let mut used_u64 = 0u64;
            let mut seen_keys: HashSet<String> = HashSet::new();
            for mac in &member_macs {
                if seen_keys.insert(mac.clone()) {
                    if let Some(amap) = mins_by_key.get(mac) {
                        for app in &resolved_apps {
                            if let Some(&m) = amap.get(app) {
                                used_u64 = used_u64.saturating_add(m);
                            }
                        }
                    }
                }
                if let Some(ip) = mac_to_ip.get(mac) {
                    if seen_keys.insert(ip.clone()) {
                        if let Some(amap) = mins_by_key.get(ip) {
                            for app in &resolved_apps {
                                if let Some(&m) = amap.get(app) {
                                    used_u64 = used_u64.saturating_add(m);
                                }
                            }
                        }
                    }
                }
            }

            let bonus_active = if rule.bonus_day == today {
                rule.bonus_min
            } else {
                0
            };
            let eff_limit = rule.daily_limit_min.saturating_add(bonus_active).max(1);
            let used_min = used_u64.min(u32::MAX as u64) as u32;
            let pct = ((used_min as u64).saturating_mul(100) / (eff_limit as u64)).min(999) as u32;
            let active_today =
                rule.enabled && (rule.days.is_empty() || rule.days.contains(&wday));
            let status = if !active_today {
                "inactive"
            } else if used_min >= eff_limit {
                "exceeded"
            } else if rule.warn_pct > 0 && pct >= rule.warn_pct as u32 {
                "warn"
            } else {
                "ok"
            };

            out.push(EvaluatedRule {
                rule: rule.clone(),
                target_name,
                member_macs,
                resolved_apps,
                used_min,
                effective_limit_min: eff_limit,
                pct,
                active_today,
                status,
            });
        }

        (today, cats_map, all_apps, out)
    }

    /// Compute active kernel enforcement across all exceeded app-duration quotas.
    /// Never blocks whitelisted devices or trusted reverse proxies.
    pub(crate) fn active_quota_enforcement(&self, now_ts: i64) -> ActiveQuotaEnforcement {
        let doc = self.load_app_quotas_doc();
        if doc.rules.is_empty() {
            return ActiveQuotaEnforcement::default();
        }
        let (_, _, _, evals) = self.evaluate_quota_rules(&doc, now_ts);
        let mac_to_ip = self.build_mac_to_ipv4_map();
        let trusted_proxies = load_trusted_proxy_cidrs(&self.state_path("trusted_proxies.json"));

        let mut enf = ActiveQuotaEnforcement::default();
        for ev in evals {
            if ev.status != "exceeded" {
                continue;
            }
            match ev.rule.action.as_str() {
                "app_block" => {
                    for mac in &ev.member_macs {
                        if self.whitelist_has_fresh(mac) {
                            continue;
                        }
                        let Some(ip) = mac_to_ip.get(mac) else {
                            continue;
                        };
                        if is_trusted_proxy_target(ip, &trusted_proxies) {
                            continue;
                        }
                        for app in &ev.resolved_apps {
                            enf.app_blocks.insert((ip.clone(), app.clone()));
                        }
                    }
                }
                "limit" => {
                    let mbps = ((ev.rule.limit_kbps.max(16) as f64) / 1000.0).max(0.016);
                    for mac in &ev.member_macs {
                        if self.whitelist_has_fresh(mac) {
                            continue;
                        }
                        let Some(ip) = mac_to_ip.get(mac) else {
                            continue;
                        };
                        if is_trusted_proxy_target(ip, &trusted_proxies) {
                            continue;
                        }
                        enf.limits
                            .entry(ip.clone())
                            .and_modify(|cur| {
                                if mbps < *cur {
                                    *cur = mbps;
                                }
                            })
                            .or_insert(mbps);
                    }
                }
                "block" => {
                    for mac in &ev.member_macs {
                        if self.whitelist_has_fresh(mac) {
                            continue;
                        }
                        let ip = mac_to_ip.get(mac).cloned();
                        if let Some(ref ip_s) = ip {
                            if is_trusted_proxy_target(ip_s, &trusted_proxies) {
                                continue;
                            }
                        }
                        enf.block_macs.insert(mac.clone(), ip);
                    }
                }
                _ => {} // "notify" -> alert only
            }
        }
        enf
    }

    /// Periodic 55s `tick` evaluator: sends deduplicated warn/exceeded notifications and
    /// reconciles only the standalone nftables tables whose quota enforcement changed.
    pub(crate) async fn evaluate_app_quotas_on_tick(&self, now_ts: i64) -> Value {
        if self.cfg.read_only {
            return json!({ "skipped": true });
        }
        let doc = self.load_app_quotas_doc();
        let (today, _, _, evals) = self.evaluate_quota_rules(&doc, now_ts);
        let enf = self.active_quota_enforcement(now_ts);

        let new_tag_fp = enf.fp_tag();
        let new_lim_fp = enf.fp_limit();
        let new_blk_fp = enf.fp_block();

        let (tag_changed, lim_changed, blk_changed, pending_alerts) = {
            let mut map = quota_runtime_map()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let st = map.entry(self.cfg.state_dir.clone()).or_default();
            if st.day != today {
                st.day = today.clone();
                st.notified.clear();
            }
            let mut alerts: Vec<(String, String)> = Vec::new();
            for ev in &evals {
                if !ev.active_today {
                    continue;
                }
                let label = if !ev.rule.name.is_empty() {
                    ev.rule.name.clone()
                } else {
                    ev.target_name.clone()
                };
                if ev.status == "warn" {
                    let k = format!("{}|{}|warn", today, ev.rule.id);
                    if st.notified.insert(k) {
                        alerts.push((
                            format!("Zora 应用时长预警: {label}"),
                            format!(
                                "对象: {} · 今日已用 {}m / {}m ({}%)",
                                ev.target_name, ev.used_min, ev.effective_limit_min, ev.pct
                            ),
                        ));
                    }
                } else if ev.status == "exceeded" {
                    let k = format!("{}|{}|exceeded", today, ev.rule.id);
                    if st.notified.insert(k) {
                        let act_txt = match ev.rule.action.as_str() {
                            "app_block" => "已触发应用阻断",
                            "limit" => "已触发设备限速",
                            "block" => "已触发设备断网(至次日00:00)",
                            _ => "仅提醒",
                        };
                        alerts.push((
                            format!("Zora 应用时长超额: {label}"),
                            format!(
                                "对象: {} · 今日已用 {}m / {}m · 动作: {act_txt}",
                                ev.target_name, ev.used_min, ev.effective_limit_min
                            ),
                        ));
                    }
                }
            }
            let tc = st.fp_tag != new_tag_fp;
            let lc = st.fp_limit != new_lim_fp;
            let bc = st.fp_block != new_blk_fp;
            st.fp_tag = new_tag_fp;
            st.fp_limit = new_lim_fp;
            st.fp_block = new_blk_fp;
            (tc, lc, bc, alerts)
        };

        for (title, body) in &pending_alerts {
            append_evlog(&self.cfg.tmp_dir, "info", "app_quota", &format!("{title} | {body}"));
            let _ = self.dispatch_notify_event("app_quota", title, body).await;
        }

        if tag_changed {
            let _ = self.reconcile_zora_tag().await;
        }
        if lim_changed {
            let _ = self.reconcile_zora_limit().await;
        }
        if blk_changed {
            let _ = self.reconcile_zora_block().await;
        }

        json!({
            "evaluated": evals.len(),
            "exceeded": evals.iter().filter(|e| e.status == "exceeded").count(),
            "alerts": pending_alerts.len(),
            "reconciled": tag_changed || lim_changed || blk_changed,
        })
    }

    async fn reconcile_all_quota_tables(&self) {
        let now_ts = now_unix_secs() as i64;
        let enf = self.active_quota_enforcement(now_ts);
        {
            let mut map = quota_runtime_map()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let st = map.entry(self.cfg.state_dir.clone()).or_default();
            st.fp_tag = enf.fp_tag();
            st.fp_limit = enf.fp_limit();
            st.fp_block = enf.fp_block();
        }
        let _ = self.reconcile_zora_tag().await;
        let _ = self.reconcile_zora_limit().await;
        let _ = self.reconcile_zora_block().await;
        self.snapshots.clear();
    }

    // =========================================================================
    // RPC 1 (Read): appquotalist
    // =========================================================================
    pub(crate) fn rpc_appquotalist(&self) -> Value {
        let now_ts = now_unix_secs() as i64;
        let doc = self.load_app_quotas_doc();
        let (today, cats_map, all_apps, evals) = self.evaluate_quota_rules(&doc, now_ts);

        let categories_out: Vec<Value> = cats_map
            .iter()
            .map(|(cat, list)| {
                json!({
                    "id": cat,
                    "count": list.len(),
                    "apps": list,
                })
            })
            .collect();

        let rules_out: Vec<Value> = evals
            .into_iter()
            .map(|ev| {
                let bonus_today = if ev.rule.bonus_day == today {
                    ev.rule.bonus_min
                } else {
                    0
                };
                json!({
                    "id": ev.rule.id,
                    "name": ev.rule.name,
                    "enabled": ev.rule.enabled,
                    "target_type": ev.rule.target_type,
                    "target": ev.rule.target,
                    "target_name": ev.target_name,
                    "categories": ev.rule.categories,
                    "apps": ev.rule.apps,
                    "resolved_apps_count": ev.resolved_apps.len(),
                    "daily_limit_min": ev.rule.daily_limit_min,
                    "bonus_min": bonus_today,
                    "effective_limit_min": ev.effective_limit_min,
                    "used_min": ev.used_min,
                    "pct": ev.pct,
                    "warn_pct": ev.rule.warn_pct,
                    "action": ev.rule.action,
                    "limit_kbps": ev.rule.limit_kbps,
                    "days": ev.rule.days,
                    "active_today": ev.active_today,
                    "status": ev.status,
                })
            })
            .collect();

        json!({
            "success": true,
            "running": true,
            "day": today,
            "categories": categories_out,
            "apps": all_apps,
            "rules": rules_out,
        })
    }

    // =========================================================================
    // RPC 2 (Write): appquotaset
    // =========================================================================
    pub(crate) async fn rpc_appquotaset(&self, params: &Value) -> Value {
        if let Err(e) = self.ensure_writable("appquotaset") {
            return json!({ "success": false, "error": e });
        }

        let mut doc = self.load_app_quotas_doc();
        let raw_id = param_str(params, "id", "").trim().to_string();
        let id = if raw_id.is_empty() {
            let mut next = doc.rules.len() + 1;
            loop {
                let cand = format!("q_{next}");
                if !doc.rules.iter().any(|r| r.id == cand) {
                    break cand;
                }
                next += 1;
            }
        } else if is_safe_id(&raw_id) {
            raw_id
        } else {
            return json!({ "success": false, "error": "invalid quota id" });
        };

        let target_type = param_str(params, "target_type", "device")
            .trim()
            .to_ascii_lowercase();
        if target_type != "device" && target_type != "group" {
            return json!({ "success": false, "error": "target_type must be 'device' or 'group'" });
        }

        let raw_target = param_str(params, "target", "").trim().to_string();
        let target = if target_type == "device" {
            match normalize_mac(&raw_target) {
                Some(m) => m,
                None => return json!({ "success": false, "error": "invalid device MAC" }),
            }
        } else if is_safe_id(&raw_target) {
            raw_target
        } else {
            return json!({ "success": false, "error": "invalid group id" });
        };

        let mut categories: Vec<String> = Vec::new();
        for c in parse_str_list(params.get("categories"), MAX_RULE_CATS) {
            let lc = c.to_ascii_lowercase();
            if !is_safe_category(&lc) {
                return json!({ "success": false, "error": format!("invalid app category '{c}'") });
            }
            if !categories.contains(&lc) {
                categories.push(lc);
            }
        }

        let mut apps: Vec<String> = Vec::new();
        for a in parse_str_list(params.get("apps"), MAX_RULE_APPS) {
            if !is_safe_app_label(&a) {
                return json!({ "success": false, "error": format!("invalid app name '{a}'") });
            }
            if !apps.contains(&a) {
                apps.push(a);
            }
        }

        if categories.is_empty() && apps.is_empty() {
            return json!({
                "success": false,
                "error": "select at least one app category or specific app"
            });
        }

        let daily_limit_min = parse_u32_param(params, "daily_limit_min", 60);
        if !(5..=1440).contains(&daily_limit_min) {
            return json!({
                "success": false,
                "error": "daily_limit_min must be between 5 and 1440"
            });
        }

        let warn_pct = parse_u32_param(params, "warn_pct", 80).min(100) as u8;
        if warn_pct != 0 && !(50..=99).contains(&warn_pct) {
            return json!({
                "success": false,
                "error": "warn_pct must be 0 (off) or 50..99"
            });
        }

        let action = param_str(params, "action", "app_block")
            .trim()
            .to_ascii_lowercase();
        if !matches!(action.as_str(), "app_block" | "limit" | "block" | "notify") {
            return json!({
                "success": false,
                "error": "action must be app_block, limit, block, or notify"
            });
        }

        let limit_kbps = parse_u32_param(params, "limit_kbps", 128).clamp(16, 100_000);
        let days = match parse_days_list(params.get("days")) {
            Ok(d) => d,
            Err(e) => return json!({ "success": false, "error": e }),
        };
        let enabled = param_bool(params, "enabled", true);
        let name = param_str(params, "name", "")
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect::<String>();

        let existing_pos = doc.rules.iter().position(|r| r.id == id);
        if existing_pos.is_none() && doc.rules.len() >= MAX_QUOTA_RULES {
            return json!({ "success": false, "error": "quota rule limit reached (max 128)" });
        }

        let (prev_bonus_day, prev_bonus_min) = existing_pos
            .map(|idx| (doc.rules[idx].bonus_day.clone(), doc.rules[idx].bonus_min))
            .unwrap_or_default();

        let rule = AppQuotaRule {
            id: id.clone(),
            name,
            enabled,
            target_type,
            target,
            categories,
            apps,
            daily_limit_min,
            warn_pct,
            action,
            limit_kbps,
            days,
            bonus_day: prev_bonus_day,
            bonus_min: prev_bonus_min,
        };

        if let Some(idx) = existing_pos {
            doc.rules[idx] = rule;
        } else {
            doc.rules.push(rule);
        }

        if let Err(e) = self.save_app_quotas_doc(&doc) {
            return json!({ "success": false, "error": e });
        }
        append_evlog(
            &self.cfg.tmp_dir,
            "info",
            "app_quota",
            &format!("appquotaset id={id} limit={daily_limit_min}m"),
        );
        self.reconcile_all_quota_tables().await;
        let mut res = self.rpc_appquotalist();
        if let Some(obj) = res.as_object_mut() {
            obj.insert("id".to_string(), Value::String(id));
        }
        res
    }

    // =========================================================================
    // RPC 3 (Write): appquotadel
    // =========================================================================
    pub(crate) async fn rpc_appquotadel(&self, params: &Value) -> Value {
        if let Err(e) = self.ensure_writable("appquotadel") {
            return json!({ "success": false, "error": e });
        }
        let id = param_str(params, "id", "").trim().to_string();
        if !is_safe_id(&id) {
            return json!({ "success": false, "error": "invalid quota id" });
        }
        let mut doc = self.load_app_quotas_doc();
        let before = doc.rules.len();
        doc.rules.retain(|r| r.id != id);
        if doc.rules.len() == before {
            return json!({ "success": false, "error": "quota rule not found" });
        }
        if let Err(e) = self.save_app_quotas_doc(&doc) {
            return json!({ "success": false, "error": e });
        }
        append_evlog(
            &self.cfg.tmp_dir,
            "info",
            "app_quota",
            &format!("appquotadel id={id}"),
        );
        self.reconcile_all_quota_tables().await;
        self.rpc_appquotalist()
    }

    // =========================================================================
    // RPC 4 (Write): appquotabonus
    // =========================================================================
    pub(crate) async fn rpc_appquotabonus(&self, params: &Value) -> Value {
        if let Err(e) = self.ensure_writable("appquotabonus") {
            return json!({ "success": false, "error": e });
        }
        let id = param_str(params, "id", "").trim().to_string();
        if !is_safe_id(&id) {
            return json!({ "success": false, "error": "invalid quota id" });
        }
        let reset = param_bool(params, "reset", false);
        let add_min = parse_u32_param(params, "add_min", 30).min(720);
        let today = format_local_day(now_unix_secs() as i64);

        let mut doc = self.load_app_quotas_doc();
        let Some(rule) = doc.rules.iter_mut().find(|r| r.id == id) else {
            return json!({ "success": false, "error": "quota rule not found" });
        };

        if reset {
            rule.bonus_day.clear();
            rule.bonus_min = 0;
        } else {
            if rule.bonus_day != today {
                rule.bonus_day = today.clone();
                rule.bonus_min = 0;
            }
            rule.bonus_min = rule.bonus_min.saturating_add(add_min).min(720);
        }

        if let Err(e) = self.save_app_quotas_doc(&doc) {
            return json!({ "success": false, "error": e });
        }
        append_evlog(
            &self.cfg.tmp_dir,
            "info",
            "app_quota",
            &format!(
                "appquotabonus id={id} reset={reset} bonus_min={}",
                doc.rules
                    .iter()
                    .find(|r| r.id == id)
                    .map(|r| r.bonus_min)
                    .unwrap_or(0)
            ),
        );
        self.reconcile_all_quota_tables().await;
        self.rpc_appquotalist()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::ZoraConfig;
    use std::fs;
    use std::sync::Arc;
    use tokio::sync::watch;
    use zora_ebpf::{EbpfConfig, EbpfRuntime};
    use zora_geoip::{GeoIpConfig, GeoIpManager};

    async fn make_quota_disp(tag: &str) -> (PathBuf, ZoraDispatcher) {
        let root = std::env::temp_dir().join(format!(
            "zora-app-quotas-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let state = root.join("state");
        let tmp = root.join("tmp");
        let wal = root.join("wal");
        fs::create_dir_all(&state).unwrap();
        fs::create_dir_all(&tmp).unwrap();
        fs::create_dir_all(&wal).unwrap();

        fs::write(
            tmp.join("zora-lan.json"),
            r#"{"primary_dev":"br-lan","primary_ip":"192.168.1.5","devs":["br-lan"],"subnets":[{"ip":"192.168.1.5","plen":24,"cidr":"192.168.1.0/24"}]}"#,
        )
        .unwrap();
        fs::write(
            tmp.join("arp"),
            "IP address       HW type     Flags       HW address            Mask     Device\n\
192.168.1.101    0x1         0x2         aa:bb:cc:dd:ee:01     *        br-lan\n\
192.168.1.102    0x1         0x2         aa:bb:cc:dd:ee:02     *        br-lan\n",
        )
        .unwrap();
        fs::write(
            state.join("apps.json"),
            serde_json::to_string(&json!({
                "apps": [
                    { "name": "王者荣耀", "class": "game", "sigs": [{ "host": "pvp.qq.com" }] },
                    { "name": "和平精英", "class": "game", "sigs": [{ "host": "gp.qq.com" }] },
                    { "name": "小红书", "class": "social", "sigs": [{ "host": "xiaohongshu.com" }] },
                    { "name": "微信", "class": "social", "sigs": [{ "host": "weixin.qq.com" }] },
                    { "name": "Bilibili", "class": "video", "sigs": [{ "host": "bilibili.com" }] }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            state.join("app_ips.json"),
            serde_json::to_string(&json!({
                "王者荣耀": ["119.29.29.29"],
                "和平精英": ["119.29.29.30"],
                "小红书": ["180.76.76.76"]
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            state.join("groups.json"),
            serde_json::to_string(&json!({
                "groups": [
                    { "id": "kids", "name": "Kids", "macs": ["aa:bb:cc:dd:ee:01", "aa:bb:cc:dd:ee:02"] }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let (_tx, rx) = watch::channel(false);
        let ebpf = Arc::new(
            EbpfRuntime::start(
                EbpfConfig {
                    enabled: false,
                    ..EbpfConfig::default()
                },
                rx,
            )
            .await,
        );
        let geoip = Arc::new(GeoIpManager::new(GeoIpConfig::default()));
        let cfg = ZoraConfig {
            state_dir: state,
            tmp_dir: tmp.clone(),
            wal_dir: wal,
            arp_path: tmp.join("arp"),
            leases_path: tmp.join("dhcp.leases"),
            conntrack_path: tmp.join("nf_conntrack"),
            rule_file: tmp.join("90-zora-block.nft"),
            run_nft_selfcheck: false,
            read_only: false,
            ..ZoraConfig::default()
        };
        (root, ZoraDispatcher::new(cfg, geoip, ebpf))
    }

    #[tokio::test]
    async fn test_app_quotas_categories_mixed_custom_actions_bonus_and_cleanup() {
        let (root, disp) = make_quota_disp("full").await;
        let today = format_local_day(now_unix_secs() as i64);

        // Device 01: 王者荣耀 45m, 和平精英 20m, 小红书 25m, 微信 10m
        let ledger = json!({
            "v": 2,
            "day": today,
            "days": {
                today.clone(): {
                    "devs": {
                        "aa:bb:cc:dd:ee:01": { "ip": "192.168.1.101", "mac": "aa:bb:cc:dd:ee:01" }
                    },
                    "hours": {
                        "14": {
                            "aa:bb:cc:dd:ee:01": {
                                "王者荣耀": { "b": 500000, "u": 100000, "d": 400000, "dd": 400000, "du": 100000, "m": 45 },
                                "和平精英": { "b": 200000, "u": 50000, "d": 150000, "dd": 150000, "du": 50000, "m": 20 },
                                "小红书":   { "b": 800000, "u": 100000, "d": 700000, "dd": 700000, "du": 100000, "m": 25 },
                                "微信":     { "b": 100000, "u": 30000, "d": 70000, "dd": 70000, "du": 30000, "m": 10 }
                            }
                        }
                    }
                }
            }
        });
        let ledger_doc: crate::app_ledger::AppLedgerDoc =
            serde_json::from_value(ledger).expect("valid ledger json");
        {
            let mut db_guard = disp.history_db.lock().unwrap();
            let db = db_guard.as_mut().expect("history_db active");
            db.flush_checkpoint_payload(
                crate::history_db::HistoryFlushPayload {
                    mins: Vec::new(),
                    hours: Vec::new(),
                    days: Vec::new(),
                    ledger: Some(ledger_doc),
                    events: Vec::new(),
                    presence_doc: None,
                },
                now_unix_secs(),
                &crate::state::StoragePolicy::default(),
                true,
            )
            .expect("seed ledger into history_db");
        }

        // 1. All Games category quota (45 + 20 = 65m >= 60m -> exceeded, app_block)
        let r1 = disp
            .rpc_appquotaset(&json!({
                "id": "q_games",
                "name": "全游戏限制",
                "target_type": "device",
                "target": "aa:bb:cc:dd:ee:01",
                "categories": ["game"],
                "apps": [],
                "daily_limit_min": 60,
                "warn_pct": 80,
                "action": "app_block"
            }))
            .await;
        assert_eq!(r1["success"], json!(true));

        // 2. Social category quota (25 + 10 = 35m / 40m = 87% -> warn, limit)
        let r2 = disp
            .rpc_appquotaset(&json!({
                "id": "q_social",
                "name": "社交应用",
                "target_type": "device",
                "target": "aa:bb:cc:dd:ee:01",
                "categories": ["social"],
                "daily_limit_min": 40,
                "warn_pct": 80,
                "action": "limit",
                "limit_kbps": 256
            }))
            .await;
        assert_eq!(r2["success"], json!(true));

        // 3. Custom mixed group: 王者荣耀 + 小红书 (45 + 25 = 70m >= 60m -> exceeded, limit)
        let r3 = disp
            .rpc_appquotaset(&json!({
                "id": "q_mix",
                "name": "王者+小红书",
                "target_type": "group",
                "target": "kids",
                "categories": [],
                "apps": ["王者荣耀", "小红书"],
                "daily_limit_min": 60,
                "action": "limit",
                "limit_kbps": 128
            }))
            .await;
        assert_eq!(r3["success"], json!(true));

        let rules = r3["rules"].as_array().unwrap();
        let rg = rules.iter().find(|r| r["id"] == "q_games").unwrap();
        let rs = rules.iter().find(|r| r["id"] == "q_social").unwrap();
        let rm = rules.iter().find(|r| r["id"] == "q_mix").unwrap();
        assert_eq!(rg["used_min"], json!(65));
        assert_eq!(rg["status"], json!("exceeded"));
        assert_eq!(rg["resolved_apps_count"], json!(2));
        assert_eq!(rs["used_min"], json!(35));
        assert_eq!(rs["status"], json!("warn"));
        assert_eq!(rm["used_min"], json!(70));
        assert_eq!(rm["status"], json!("exceeded"));

        // Verify derived enforcement: q_games blocks both game apps on .101; q_mix limits .101 & .102 at 128 kbps
        let enf = disp.active_quota_enforcement(now_unix_secs() as i64);
        assert!(enf.app_blocks.contains(&("192.168.1.101".into(), "王者荣耀".into())));
        assert!(enf.app_blocks.contains(&("192.168.1.101".into(), "和平精英".into())));
        assert!(enf.limits.contains_key("192.168.1.101"));
        assert!(enf.limits.contains_key("192.168.1.102"));

        // Grant +30m bonus to q_games -> limit becomes 90m > 65m -> immediately unblocked!
        let rb = disp
            .rpc_appquotabonus(&json!({ "id": "q_games", "add_min": 30 }))
            .await;
        assert_eq!(rb["success"], json!(true));
        let rg2 = rb["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "q_games")
            .unwrap();
        assert_eq!(rg2["effective_limit_min"], json!(90));
        assert_eq!(rg2["status"], json!("ok"));

        let enf2 = disp.active_quota_enforcement(now_unix_secs() as i64);
        assert!(enf2.app_blocks.is_empty());

        // Delete q_mix -> limits clear completely!
        let rd = disp.rpc_appquotadel(&json!({ "id": "q_mix" })).await;
        assert_eq!(rd["success"], json!(true));
        let enf3 = disp.active_quota_enforcement(now_unix_secs() as i64);
        assert!(enf3.limits.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn test_app_quotas_nft_reconcilers_and_safety_guards() {
        let (root, disp) = make_quota_disp("nft_guards").await;
        let today = format_local_day(now_unix_secs() as i64);

        // Seed app_ips.json so zora_tag emits real IPv4 app sets for 王者荣耀
        fs::write(
            disp.state_path("app_ips.json"),
            serde_json::to_string(&json!({
                "王者荣耀": ["119.29.29.29/32"]
            }))
            .unwrap(),
        )
        .unwrap();

        // Seed ledger: .101 (device 01) & .102 (device 02) both have 90m on 王者荣耀
        let ledger_doc: crate::app_ledger::AppLedgerDoc = serde_json::from_value(json!({
            "v": 2,
            "day": today,
            "days": {
                today.clone(): {
                    "devs": {
                        "aa:bb:cc:dd:ee:01": { "ip": "192.168.1.101", "mac": "aa:bb:cc:dd:ee:01" },
                        "aa:bb:cc:dd:ee:02": { "ip": "192.168.1.102", "mac": "aa:bb:cc:dd:ee:02" }
                    },
                    "hours": {
                        "15": {
                            "aa:bb:cc:dd:ee:01": {
                                "王者荣耀": { "b": 900000, "u": 100000, "d": 800000, "dd": 800000, "du": 100000, "m": 90 }
                            },
                            "aa:bb:cc:dd:ee:02": {
                                "王者荣耀": { "b": 900000, "u": 100000, "d": 800000, "dd": 800000, "du": 100000, "m": 90 }
                            }
                        }
                    }
                }
            }
        }))
        .unwrap();
        {
            let mut db_guard = disp.history_db.lock().unwrap();
            db_guard
                .as_mut()
                .unwrap()
                .flush_checkpoint_payload(
                    crate::history_db::HistoryFlushPayload {
                        mins: Vec::new(),
                        hours: Vec::new(),
                        days: Vec::new(),
                        ledger: Some(ledger_doc),
                        events: Vec::new(),
                        presence_doc: None,
                    },
                    now_unix_secs(),
                    &crate::state::StoragePolicy::default(),
                    true,
                )
                .unwrap();
        }

        // Rule 1: device 01 -> action=app_block -> zora_tag must emit drop rule for 192.168.1.101 + 119.29.29.29
        let _ = disp
            .rpc_appquotaset(&json!({
                "id": "q_tag",
                "target_type": "device",
                "target": "aa:bb:cc:dd:ee:01",
                "apps": "王者荣耀",
                "daily_limit_min": 60,
                "action": "app_block"
            }))
            .await;
        let (tag_nft, _, _, blk_cnt) = disp.build_zora_tag_ruleset(None);
        assert!(blk_cnt >= 1, "expected zora_tag block rule, got:\n{tag_nft}");
        assert!(tag_nft.contains("192.168.1.101"));
        assert!(tag_nft.contains("119.29.29.29"));

        // Rule 2: device 02 -> action=block -> render_zora_block_nft must emit MAC without mutating blocked.json
        let _ = disp
            .rpc_appquotaset(&json!({
                "id": "q_blk",
                "target_type": "device",
                "target": "aa:bb:cc:dd:ee:02",
                "apps": ["王者荣耀"],
                "daily_limit_min": 60,
                "action": "block"
            }))
            .await;
        let (blk_nft, mac_cnt, _, _, _, _, _) = disp.render_zora_block_nft();
        assert_eq!(mac_cnt, 1);
        assert!(blk_nft.unwrap_or_default().contains("aa:bb:cc:dd:ee:02"));
        assert!(!disp.state_path("blocked.json").exists());

        // Safety guard 1: Whitelisting device 02 immediately exempts it from enforcement
        fs::write(
            disp.state_path("whitelist.json"),
            serde_json::to_string(&json!({ "macs": ["aa:bb:cc:dd:ee:02"] })).unwrap(),
        )
        .unwrap();
        let enf_wl = disp.active_quota_enforcement(now_unix_secs() as i64);
        assert!(!enf_wl.block_macs.contains_key("aa:bb:cc:dd:ee:02"));

        // Safety guard 2: Trusted proxy IP (192.168.1.101) is NEVER blocked by app_block
        fs::write(
            disp.state_path("trusted_proxies.json"),
            serde_json::to_string(&json!({ "192.168.1.101": true })).unwrap(),
        )
        .unwrap();
        let enf_tp = disp.active_quota_enforcement(now_unix_secs() as i64);
        assert!(enf_tp.app_blocks.is_empty());

        let _ = fs::remove_dir_all(&root);
    }
}
