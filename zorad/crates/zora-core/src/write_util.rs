//! Shared atomic persistence, SSRF/path-traversal guards, bounded tmpfs audit log,
//! and bounded HTTP/subprocess helpers for Milestone 3 write RPCs.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Map, Value};
use tokio::process::Command;
use tokio::time::{timeout, Duration};

use crate::state::{now_unix_secs, read_string_bounded};

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

const EVLOG_MAX_BYTES: u64 = 512 * 1024;
const MAX_JSON_RW_BYTES: usize = 8 * 1024 * 1024;

/// Atomically write UTF-8 text (`\r\n` normalized to `\n`) with `sync_all()` + explicit POSIX
/// permissions (`mode`, e.g. `0o644` for dnsmasq-readable files or `0o600` for secrets) + rename.
pub fn write_text_atomic(path: &Path, content: &str, mode: u32) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create dir '{}': {e}", parent.display()))?;

    let normalized = if content.contains('\r') {
        content.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        content.to_string()
    };

    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("zora");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    let write_res = (|| -> Result<(), String> {
        let mut f = File::create(&tmp_path)
            .map_err(|e| format!("create temp '{}' failed: {e}", tmp_path.display()))?;
        f.write_all(normalized.as_bytes())
            .map_err(|e| format!("write temp '{}' failed: {e}", tmp_path.display()))?;
        f.sync_all()
            .map_err(|e| format!("fsync temp '{}' failed: {e}", tmp_path.display()))?;
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(mode))
            .map_err(|e| format!("chmod temp '{}' failed: {e}", tmp_path.display()))?;
        fs::rename(&tmp_path, path)
            .map_err(|e| format!("rename '{}' -> '{}' failed: {e}", tmp_path.display(), path.display()))?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

/// Atomically serialize `val` as compact JSON + trailing newline (`\n`) with `mode`.
pub fn write_json_atomic(path: &Path, val: &Value, mode: u32) -> Result<(), String> {
    let mut s = serde_json::to_string(val).map_err(|e| format!("json serialize failed: {e}"))?;
    s.push('\n');
    write_text_atomic(path, &s, mode)
}

/// Atomically write raw binary bytes (e.g. `.xdb`, wallpaper image) with `sync_all` + `chmod` + rename.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create dir '{}': {e}", parent.display()))?;

    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("zora");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    let write_res = (|| -> Result<(), String> {
        let mut f = File::create(&tmp_path)
            .map_err(|e| format!("create temp '{}' failed: {e}", tmp_path.display()))?;
        f.write_all(bytes)
            .map_err(|e| format!("write temp '{}' failed: {e}", tmp_path.display()))?;
        f.sync_all()
            .map_err(|e| format!("fsync temp '{}' failed: {e}", tmp_path.display()))?;
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(mode))
            .map_err(|e| format!("chmod temp '{}' failed: {e}", tmp_path.display()))?;
        fs::rename(&tmp_path, path)
            .map_err(|e| format!("rename '{}' -> '{}' failed: {e}", tmp_path.display(), path.display()))?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

/// Fresh uncached read of a JSON object file for safe read-modify-write mutations.
pub fn read_json_object_fresh(path: &Path) -> Map<String, Value> {
    let Some(raw) = read_string_bounded(path, MAX_JSON_RW_BYTES) else {
        return Map::new();
    };
    match serde_json::from_str::<Value>(&raw) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// Fresh uncached read of any JSON value file (returns `None` if missing or invalid).
pub fn read_json_value_fresh(path: &Path) -> Option<Value> {
    let raw = read_string_bounded(path, MAX_JSON_RW_BYTES)?;
    serde_json::from_str::<Value>(&raw).ok()
}

fn is_forbidden_ssrf_v4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 0
        || a == 10
        || a == 127
        || a >= 224
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 100 && (64..=127).contains(&b))
}

fn is_forbidden_ssrf_v6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return true;
    }
    let seg0 = ip.segments()[0];
    // fc00::/7 (ULA) or fe80::/10 (link-local)
    (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
        || ip.to_ipv4_mapped().map(is_forbidden_ssrf_v4).unwrap_or(false)
}

/// Validate external HTTP/HTTPS URL with strict SSRF protection matching v3 `feeds.lua`/`geoip.lua`.
pub fn validate_external_url(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 2048 {
        return Err("URL must be 1..2048 bytes".to_string());
    }
    if s.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err("URL contains invalid control or whitespace characters".to_string());
    }
    let rest = if let Some(r) = s.strip_prefix("https://") {
        r
    } else if let Some(r) = s.strip_prefix("http://") {
        r
    } else {
        return Err("URL must start with http:// or https://".to_string());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("URL authority is empty or contains userinfo".to_string());
    }
    let host_raw = if let Some(after_open) = authority.strip_prefix('[') {
        after_open
            .split(']')
            .next()
            .ok_or_else(|| "malformed IPv6 URL host".to_string())?
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let host = host_raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return Err("URL host is empty".to_string());
    }
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".internal")
    {
        return Err(format!("forbidden local/private host: {host}"));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        let forbidden = match ip {
            IpAddr::V4(v4) => is_forbidden_ssrf_v4(v4),
            IpAddr::V6(v6) => is_forbidden_ssrf_v6(v6),
        };
        if forbidden {
            return Err(format!("forbidden private/loopback IP URL: {host}"));
        }
    }
    // Also reject decimal/hex/octal single-integer IPv4 obfuscations like http://2130706433/
    if host.chars().all(|c| c.is_ascii_digit())
        || host.starts_with("0x")
        || host.starts_with("0X")
    {
        return Err(format!("forbidden numeric IP host: {host}"));
    }
    Ok(s.to_string())
}

/// Resolve a single filename strictly inside `base_dir`, rejecting path traversal (`..`, `/`, `\`).
pub fn resolve_safe_child_path(base_dir: &Path, name: &str) -> Result<PathBuf, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 255 {
        return Err("invalid filename length".to_string());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return Err("filename must not contain path separators".to_string());
    }
    let p = Path::new(trimmed);
    let mut comps = p.components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(c)), None) => {
            let candidate = base_dir.join(c);
            Ok(candidate)
        }
        _ => Err("invalid relative filename".to_string()),
    }
}

/// Append a single structured line to `/tmp/zora-events.log` (`0600`), rotating/trimming when
/// file size exceeds 512 KiB so tmpfs never grows unbounded.
pub fn append_evlog(tmp_dir: &Path, level: &str, source: &str, msg: &str) {
    let path = tmp_dir.join("zora-events.log");
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > EVLOG_MAX_BYTES {
            let _ = fs::remove_file(&path);
        }
    }
    let clean_msg = msg.replace(['\r', '\n', '\t'], " ");
    let line = json!({
        "ts": now_unix_secs(),
        "level": level,
        "source": source,
        "msg": clean_msg,
    })
    .to_string();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
}

/// Execute an external command with strict timeout; returns `(exit_code, stdout, stderr)`.
pub async fn run_cmd_bounded(
    prog: &str,
    args: &[&str],
    timeout_secs: u64,
) -> Result<(i32, String, String), String> {
    let fut = Command::new(prog).args(args).output();
    match timeout(Duration::from_secs(timeout_secs.max(1)), fut).await {
        Ok(Ok(out)) => Ok((
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )),
        Ok(Err(e)) => Err(format!("exec '{prog}' failed: {e}")),
        Err(_) => Err(format!("exec '{prog}' timed out after {timeout_secs}s")),
    }
}

/// Bounded HTTP/HTTPS GET download using OpenWrt's system `curl` (validates SSRF URL first,
/// enforces `max_bytes` and `timeout_secs`, zero extra TLS C libs linked into `zorad`).
pub async fn http_download_to_file(
    url: &str,
    dest: &Path,
    max_bytes: u64,
    timeout_secs: u64,
) -> Result<u64, String> {
    let safe_url = validate_external_url(url)?;
    let max_s = max_bytes.to_string();
    let t_s = timeout_secs.max(2).to_string();
    let dest_s = dest.to_string_lossy().to_string();
    let (code, _out, err) = run_cmd_bounded(
        "curl",
        &[
            "-fsSL",
            "--proto",
            "=http,https",
            "--max-redirs",
            "5",
            "--connect-timeout",
            "10",
            "--max-time",
            &t_s,
            "--max-filesize",
            &max_s,
            "-o",
            &dest_s,
            &safe_url,
        ],
        timeout_secs.saturating_add(5),
    )
    .await?;
    if code != 0 {
        let _ = fs::remove_file(dest);
        return Err(format!("download failed (curl rc={code}): {}", err.trim()));
    }
    let size = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    if size > max_bytes {
        let _ = fs::remove_file(dest);
        return Err(format!("downloaded file {size} exceeds limit {max_bytes}"));
    }
    Ok(size)
}

/// Bounded HTTP/HTTPS POST JSON helper (for Bark / Telegram / Webhook alerts).
pub async fn http_post_json(
    url: &str,
    body: &Value,
    timeout_secs: u64,
) -> Result<(u16, String), String> {
    let safe_url = validate_external_url(url)?;
    let payload = serde_json::to_string(body).map_err(|e| format!("json encode failed: {e}"))?;
    let t_s = timeout_secs.max(2).to_string();
    let (code, out, err) = run_cmd_bounded(
        "curl",
        &[
            "-sS",
            "--proto",
            "=http,https",
            "--max-redirs",
            "3",
            "--connect-timeout",
            "8",
            "--max-time",
            &t_s,
            "-H",
            "Content-Type: application/json",
            "-X",
            "POST",
            "-d",
            &payload,
            "-w",
            "\n%{http_code}",
            &safe_url,
        ],
        timeout_secs.saturating_add(5),
    )
    .await?;
    if code != 0 {
        return Err(format!("HTTP POST failed (curl rc={code}): {}", err.trim()));
    }
    let (resp_body, status_str) = match out.rsplit_once('\n') {
        Some((b, s)) => (b.to_string(), s.trim()),
        None => (String::new(), out.trim()),
    };
    let status = status_str.parse::<u16>().unwrap_or(0);
    Ok((status, resp_body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_external_url_ssrf_blocks_private_and_local() {
        assert!(validate_external_url("https://raw.githubusercontent.com/a/b.txt").is_ok());
        assert!(validate_external_url("http://example.com:8080/list.txt").is_ok());
        for bad in [
            "",
            "file:///etc/passwd",
            "ftp://example.com/a",
            "http://127.0.0.1/a",
            "http://localhost/a",
            "http://192.168.1.5:9530/api",
            "http://10.0.0.1/x",
            "http://172.16.0.1/x",
            "http://169.254.169.254/latest/meta-data",
            "http://[::1]/x",
            "http://[fe80::1]/x",
            "http://[fc00::1]/x",
            "http://2130706433/",
            "http://user:pass@example.com/",
            "https://router.lan/test",
            "https://example.com/a b",
        ] {
            assert!(
                validate_external_url(bad).is_err(),
                "expected SSRF rejection for '{bad}'"
            );
        }
    }

    #[test]
    fn test_resolve_safe_child_path_blocks_traversal() {
        let base = Path::new("/etc/zora/uploads");
        assert_eq!(
            resolve_safe_child_path(base, "my-feed.txt").unwrap(),
            PathBuf::from("/etc/zora/uploads/my-feed.txt")
        );
        for bad in ["", "..", ".", "../passwd", "a/b", "a\\b", "x\0y"] {
            assert!(resolve_safe_child_path(base, bad).is_err(), "must reject '{bad}'");
        }
    }

    #[test]
    fn test_atomic_json_and_text_roundtrip_normalizes_crlf() {
        let dir = std::env::temp_dir().join(format!("zora-write-util-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p_txt = dir.join("a.txt");
        write_text_atomic(&p_txt, "line1\r\nline2\r\n", 0o644).unwrap();
        let raw = fs::read_to_string(&p_txt).unwrap();
        assert_eq!(raw, "line1\nline2\n");
        let mode = fs::metadata(&p_txt).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o644);

        let p_json = dir.join("b.json");
        write_json_atomic(&p_json, &json!({"ok": true, "n": 42}), 0o600).unwrap();
        let mode_j = fs::metadata(&p_json).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode_j, 0o600);
        let read_back = read_json_object_fresh(&p_json);
        assert_eq!(read_back.get("n"), Some(&json!(42)));

        let _ = fs::remove_dir_all(&dir);
    }
}
