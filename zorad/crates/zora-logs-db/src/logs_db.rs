//! Dedicated high-churn `logs.db` (SQLite WAL) isolated from the long-term
//! `history.db`.
//!
//! Tables are bounded rings with strict `MAX_ROWS` and TTL retention:
//! `dns_log`, `flow_log`, `evlog`, plus a `timeslice_blobs` table consumed by
//! [`crate::blob_store::BlobStore`].
//!
//! Writes are batched in single transactions (zero per-row fsync, WAL +
//! `synchronous=NORMAL`), corruption is self-healed via `quick_check(1)` on
//! writable open, and `read_only` mode never creates/quarantines files.

use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OpenFlags, Transaction};

use crate::error::LogsError;

pub const CACHE_SIZE_TINY: i64 = -512;
pub const CACHE_SIZE_BALANCED: i64 = -2000;
pub const CACHE_SIZE_ARCHIVE: i64 = -2000;

pub const DEFAULT_MAX_DNS_ROWS: u64 = 2_000;
pub const DEFAULT_MAX_FLOW_ROWS: u64 = 2_000;
pub const DEFAULT_MAX_EVLOG_ROWS: u64 = 1_500;
pub const DEFAULT_TTL_SECS: u64 = 7 * 24 * 60 * 60;
pub const DEFAULT_QUERY_LIMIT: usize = 200;
pub const MAX_QUERY_LIMIT: usize = 10_000;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS dns_log (
    ts INTEGER NOT NULL,
    client_key TEXT NOT NULL,
    domain TEXT NOT NULL,
    qtype TEXT NOT NULL,
    rcode INTEGER NOT NULL,
    blocked INTEGER NOT NULL,
    upstream TEXT NOT NULL,
    latency_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_dns_log_ts ON dns_log(ts DESC);
CREATE TABLE IF NOT EXISTS flow_log (
    ts INTEGER NOT NULL,
    src_key TEXT NOT NULL,
    dst_ip TEXT NOT NULL,
    dst_port INTEGER NOT NULL,
    proto TEXT NOT NULL,
    domain TEXT NOT NULL,
    app TEXT NOT NULL,
    outbound TEXT NOT NULL,
    node TEXT NOT NULL,
    up_bytes INTEGER NOT NULL,
    dn_bytes INTEGER NOT NULL,
    duration_s INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_flow_log_ts ON flow_log(ts DESC);
CREATE TABLE IF NOT EXISTS evlog (
    ts INTEGER NOT NULL,
    level TEXT NOT NULL,
    kind TEXT NOT NULL,
    device_key TEXT NOT NULL,
    summary TEXT NOT NULL,
    detail_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_evlog_ts ON evlog(ts DESC);
CREATE TABLE IF NOT EXISTS timeslice_blobs (
    day_key TEXT PRIMARY KEY,
    codec TEXT NOT NULL,
    raw_bytes INTEGER NOT NULL,
    blob BLOB NOT NULL,
    updated_ts INTEGER NOT NULL
);
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogsTier {
    Tiny,
    Balanced,
    Archive,
}

impl LogsTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tiny => "tiny",
            Self::Balanced => "balanced",
            Self::Archive => "archive",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, LogsError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tiny" => Ok(Self::Tiny),
            "balanced" => Ok(Self::Balanced),
            "archive" => Ok(Self::Archive),
            other => Err(LogsError::invalid(format!(
                "unknown logs_db tier '{other}' (expected tiny/balanced/archive)"
            ))),
        }
    }
}

/// Tier-aware default path: Tiny keeps high-churn logs on tmpfs at
/// `/tmp/zora-logs.db`; Balanced/Archive place `logs.db` beside `history.db`.
pub fn default_logs_db_path(tier: LogsTier, history_dir: &Path) -> PathBuf {
    match tier {
        LogsTier::Tiny => PathBuf::from("/tmp/zora-logs.db"),
        LogsTier::Balanced | LogsTier::Archive => history_dir.join("logs.db"),
    }
}

pub fn logs_db_path_for_tier(tier: &str, history_dir: &Path) -> Result<PathBuf, LogsError> {
    Ok(default_logs_db_path(LogsTier::parse(tier)?, history_dir))
}

pub const fn default_cache_size_for_tier(tier: LogsTier) -> i64 {
    match tier {
        LogsTier::Tiny => CACHE_SIZE_TINY,
        LogsTier::Balanced => CACHE_SIZE_BALANCED,
        LogsTier::Archive => CACHE_SIZE_ARCHIVE,
    }
}

#[derive(Debug, Clone)]
pub struct LogsDbConfig {
    pub path: PathBuf,
    /// SQLite `PRAGMA cache_size` value in KiB pages (negative = KiB limit).
    pub cache_size: i64,
    pub read_only: bool,
    pub max_dns_rows: u64,
    pub max_flow_rows: u64,
    pub max_evlog_rows: u64,
    pub dns_ttl_secs: u64,
    pub flow_ttl_secs: u64,
    pub evlog_ttl_secs: u64,
}

impl Default for LogsDbConfig {
    fn default() -> Self {
        Self {
            path: PathBuf::from("/tmp/zora-logs.db"),
            cache_size: CACHE_SIZE_BALANCED,
            read_only: false,
            max_dns_rows: DEFAULT_MAX_DNS_ROWS,
            max_flow_rows: DEFAULT_MAX_FLOW_ROWS,
            max_evlog_rows: DEFAULT_MAX_EVLOG_ROWS,
            dns_ttl_secs: DEFAULT_TTL_SECS,
            flow_ttl_secs: DEFAULT_TTL_SECS,
            evlog_ttl_secs: DEFAULT_TTL_SECS,
        }
    }
}

impl LogsDbConfig {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }

    pub fn for_tier(history_dir: &Path, tier: LogsTier) -> Self {
        Self {
            path: default_logs_db_path(tier, history_dir),
            cache_size: default_cache_size_for_tier(tier),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsLogRow {
    pub ts: i64,
    pub client_key: String,
    pub domain: String,
    pub qtype: String,
    pub rcode: i64,
    pub blocked: bool,
    pub upstream: String,
    pub latency_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowLogRow {
    pub ts: i64,
    pub src_key: String,
    pub dst_ip: String,
    pub dst_port: i64,
    pub proto: String,
    pub domain: String,
    pub app: String,
    pub outbound: String,
    pub node: String,
    pub up_bytes: i64,
    pub dn_bytes: i64,
    pub duration_s: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvlogRow {
    pub ts: i64,
    pub level: String,
    pub kind: String,
    pub device_key: String,
    pub summary: String,
    pub detail_json: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DnsQuery {
    pub from_ts: Option<i64>,
    pub to_ts: Option<i64>,
    pub client_key: Option<String>,
    pub domain: Option<String>,
    pub blocked: Option<bool>,
    pub limit: usize,
}

impl DnsQuery {
    pub fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlowQuery {
    pub from_ts: Option<i64>,
    pub to_ts: Option<i64>,
    pub src_key: Option<String>,
    pub domain: Option<String>,
    pub app: Option<String>,
    pub proto: Option<String>,
    pub limit: usize,
}

impl FlowQuery {
    pub fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EvlogQuery {
    pub from_ts: Option<i64>,
    pub to_ts: Option<i64>,
    pub device_key: Option<String>,
    pub kind: Option<String>,
    pub level: Option<String>,
    pub limit: usize,
}

impl EvlogQuery {
    pub fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneStats {
    pub dns_deleted: u64,
    pub flow_deleted: u64,
    pub evlog_deleted: u64,
}

impl PruneStats {
    pub const fn total(&self) -> u64 {
        self.dns_deleted
            .saturating_add(self.flow_deleted)
            .saturating_add(self.evlog_deleted)
    }
}

pub struct LogsDb {
    conn: Connection,
    path: PathBuf,
    config: LogsDbConfig,
    quarantined: Option<PathBuf>,
}

impl LogsDb {
    pub fn open(config: LogsDbConfig) -> Result<Self, LogsError> {
        if config.read_only {
            return Self::open_read_only_with_config(config);
        }
        ensure_parent_dir(&config.path)?;
        let mut quarantined = None;
        if config.path.exists() && quick_check_existing(&config.path).is_err() {
            quarantined = Some(quarantine_corrupt_db(&config.path)?);
        }
        let conn = open_writable_base(&config.path, config.cache_size)?;
        conn.execute_batch(SCHEMA_SQL)?;
        chmod_sqlite_files(&config.path);
        Ok(Self {
            conn,
            path: config.path.clone(),
            config,
            quarantined,
        })
    }

    pub fn open_default(path: impl Into<PathBuf>) -> Result<Self, LogsError> {
        Self::open(LogsDbConfig::new(path))
    }

    pub fn open_read_only(path: impl Into<PathBuf>) -> Result<Self, LogsError> {
        let mut cfg = LogsDbConfig::new(path);
        cfg.read_only = true;
        Self::open_read_only_with_config(cfg)
    }

    fn open_read_only_with_config(config: LogsDbConfig) -> Result<Self, LogsError> {
        let path = config.path.clone();
        if !path.is_file() {
            return Err(LogsError::NotFound(format!(
                "logs database not found: {}",
                path.display()
            )));
        }
        let conn = open_read_only_connection(&path)?;
        Ok(Self {
            conn,
            path,
            config,
            quarantined: None,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn config(&self) -> &LogsDbConfig {
        &self.config
    }

    pub fn is_read_only(&self) -> bool {
        self.config.read_only
    }

    pub fn quarantined_backup(&self) -> Option<&Path> {
        self.quarantined.as_deref()
    }

    fn ensure_writable(&self) -> Result<(), LogsError> {
        if self.config.read_only {
            Err(LogsError::ReadOnly)
        } else {
            Ok(())
        }
    }

    fn chmod_files(&self) {
        chmod_sqlite_files(&self.path);
    }

    /// Batch insert DNS log rows in one transaction. Enforces the configured
    /// MAX_ROWS cap atomically by trimming the oldest rows after insertion.
    pub fn insert_dns_batch(&mut self, rows: &[DnsLogRow]) -> Result<usize, LogsError> {
        self.ensure_writable()?;
        if rows.is_empty() {
            return Ok(0);
        }
        let max_rows = self.config.max_dns_rows;
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO dns_log(ts, client_key, domain, qtype, rcode, blocked, upstream, latency_ms)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for row in rows {
                stmt.execute(params![
                    row.ts,
                    row.client_key,
                    row.domain,
                    row.qtype,
                    row.rcode,
                    if row.blocked { 1i64 } else { 0i64 },
                    row.upstream,
                    row.latency_ms
                ])?;
            }
        }
        trim_max_rows_tx(&tx, "dns_log", max_rows)?;
        tx.commit()?;
        self.chmod_files();
        Ok(rows.len())
    }

    pub fn insert_flow_batch(&mut self, rows: &[FlowLogRow]) -> Result<usize, LogsError> {
        self.ensure_writable()?;
        if rows.is_empty() {
            return Ok(0);
        }
        let max_rows = self.config.max_flow_rows;
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO flow_log(ts, src_key, dst_ip, dst_port, proto, domain, app, outbound, node, up_bytes, dn_bytes, duration_s)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for row in rows {
                stmt.execute(params![
                    row.ts,
                    row.src_key,
                    row.dst_ip,
                    row.dst_port,
                    row.proto,
                    row.domain,
                    row.app,
                    row.outbound,
                    row.node,
                    row.up_bytes,
                    row.dn_bytes,
                    row.duration_s
                ])?;
            }
        }
        trim_max_rows_tx(&tx, "flow_log", max_rows)?;
        tx.commit()?;
        self.chmod_files();
        Ok(rows.len())
    }

    pub fn insert_evlog_batch(&mut self, rows: &[EvlogRow]) -> Result<usize, LogsError> {
        self.ensure_writable()?;
        if rows.is_empty() {
            return Ok(0);
        }
        let max_rows = self.config.max_evlog_rows;
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO evlog(ts, level, kind, device_key, summary, detail_json)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for row in rows {
                stmt.execute(params![
                    row.ts,
                    row.level,
                    row.kind,
                    row.device_key,
                    row.summary,
                    row.detail_json
                ])?;
            }
        }
        trim_max_rows_tx(&tx, "evlog", max_rows)?;
        tx.commit()?;
        self.chmod_files();
        Ok(rows.len())
    }

    pub fn insert_dns(&mut self, row: &DnsLogRow) -> Result<usize, LogsError> {
        self.insert_dns_batch(std::slice::from_ref(row))
    }

    pub fn insert_flow(&mut self, row: &FlowLogRow) -> Result<usize, LogsError> {
        self.insert_flow_batch(std::slice::from_ref(row))
    }

    pub fn insert_evlog(&mut self, row: &EvlogRow) -> Result<usize, LogsError> {
        self.insert_evlog_batch(std::slice::from_ref(row))
    }

    pub fn query_dns(&self, query: &DnsQuery) -> Result<Vec<DnsLogRow>, LogsError> {
        let mut sql = String::from(
            "SELECT ts, client_key, domain, qtype, rcode, blocked, upstream, latency_ms FROM dns_log",
        );
        let mut clauses: Vec<&str> = Vec::new();
        let mut params_v: Vec<Value> = Vec::new();
        if let Some(v) = query.from_ts {
            clauses.push("ts >= ?");
            params_v.push(Value::Integer(v));
        }
        if let Some(v) = query.to_ts {
            clauses.push("ts <= ?");
            params_v.push(Value::Integer(v));
        }
        if let Some(v) = query.client_key.as_ref() {
            clauses.push("client_key = ?");
            params_v.push(Value::Text(v.clone()));
        }
        if let Some(v) = query.domain.as_ref() {
            clauses.push("domain = ?");
            params_v.push(Value::Text(v.clone()));
        }
        if let Some(v) = query.blocked {
            clauses.push("blocked = ?");
            params_v.push(Value::Integer(if v { 1 } else { 0 }));
        }
        append_where_order_limit(&mut sql, &clauses, query.limit, &mut params_v);
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(params_v), |r| {
            Ok(DnsLogRow {
                ts: r.get(0)?,
                client_key: r.get(1)?,
                domain: r.get(2)?,
                qtype: r.get(3)?,
                rcode: r.get(4)?,
                blocked: r.get::<_, i64>(5)? != 0,
                upstream: r.get(6)?,
                latency_ms: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn query_flow(&self, query: &FlowQuery) -> Result<Vec<FlowLogRow>, LogsError> {
        let mut sql = String::from(
            "SELECT ts, src_key, dst_ip, dst_port, proto, domain, app, outbound, node, up_bytes, dn_bytes, duration_s FROM flow_log",
        );
        let mut clauses: Vec<&str> = Vec::new();
        let mut params_v: Vec<Value> = Vec::new();
        if let Some(v) = query.from_ts {
            clauses.push("ts >= ?");
            params_v.push(Value::Integer(v));
        }
        if let Some(v) = query.to_ts {
            clauses.push("ts <= ?");
            params_v.push(Value::Integer(v));
        }
        if let Some(v) = query.src_key.as_ref() {
            clauses.push("src_key = ?");
            params_v.push(Value::Text(v.clone()));
        }
        if let Some(v) = query.domain.as_ref() {
            clauses.push("domain = ?");
            params_v.push(Value::Text(v.clone()));
        }
        if let Some(v) = query.app.as_ref() {
            clauses.push("app = ?");
            params_v.push(Value::Text(v.clone()));
        }
        if let Some(v) = query.proto.as_ref() {
            clauses.push("proto = ?");
            params_v.push(Value::Text(v.clone()));
        }
        append_where_order_limit(&mut sql, &clauses, query.limit, &mut params_v);
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(params_v), |r| {
            Ok(FlowLogRow {
                ts: r.get(0)?,
                src_key: r.get(1)?,
                dst_ip: r.get(2)?,
                dst_port: r.get(3)?,
                proto: r.get(4)?,
                domain: r.get(5)?,
                app: r.get(6)?,
                outbound: r.get(7)?,
                node: r.get(8)?,
                up_bytes: r.get(9)?,
                dn_bytes: r.get(10)?,
                duration_s: r.get(11)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn query_evlog(&self, query: &EvlogQuery) -> Result<Vec<EvlogRow>, LogsError> {
        let mut sql =
            String::from("SELECT ts, level, kind, device_key, summary, detail_json FROM evlog");
        let mut clauses: Vec<&str> = Vec::new();
        let mut params_v: Vec<Value> = Vec::new();
        if let Some(v) = query.from_ts {
            clauses.push("ts >= ?");
            params_v.push(Value::Integer(v));
        }
        if let Some(v) = query.to_ts {
            clauses.push("ts <= ?");
            params_v.push(Value::Integer(v));
        }
        if let Some(v) = query.device_key.as_ref() {
            clauses.push("device_key = ?");
            params_v.push(Value::Text(v.clone()));
        }
        if let Some(v) = query.kind.as_ref() {
            clauses.push("kind = ?");
            params_v.push(Value::Text(v.clone()));
        }
        if let Some(v) = query.level.as_ref() {
            clauses.push("level = ?");
            params_v.push(Value::Text(v.clone()));
        }
        append_where_order_limit(&mut sql, &clauses, query.limit, &mut params_v);
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(params_v), |r| {
            Ok(EvlogRow {
                ts: r.get(0)?,
                level: r.get(1)?,
                kind: r.get(2)?,
                device_key: r.get(3)?,
                summary: r.get(4)?,
                detail_json: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn count_dns(&self) -> Result<u64, LogsError> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM dns_log", [], |r| r.get::<_, i64>(0))?
            .max(0) as u64)
    }

    pub fn count_flow(&self) -> Result<u64, LogsError> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM flow_log", [], |r| r.get::<_, i64>(0))?
            .max(0) as u64)
    }

    pub fn count_evlog(&self) -> Result<u64, LogsError> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM evlog", [], |r| r.get::<_, i64>(0))?
            .max(0) as u64)
    }

    /// Enforce TTL and MAX_ROWS atomically for all three ring tables, then run
    /// `PRAGMA incremental_vacuum` (and truncate the WAL checkpoint).
    pub fn prune_and_vacuum(&mut self) -> Result<PruneStats, LogsError> {
        self.prune_and_vacuum_at(now_unix_secs())
    }

    pub fn prune_and_vacuum_at(&mut self, now_ts: i64) -> Result<PruneStats, LogsError> {
        self.ensure_writable()?;
        let tx = self.conn.transaction()?;
        let dns_deleted = prune_table_tx(
            &tx,
            "dns_log",
            self.config.dns_ttl_secs,
            self.config.max_dns_rows,
            now_ts,
        )?;
        let flow_deleted = prune_table_tx(
            &tx,
            "flow_log",
            self.config.flow_ttl_secs,
            self.config.max_flow_rows,
            now_ts,
        )?;
        let evlog_deleted = prune_table_tx(
            &tx,
            "evlog",
            self.config.evlog_ttl_secs,
            self.config.max_evlog_rows,
            now_ts,
        )?;
        tx.commit()?;
        self.conn.execute_batch("PRAGMA incremental_vacuum;")?;
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        self.chmod_files();
        Ok(PruneStats {
            dns_deleted,
            flow_deleted,
            evlog_deleted,
        })
    }

    /// Online consistent backup using SQLite `VACUUM INTO` (never raw `cp` on a
    /// live WAL database). Writes a temp file in the destination parent, chmods
    /// it `0644`, and atomically renames into place.
    pub fn backup_into(&self, dest: &Path) -> Result<(), LogsError> {
        self.ensure_writable()?;
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let ts = now_unix_secs();
        let fname = dest
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("logs-backup.db");
        let parent = dest.parent().filter(|p| !p.as_os_str().is_empty());
        let base_parent = parent.unwrap_or_else(|| Path::new("."));
        let mut temp = base_parent.join(format!(".{fname}.tmp.{ts}"));
        let mut n = 1u64;
        while temp.exists() {
            temp = base_parent.join(format!(".{fname}.tmp.{ts}.{n}"));
            n += 1;
        }
        let escaped = temp.to_string_lossy().replace('\'', "''");
        if let Err(e) = self
            .conn
            .execute_batch(&format!("VACUUM INTO '{}'", escaped))
        {
            let _ = fs::remove_file(&temp);
            return Err(LogsError::Sqlite(e));
        }
        let _ = fs::set_permissions(&temp, fs::Permissions::from_mode(0o644));
        if let Err(e) = fs::rename(&temp, dest) {
            let _ = fs::remove_file(&temp);
            return Err(LogsError::Io(e));
        }
        chmod_sqlite_files(&self.path);
        Ok(())
    }

    pub fn backup_to(&self, dest: &Path) -> Result<(), LogsError> {
        self.backup_into(dest)
    }

    pub fn checkpoint_truncate(&self) -> Result<(), LogsError> {
        self.ensure_writable()?;
        self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        self.chmod_files();
        Ok(())
    }

    pub fn quick_check_ok(&self) -> Result<bool, LogsError> {
        let v: String = self
            .conn
            .query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        Ok(v.eq_ignore_ascii_case("ok"))
    }

    pub fn integrity_check_ok(&self) -> Result<bool, LogsError> {
        let v: String = self
            .conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        Ok(v.eq_ignore_ascii_case("ok"))
    }
}

fn append_where_order_limit(
    sql: &mut String,
    clauses: &[&str],
    limit: usize,
    params_v: &mut Vec<Value>,
) {
    if !clauses.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
    }
    sql.push_str(" ORDER BY ts DESC, rowid DESC LIMIT ?");
    let bounded = if limit == 0 {
        DEFAULT_QUERY_LIMIT
    } else {
        limit.min(MAX_QUERY_LIMIT)
    };
    params_v.push(Value::Integer(bounded as i64));
}

fn trim_max_rows_tx(tx: &Transaction<'_>, table: &str, max_rows: u64) -> Result<u64, LogsError> {
    if max_rows == 0 {
        return Ok(tx.execute(&format!("DELETE FROM {table}"), [])? as u64);
    }
    let count: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
    let count = count.max(0) as u64;
    if count <= max_rows {
        return Ok(0);
    }
    let excess = (count - max_rows).min(i64::MAX as u64) as i64;
    let deleted = tx.execute(
        &format!(
            "DELETE FROM {table} WHERE rowid IN (SELECT rowid FROM {table} ORDER BY ts ASC, rowid ASC LIMIT ?1)"
        ),
        params![excess],
    )?;
    Ok(deleted as u64)
}

fn prune_table_tx(
    tx: &Transaction<'_>,
    table: &str,
    ttl_secs: u64,
    max_rows: u64,
    now_ts: i64,
) -> Result<u64, LogsError> {
    let mut deleted = 0u64;
    if ttl_secs == 0 {
        deleted = deleted.saturating_add(tx.execute(&format!("DELETE FROM {table}"), [])? as u64);
    } else {
        let cutoff = now_ts.saturating_sub(ttl_secs.min(i64::MAX as u64) as i64);
        deleted = deleted.saturating_add(
            tx.execute(
                &format!("DELETE FROM {table} WHERE ts < ?1"),
                params![cutoff],
            )? as u64,
        );
    }
    deleted = deleted.saturating_add(trim_max_rows_tx(tx, table, max_rows)?);
    Ok(deleted)
}

pub(crate) fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0)
}

pub(crate) fn ensure_parent_dir(path: &Path) -> Result<(), LogsError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

pub(crate) fn chmod_sqlite_files(path: &Path) {
    for p in sqlite_sidecar_paths(path) {
        if p.exists() {
            let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o644));
        }
    }
}

fn sqlite_sidecar_paths(path: &Path) -> [PathBuf; 3] {
    [
        path.to_path_buf(),
        PathBuf::from(format!("{}-wal", path.display())),
        PathBuf::from(format!("{}-shm", path.display())),
    ]
}

pub(crate) fn open_writable_base(
    path: &Path,
    cache_size: i64,
) -> Result<Connection, LogsError> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_FULL_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_millis(5000))?;
    // auto_vacuum must be set before WAL/schema creation on a fresh DB.
    conn.execute_batch(
        "PRAGMA auto_vacuum=INCREMENTAL; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;",
    )?;
    conn.execute_batch(&format!("PRAGMA cache_size={};", cache_size))?;
    Ok(conn)
}

pub(crate) fn open_read_only_connection(path: &Path) -> Result<Connection, LogsError> {
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    let wal_uncheckpointed = fs::metadata(&wal).map(|m| m.len() > 0).unwrap_or(false);
    let raw = path.to_string_lossy().replace('?', "%3F").replace('#', "%23");
    let uri = if wal_uncheckpointed {
        format!("file:{raw}?mode=ro")
    } else {
        format!("file:{raw}?immutable=1")
    };
    let conn = Connection::open_with_flags(
        &uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(5000));
    // Read-only mode never quarantines or repairs; report corruption explicitly.
    match conn.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0)) {
        Ok(v) if v.eq_ignore_ascii_case("ok") => Ok(conn),
        Ok(v) => Err(LogsError::Corrupt(format!("quick_check reported: {v}"))),
        Err(e) => Err(LogsError::Corrupt(format!("quick_check error: {e}"))),
    }
}

pub(crate) fn quick_check_existing(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    if fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false) {
        let mut header = [0u8; 16];
        let mut f = OpenOptions::new()
            .read(true)
            .open(path)
            .map_err(|e| format!("open header failed: {e}"))?;
        let ok = f.read_exact(&mut header).is_ok() && &header == b"SQLite format 3\0";
        if !ok {
            return Err("invalid SQLite header".to_string());
        }
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_FULL_MUTEX,
    )
    .map_err(|e| format!("open failed: {e}"))?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(5000));
    let res = conn
        .query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))
        .map_err(|e| format!("quick_check error: {e}"));
    drop(conn);
    match res {
        Ok(v) if v.eq_ignore_ascii_case("ok") => Ok(()),
        Ok(v) => Err(format!("quick_check reported: {v}")),
        Err(e) => Err(e),
    }
}

pub(crate) fn quarantine_corrupt_db(path: &Path) -> Result<PathBuf, LogsError> {
    let ts = now_unix_secs();
    let mut backup = PathBuf::from(format!("{}.corrupt.{}", path.display(), ts));
    let mut n = 1u64;
    while backup.exists() {
        backup = PathBuf::from(format!("{}.corrupt.{}.{}", path.display(), ts, n));
        n += 1;
    }
    if path.exists() {
        fs::rename(path, &backup)?;
    }
    for suffix in ["-wal", "-shm"] {
        let src = PathBuf::from(format!("{}{}", path.display(), suffix));
        if !src.exists() {
            continue;
        }
        let dst = PathBuf::from(format!("{}{}", backup.display(), suffix));
        if let Err(rename_err) = fs::rename(&src, &dst) {
            if let Err(remove_err) = fs::remove_file(&src) {
                return Err(LogsError::Corrupt(format!(
                    "cannot quarantine or remove {}{}: rename failed ({rename_err}); remove failed ({remove_err})",
                    path.display(),
                    suffix
                )));
            }
        }
    }
    Ok(backup)
}
