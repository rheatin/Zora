use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use zora_logs_db::{
    default_cache_size_for_tier, default_logs_db_path, logs_db_path_for_tier, BlobCodec,
    BlobStore, BlobStoreConfig, DnsLogRow, DnsQuery, EvlogQuery, EvlogRow, FlowLogRow, FlowQuery,
    GzipCodec, LogsDb, LogsDbConfig, LogsError, LogsTier, CACHE_SIZE_BALANCED, CACHE_SIZE_TINY,
};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "zora-logs-db-test-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn dns_row(ts: i64, client: &str, domain: &str, blocked: bool) -> DnsLogRow {
    DnsLogRow {
        ts,
        client_key: client.to_string(),
        domain: domain.to_string(),
        qtype: "A".to_string(),
        rcode: 0,
        blocked,
        upstream: "1.1.1.1".to_string(),
        latency_ms: 12,
    }
}

fn flow_row(ts: i64, src: &str, app: &str, domain: &str, up: i64, dn: i64) -> FlowLogRow {
    FlowLogRow {
        ts,
        src_key: src.to_string(),
        dst_ip: "93.184.216.34".to_string(),
        dst_port: 443,
        proto: "tcp".to_string(),
        domain: domain.to_string(),
        app: app.to_string(),
        outbound: "Proxy".to_string(),
        node: "HK-01".to_string(),
        up_bytes: up,
        dn_bytes: dn,
        duration_s: 2,
    }
}

fn evlog_row(ts: i64, level: &str, kind: &str, device: &str, summary: &str) -> EvlogRow {
    EvlogRow {
        ts,
        level: level.to_string(),
        kind: kind.to_string(),
        device_key: device.to_string(),
        summary: summary.to_string(),
        detail_json: "{\"ok\":true}".to_string(),
    }
}

fn assert_mode_0644(path: &Path) {
    if path.exists() {
        let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o644, "expected 0644 for {}", path.display());
    }
}

#[test]
fn tier_paths_cache_sizes_and_config_helper() {
    let history_dir = Path::new("/mnt/data/zora");
    assert_eq!(
        default_logs_db_path(LogsTier::Tiny, history_dir),
        PathBuf::from("/tmp/zora-logs.db")
    );
    assert_eq!(
        default_logs_db_path(LogsTier::Balanced, history_dir),
        PathBuf::from("/mnt/data/zora/logs.db")
    );
    assert_eq!(
        default_logs_db_path(LogsTier::Archive, history_dir),
        PathBuf::from("/mnt/data/zora/logs.db")
    );
    assert_eq!(
        logs_db_path_for_tier("tiny", history_dir).unwrap(),
        PathBuf::from("/tmp/zora-logs.db")
    );
    assert_eq!(
        logs_db_path_for_tier("BALANCED", history_dir).unwrap(),
        PathBuf::from("/mnt/data/zora/logs.db")
    );
    assert!(logs_db_path_for_tier("unknown", history_dir).is_err());
    assert_eq!(default_cache_size_for_tier(LogsTier::Tiny), CACHE_SIZE_TINY);
    assert_eq!(
        default_cache_size_for_tier(LogsTier::Balanced),
        CACHE_SIZE_BALANCED
    );
    assert_eq!(CACHE_SIZE_TINY, -512);
    assert_eq!(CACHE_SIZE_BALANCED, -2000);
    let cfg = LogsDbConfig::for_tier(history_dir, LogsTier::Tiny);
    assert_eq!(cfg.path, PathBuf::from("/tmp/zora-logs.db"));
    assert_eq!(cfg.cache_size, -512);
    let cfg = LogsDbConfig::for_tier(history_dir, LogsTier::Archive);
    assert_eq!(cfg.path, PathBuf::from("/mnt/data/zora/logs.db"));
    assert_eq!(cfg.cache_size, -2000);
    assert_eq!(LogsTier::parse("archive").unwrap().as_str(), "archive");
}

#[test]
fn batch_insert_filtered_queries_exact_order_and_mode_0644() {
    let td = TempDir::new("queries");
    let path = td.path().join("logs.db");
    let mut db = LogsDb::open_default(&path).unwrap();
    assert!(db.quick_check_ok().unwrap());
    assert_eq!(db.quarantined_backup(), None);

    let dns_batch: Vec<DnsLogRow> = vec![
        dns_row(100, "ip:10.0.0.1", "a.example", false),
        dns_row(200, "ip:10.0.0.2", "b.example", true),
        dns_row(300, "ip:10.0.0.1", "c.example", false),
        dns_row(400, "ip:10.0.0.2", "d.example", true),
        dns_row(500, "ip:10.0.0.1", "e.example", false),
    ];
    assert_eq!(db.insert_dns_batch(&dns_batch).unwrap(), 5);
    assert_eq!(db.count_dns().unwrap(), 5);

    // Default ordering newest first with bounded default limit.
    let all = db.query_dns(&DnsQuery::default()).unwrap();
    assert_eq!(
        all.iter().map(|r| r.ts).collect::<Vec<_>>(),
        vec![500, 400, 300, 200, 100]
    );
    // Parameterized filters: range, client, domain, blocked, limit.
    let range = db
        .query_dns(&DnsQuery {
            from_ts: Some(200),
            to_ts: Some(400),
            ..DnsQuery::default()
        })
        .unwrap();
    assert_eq!(range.iter().map(|r| r.ts).collect::<Vec<_>>(), vec![400, 300, 200]);
    let client = db
        .query_dns(&DnsQuery {
            client_key: Some("ip:10.0.0.2".to_string()),
            ..DnsQuery::default()
        })
        .unwrap();
    assert_eq!(client.iter().map(|r| r.ts).collect::<Vec<_>>(), vec![400, 200]);
    assert!(client.iter().all(|r| r.blocked));
    let domain = db
        .query_dns(&DnsQuery {
            domain: Some("c.example".to_string()),
            ..DnsQuery::default()
        })
        .unwrap();
    assert_eq!(domain.len(), 1);
    assert_eq!(domain[0].ts, 300);
    let blocked = db
        .query_dns(&DnsQuery {
            blocked: Some(true),
            limit: 1,
            ..DnsQuery::default()
        })
        .unwrap();
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0].ts, 400);
    // Injection-looking filter value is safely parameterized and matches nothing.
    let inject = db
        .query_dns(&DnsQuery {
            domain: Some("x' OR 1=1 --".to_string()),
            ..DnsQuery::default()
        })
        .unwrap();
    assert!(inject.is_empty());

    let flow_batch = vec![
        flow_row(10, "10.0.0.1", "Web", "a.example", 10, 90),
        flow_row(30, "10.0.0.2", "Video", "b.example", 20, 180),
        flow_row(20, "10.0.0.1", "Video", "c.example", 30, 270),
    ];
    assert_eq!(db.insert_flow_batch(&flow_batch).unwrap(), 3);
    let all_flow = db.query_flow(&FlowQuery::default()).unwrap();
    assert_eq!(all_flow.iter().map(|r| r.ts).collect::<Vec<_>>(), vec![30, 20, 10]);
    let filtered_flow = db
        .query_flow(&FlowQuery {
            src_key: Some("10.0.0.1".to_string()),
            app: Some("Video".to_string()),
            from_ts: Some(15),
            to_ts: Some(25),
            ..FlowQuery::default()
        })
        .unwrap();
    assert_eq!(filtered_flow.len(), 1);
    assert_eq!(filtered_flow[0].ts, 20);
    let domain_flow = db
        .query_flow(&FlowQuery {
            domain: Some("b.example".to_string()),
            limit: 10,
            ..FlowQuery::default()
        })
        .unwrap();
    assert_eq!(domain_flow.len(), 1);
    assert_eq!(domain_flow[0].ts, 30);

    let ev_batch = vec![
        evlog_row(5, "info", "action", "aa:bb", "one"),
        evlog_row(15, "warn", "auth", "aa:bb", "two"),
        evlog_row(25, "error", "system", "cc:dd", "three"),
    ];
    assert_eq!(db.insert_evlog_batch(&ev_batch).unwrap(), 3);
    let all_ev = db.query_evlog(&EvlogQuery::default()).unwrap();
    assert_eq!(all_ev.iter().map(|r| r.ts).collect::<Vec<_>>(), vec![25, 15, 5]);
    let ev_kind = db
        .query_evlog(&EvlogQuery {
            kind: Some("auth".to_string()),
            ..EvlogQuery::default()
        })
        .unwrap();
    assert_eq!(ev_kind.len(), 1);
    assert_eq!(ev_kind[0].level, "warn");
    let ev_dev = db
        .query_evlog(&EvlogQuery {
            device_key: Some("cc:dd".to_string()),
            level: Some("error".to_string()),
            ..EvlogQuery::default()
        })
        .unwrap();
    assert_eq!(ev_dev.len(), 1);
    assert_eq!(ev_dev[0].summary, "three");

    // 0644 verification for main DB and WAL/SHM sidecars.
    assert_mode_0644(&path);
    assert_mode_0644(&PathBuf::from(format!("{}-wal", path.display())));
    assert_mode_0644(&PathBuf::from(format!("{}-shm", path.display())));
    db.checkpoint_truncate().unwrap();
    drop(db);
    // auto_vacuum persisted as INCREMENTAL (2).
    let conn = Connection::open(&path).unwrap();
    let av: i64 = conn
        .query_row("PRAGMA auto_vacuum", [], |r| r.get(0))
        .unwrap();
    assert_eq!(av, 2);
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode.to_ascii_lowercase(), "wal");
}

#[test]
fn strict_max_rows_ttl_prune_and_incremental_vacuum() {
    let td = TempDir::new("prune");
    let path = td.path().join("logs.db");
    let mut cfg = LogsDbConfig::new(&path);
    cfg.max_dns_rows = 5;
    cfg.max_flow_rows = 3;
    cfg.max_evlog_rows = 2;
    cfg.dns_ttl_secs = 100;
    cfg.flow_ttl_secs = 100;
    cfg.evlog_ttl_secs = 100;
    let mut db = LogsDb::open(cfg).unwrap();

    let now = 10_000i64;
    // Insert 10 rows with mixed ages; MAX_ROWS=5 should auto-trim on insert.
    let rows: Vec<DnsLogRow> = (0..10)
        .map(|i| {
            let ts = if i < 2 { now - 500 } else { now - 50 + i };
            dns_row(ts, "c", &format!("d{i}.example"), false)
        })
        .collect();
    db.insert_dns_batch(&rows).unwrap();
    assert_eq!(db.count_dns().unwrap(), 5, "MAX_ROWS must be enforced on insert");
    assert!(db.query_dns(&DnsQuery::with_limit(100)).unwrap().iter().all(|r| r.ts > now - 500));

    // Add old rows that are within max rows but older than TTL.
    let old_rows = vec![
        dns_row(now - 300, "c", "old1.example", false),
        dns_row(now - 200, "c", "old2.example", false),
    ];
    db.insert_dns_batch(&old_rows).unwrap();
    // MAX_ROWS trims by ts ASC (oldest first) -> old rows already evicted; verify
    // explicit TTL path with flow/evlog below where rows are not MAX_ROWS-trimmed.
    assert_eq!(db.count_dns().unwrap(), 5);

    let flow_rows = vec![
        flow_row(now - 300, "s", "Old", "old.example", 1, 2),
        flow_row(now - 200, "s", "Old", "old.example", 1, 2),
        flow_row(now - 10, "s", "New", "new.example", 1, 2),
    ];
    // Flow MAX_ROWS=3 keeps all three (newest 3).
    db.insert_flow_batch(&flow_rows).unwrap();
    assert_eq!(db.count_flow().unwrap(), 3);

    let ev_rows = vec![
        evlog_row(now - 300, "info", "old", "d", "old"),
        evlog_row(now - 10, "info", "new", "d", "new"),
    ];
    db.insert_evlog_batch(&ev_rows).unwrap();
    assert_eq!(db.count_evlog().unwrap(), 2);

    let stats = db.prune_and_vacuum_at(now).unwrap();
    assert_eq!(stats.dns_deleted, 0, "dns rows were all fresh");
    assert_eq!(stats.flow_deleted, 2, "two flow rows older than 100s TTL");
    assert_eq!(stats.evlog_deleted, 1, "one evlog row older than 100s TTL");
    assert_eq!(db.count_flow().unwrap(), 1);
    assert_eq!(db.count_evlog().unwrap(), 1);
    assert_eq!(db.query_flow(&FlowQuery::default()).unwrap()[0].app, "New");

    // TTL=0 removes all rows in that table; MAX_ROWS=0 keeps zero rows.
    let path2 = td.path().join("logs2.db");
    let mut cfg2 = LogsDbConfig::new(&path2);
    cfg2.max_dns_rows = 0;
    cfg2.flow_ttl_secs = 0;
    cfg2.max_flow_rows = 100;
    let mut db2 = LogsDb::open(cfg2).unwrap();
    db2.insert_dns(&dns_row(now, "c", "x.example", false)).unwrap();
    assert_eq!(db2.count_dns().unwrap(), 0);
    db2.insert_flow(&flow_row(now, "s", "A", "a", 1, 1)).unwrap();
    let st = db2.prune_and_vacuum_at(now).unwrap();
    assert_eq!(st.flow_deleted, 1);
    assert_eq!(db2.count_flow().unwrap(), 0);
}

#[test]
fn high_churn_stress_bounded_rows_fast_query_and_online_backup_integrity() {
    let td = TempDir::new("stress");
    let path = td.path().join("logs.db");
    let mut cfg = LogsDbConfig::new(&path);
    cfg.max_dns_rows = 500;
    cfg.max_flow_rows = 300;
    cfg.dns_ttl_secs = 365 * 86400;
    cfg.flow_ttl_secs = 365 * 86400;
    cfg.max_evlog_rows = 200;
    let mut db = LogsDb::open(cfg).unwrap();

    let base = 1_700_000_000i64;
    let start = Instant::now();
    for batch in 0..20 {
        let rows: Vec<DnsLogRow> = (0..500)
            .map(|i| {
                let n = batch * 500 + i;
                dns_row(
                    base + n as i64,
                    &format!("client-{}", n % 17),
                    &format!("d{}.example.com", n % 100),
                    n % 2 == 0,
                )
            })
            .collect();
        db.insert_dns_batch(&rows).unwrap();
        assert!(db.count_dns().unwrap() <= 500);
    }
    for batch in 0..20 {
        let rows: Vec<FlowLogRow> = (0..250)
            .map(|i| {
                let n = batch * 250 + i;
                flow_row(
                    base + n as i64,
                    &format!("192.168.1.{}", 1 + n % 20),
                    if n % 3 == 0 { "Video" } else { "Web" },
                    &format!("f{}.example.com", n % 40),
                    (n % 1000) as i64,
                    (n % 1000) as i64 * 10,
                )
            })
            .collect();
        db.insert_flow_batch(&rows).unwrap();
        assert!(db.count_flow().unwrap() <= 300);
    }
    let insert_elapsed = start.elapsed();
    assert!(
        insert_elapsed < Duration::from_secs(30),
        "batched inserts too slow: {insert_elapsed:?}"
    );
    assert_eq!(db.count_dns().unwrap(), 500);
    assert_eq!(db.count_flow().unwrap(), 300);

    let q_start = Instant::now();
    let q = db
        .query_dns(&DnsQuery {
            from_ts: Some(base + 9_000),
            to_ts: Some(base + 10_000),
            blocked: Some(true),
            limit: 100,
            ..DnsQuery::default()
        })
        .unwrap();
    let q_elapsed = q_start.elapsed();
    assert!(!q.is_empty());
    assert!(q.len() <= 100);
    assert!(q.iter().all(|r| r.blocked && r.ts >= base + 9_000 && r.ts <= base + 10_000));
    assert!(
        q_elapsed < Duration::from_secs(2),
        "bounded query too slow: {q_elapsed:?}"
    );

    let backup = td.path().join("backup").join("logs-backup.db");
    db.backup_into(&backup).unwrap();
    assert!(backup.exists());
    assert_mode_0644(&backup);
    assert_mode_0644(&path);
    assert_mode_0644(&PathBuf::from(format!("{}-wal", path.display())));
    assert_mode_0644(&PathBuf::from(format!("{}-shm", path.display())));

    // Backup must pass PRAGMA integrity_check and contain the bounded tables.
    let ro = LogsDb::open_read_only(&backup).unwrap();
    assert!(ro.integrity_check_ok().unwrap());
    assert!(ro.is_read_only());
    assert_eq!(ro.count_dns().unwrap(), 500);
    assert_eq!(ro.count_flow().unwrap(), 300);
    drop(ro);
    let conn = Connection::open(&backup).unwrap();
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
}

#[test]
fn corrupt_db_sidecar_quarantine_and_read_only_immutability() {
    let td = TempDir::new("corrupt");
    let path = td.path().join("logs.db");
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    let shm = PathBuf::from(format!("{}-shm", path.display()));
    fs::write(&path, b"not a sqlite database").unwrap();
    fs::write(&wal, b"corrupt-wal").unwrap();
    fs::write(&shm, b"corrupt-shm").unwrap();

    let db = LogsDb::open_default(&path).unwrap();
    let backup = db.quarantined_backup().expect("quarantine backup").to_path_buf();
    let backup_name = backup.file_name().unwrap().to_string_lossy().into_owned();
    assert!(backup_name.starts_with("logs.db.corrupt."), "{backup_name}");
    assert_eq!(fs::read(&backup).unwrap(), b"not a sqlite database");
    assert_eq!(
        fs::read(PathBuf::from(format!("{}-wal", backup.display()))).unwrap(),
        b"corrupt-wal"
    );
    assert_eq!(
        fs::read(PathBuf::from(format!("{}-shm", backup.display()))).unwrap(),
        b"corrupt-shm"
    );
    assert!(db.quick_check_ok().unwrap());
    assert_eq!(db.count_dns().unwrap(), 0);
    drop(db);

    // Writable database for read-only immutability test.
    let path2 = td.path().join("ro.db");
    {
        let mut db = LogsDb::open_default(&path2).unwrap();
        db.insert_dns_batch(&[
            dns_row(100, "c1", "a.example", false),
            dns_row(200, "c2", "b.example", true),
        ])
        .unwrap();
        db.checkpoint_truncate().unwrap();
    }
    let snapshot_paths = [
        path2.clone(),
        PathBuf::from(format!("{}-wal", path2.display())),
        PathBuf::from(format!("{}-shm", path2.display())),
    ];
    let before: Vec<Option<Vec<u8>>> = snapshot_paths
        .iter()
        .map(|p| fs::read(p).ok())
        .collect();
    let mut ro = LogsDb::open_read_only(&path2).unwrap();
    assert!(ro.is_read_only());
    assert_eq!(ro.count_dns().unwrap(), 2);
    assert_eq!(ro.query_dns(&DnsQuery::default()).unwrap().len(), 2);
    assert!(ro.insert_dns(&dns_row(300, "c", "x", false)).unwrap_err().is_read_only());
    assert!(ro.prune_and_vacuum().unwrap_err().is_read_only());
    assert!(ro.backup_into(&td.path().join("should-not.db")).unwrap_err().is_read_only());
    drop(ro);
    let after: Vec<Option<Vec<u8>>> = snapshot_paths
        .iter()
        .map(|p| fs::read(p).ok())
        .collect();
    assert_eq!(before, after, "read-only open/query must not modify DB files");

    // Corrupt read-only open must fail without quarantining or modifying file.
    let bad = td.path().join("bad_ro.db");
    fs::write(&bad, b"garbage read only").unwrap();
    let err = LogsDb::open_read_only(&bad).err();
    assert!(err.is_some());
    assert_eq!(fs::read(&bad).unwrap(), b"garbage read only");
    let backups: Vec<_> = fs::read_dir(td.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".corrupt.") && !n.ends_with("-wal") && !n.ends_with("-shm"))
        .collect();
    // Only the first intentional corrupt test created a quarantine backup.
    assert_eq!(backups.len(), 1);
}

#[test]
fn read_only_with_uncheckpointed_wal_uses_mode_ro_and_reads() {
    let td = TempDir::new("ro_wal");
    let path = td.path().join("logs.db");
    let mut db = LogsDb::open_default(&path).unwrap();
    db.insert_dns_batch(&[
        dns_row(10, "c", "a.example", false),
        dns_row(20, "c", "b.example", true),
    ])
    .unwrap();
    // Do not checkpoint: WAL contains the committed rows while writer stays open.
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    assert!(fs::metadata(&wal).map(|m| m.len() > 0).unwrap_or(false));
    let ro = LogsDb::open_read_only(&path).unwrap();
    assert!(ro.quick_check_ok().unwrap());
    assert_eq!(ro.count_dns().unwrap(), 2);
    let rows = ro.query_dns(&DnsQuery::default()).unwrap();
    assert_eq!(rows.iter().map(|r| r.ts).collect::<Vec<_>>(), vec![20, 10]);
    drop(ro);
    db.checkpoint_truncate().unwrap();
}

#[test]
fn compressed_timeslice_blob_roundtrip_list_prune_and_bomb_rejection() {
    let td = TempDir::new("blobs");
    let path = td.path().join("logs.db");
    let mut store =
        BlobStore::open_with_config(BlobStoreConfig::new(&path).with_max_raw_bytes(64 * 1024))
            .unwrap();
    let raw1 = vec![b'A'; 4096];
    let raw2 = br#"{"slices":[1,2,3],"note":"daily timeslice"}"#.to_vec();
    let raw3 = b"third day".to_vec();
    let put1 = store.put("2026-01-01", &raw1, 100).unwrap();
    assert_eq!(put1.codec, "gzip");
    assert_eq!(put1.raw_bytes, 4096);
    assert!(put1.compressed_bytes < put1.raw_bytes, "gzip must actually compress");
    store.put("2026-01-02", &raw2, 200).unwrap();
    store.put("2026-01-03", &raw3, 300).unwrap();
    assert_eq!(store.get("2026-01-01").unwrap().unwrap(), raw1);
    assert_eq!(store.get("2026-01-02").unwrap().unwrap(), raw2);
    assert_eq!(store.get("2026-01-03").unwrap().unwrap(), raw3);
    assert!(store.get("2026-01-04").unwrap().is_none());

    let list = store.list().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(
        list.iter().map(|m| m.day_key.as_str()).collect::<Vec<_>>(),
        vec!["2026-01-01", "2026-01-02", "2026-01-03"]
    );
    assert!(list.iter().all(|m| m.codec == "gzip" && m.compressed_bytes > 0));

    // Update existing day replaces payload.
    store.put("2026-01-02", b"updated", 250).unwrap();
    assert_eq!(store.get("2026-01-02").unwrap().unwrap(), b"updated");

    // Day pruning deletes strictly older day keys.
    assert_eq!(store.prune_before("2026-01-03").unwrap(), 2);
    let list = store.list().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].day_key, "2026-01-03");
    assert_eq!(store.count().unwrap(), 1);
    assert!(store.quick_check_ok().unwrap());

    // Raw size cap on put.
    let mut small =
        BlobStore::open_with_config(BlobStoreConfig::new(td.path().join("bomb.db")).with_max_raw_bytes(128))
            .unwrap();
    let err = small.put("2026-02-01", &[0u8; 129], 1).unwrap_err();
    assert!(err.is_blob_too_large());

    // Decompression bomb row: metadata claims 10 bytes but gzip expands to 4096 > 128.
    let bomb_blob = GzipCodec.compress(&vec![0u8; 4096]).unwrap();
    let conn = Connection::open(td.path().join("bomb.db")).unwrap();
    conn.execute(
        "INSERT INTO timeslice_blobs(day_key, codec, raw_bytes, blob, updated_ts) VALUES(?1, ?2, ?3, ?4, ?5)",
        rusqlite::params!["2026-02-02", "gzip", 10i64, bomb_blob, 2i64],
    )
    .unwrap();
    drop(conn);
    let err = small.get("2026-02-02").unwrap_err();
    assert!(err.is_blob_too_large(), "decompression bomb must be rejected: {err}");
}

#[test]
fn blob_store_read_only_and_corrupt_quarantine() {
    let td = TempDir::new("blob_ro");
    let path = td.path().join("logs.db");
    {
        let mut store = BlobStore::open(&path).unwrap();
        store.put("2026-03-01", b"payload", 1).unwrap();
    }
    let mut ro = BlobStore::open_read_only(&path).unwrap();
    assert!(ro.is_read_only());
    assert_eq!(ro.get("2026-03-01").unwrap().unwrap(), b"payload");
    assert_eq!(ro.list().unwrap().len(), 1);
    assert!(ro.put("2026-03-02", b"x", 2).unwrap_err().is_read_only());
    assert!(ro.prune_before("2026-03-02").unwrap_err().is_read_only());
    drop(ro);

    let corrupt = td.path().join("corrupt_blob.db");
    fs::write(&corrupt, b"garbage").unwrap();
    fs::write(PathBuf::from(format!("{}-wal", corrupt.display())), b"wal").unwrap();
    let store = BlobStore::open(&corrupt).unwrap();
    assert!(store.quarantined_backup().is_some());
    assert!(store.quick_check_ok().unwrap());
    assert!(LogsError::ReadOnly.to_string().contains("read-only"));
}
