//! Hardened remote module catalog fetching, safe `.tar.gz` extraction,
//! `statvfs` free-space preflight, trusted Ed25519 keyring, and OpenWrt procd management.

use std::fs::{self, OpenOptions};
use std::io::{Cursor, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use zora_module::{
    is_safe_https_url, is_valid_module_id, sha256_hex, validate_catalog, CatalogIndex,
    Ed25519Verifier, ErrorCode, ModuleError, MAX_ARCHIVE_BYTES, MAX_CATALOG_BYTES,
    MAX_UNPACKED_BYTES, PACKAGE_MAX_FILES, PACKAGE_MAX_FILE_BYTES,
};

use crate::ustar::read_tar_gz_with_limits;
use crate::write_util::{write_json_atomic, write_text_atomic};

pub(crate) const OFFICIAL_MODULES_CATALOG_URL: &str =
    "https://github.com/rheatin/zora-modules/releases/latest/download/index.json";

/// Official Ed25519 public key for `rheatin/zora-modules` CI-signed releases.
pub(crate) const OFFICIAL_MODULES_PUBKEY_HEX: &str =
    "129768ad90d3dd27d9a506db8582173d838ccc80ad597949a817f017cc11698b";

const L2_SOCKET_REAL_DIR: &str = "/tmp/run/zora-modules";
const STATIC_UI_BASE_DIR: &str = "/www/luci-static/zora-modules";
const LUCI_MODULES_DIR: &str = "/www/luci-static/resources/zora/modules";
const MAX_LUCI_JS_BYTES: u64 = 256 * 1024;
const INIT_DIR: &str = "/etc/init.d";

static STAGE_NONCE: AtomicU64 = AtomicU64::new(1);

/// Load all trusted Ed25519 verifiers:
/// 1. `<state_dir>/module-pubkey.hex` (admin override / custom single key)
/// 2. `<state_dir>/module-trusted-keys/*.hex` (additional community / self-hosted keys)
/// 3. Embedded official `rheatin/zora-modules` public key
pub(crate) fn load_trusted_verifiers(state_dir: &Path) -> Vec<Ed25519Verifier> {
    let mut out = Vec::new();
    let mut push_hex = |raw: &str| {
        if let Ok(v) = Ed25519Verifier::from_hex(raw.trim()) {
            out.push(v);
        }
    };
    if let Ok(raw) = fs::read_to_string(state_dir.join("module-pubkey.hex")) {
        push_hex(&raw);
    }
    let key_dir = state_dir.join("module-trusted-keys");
    if let Ok(entries) = fs::read_dir(&key_dir) {
        for ent in entries.flatten() {
            let p = ent.path();
            if p.extension().and_then(|s| s.to_str()) == Some("hex") {
                if let Ok(raw) = fs::read_to_string(&p) {
                    push_hex(&raw);
                }
            }
        }
    }
    push_hex(OFFICIAL_MODULES_PUBKEY_HEX);
    out
}

pub(crate) fn read_catalog_url(state_dir: &Path) -> String {
    let path = state_dir.join("module_catalog.json");
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(url) = val.get("url").and_then(serde_json::Value::as_str) {
                if is_safe_https_url(url) {
                    return url.trim().to_string();
                }
            }
        }
    }
    OFFICIAL_MODULES_CATALOG_URL.to_string()
}

pub(crate) fn save_catalog_url(state_dir: &Path, url: &str) -> Result<String, ModuleError> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        let _ = fs::remove_file(state_dir.join("module_catalog.json"));
        return Ok(OFFICIAL_MODULES_CATALOG_URL.to_string());
    }
    if !is_safe_https_url(trimmed) {
        return Err(ModuleError::einval(
            "catalog url must be a valid https:// URL",
        ));
    }
    write_json_atomic(
        &state_dir.join("module_catalog.json"),
        &json!({ "url": trimmed }),
        0o644,
    )
    .map_err(|e| ModuleError::eio(format!("persist module_catalog.json: {e}")))?;
    Ok(trimmed.to_string())
}

/// Fetch HTTPS bytes via system `curl --proto =https` (zero TLS crate bloat).
pub(crate) fn fetch_https_bytes(
    url: &str,
    max_bytes: usize,
    timeout_secs: u64,
) -> Result<Vec<u8>, ModuleError> {
    if !is_safe_https_url(url) {
        return Err(ModuleError::einval("only valid https:// URLs are allowed"));
    }
    let output = Command::new("curl")
        .args([
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "-fsSL",
            "--max-redirs",
            "5",
            "--connect-timeout",
            "8",
            "--max-time",
            &timeout_secs.clamp(3, 120).to_string(),
            "--max-filesize",
            &max_bytes.to_string(),
            "--",
            url,
        ])
        .output()
        .map_err(|e| ModuleError::eio(format!("spawn curl failed: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        return Err(ModuleError::eio(if msg.is_empty() {
            format!("HTTPS download failed (exit {})", output.status)
        } else {
            format!("HTTPS download failed: {msg}")
        }));
    }
    if output.stdout.len() > max_bytes {
        return Err(ModuleError::einval(format!(
            "downloaded payload exceeds limit ({} > {max_bytes} bytes)",
            output.stdout.len()
        )));
    }
    Ok(output.stdout)
}

/// Download, parse, validate, and verify a remote `CatalogIndex` (`index.json`).
/// Returns `(index, signature_verified)`.
pub(crate) fn fetch_and_verify_catalog(
    url: &str,
    verifiers: &[Ed25519Verifier],
    allow_unsigned: bool,
) -> Result<(CatalogIndex, bool), ModuleError> {
    let bytes = fetch_https_bytes(url, MAX_CATALOG_BYTES, 20)?;
    parse_and_verify_catalog(&bytes, verifiers, allow_unsigned)
}

pub(crate) fn parse_and_verify_catalog(
    bytes: &[u8],
    verifiers: &[Ed25519Verifier],
    allow_unsigned: bool,
) -> Result<(CatalogIndex, bool), ModuleError> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err(ModuleError::einval("catalog exceeds 1 MiB limit"));
    }
    let index: CatalogIndex = serde_json::from_slice(bytes)
        .map_err(|e| ModuleError::einval(format!("invalid catalog JSON: {e}")))?;
    validate_catalog(&index)?;
    let verified = match index.signature.as_deref() {
        Some(_) => {
            if verifiers.is_empty() {
                return Err(ModuleError::esignature(
                    "catalog is signed but no trusted public key is configured",
                ));
            }
            let ok = verifiers.iter().any(|v| index.verify_signature(v).is_ok());
            if !ok {
                return Err(ModuleError::esignature(
                    "catalog Ed25519 signature verification failed",
                ));
            }
            true
        }
        None if allow_unsigned => false,
        None => {
            return Err(ModuleError::esignature(
                "catalog index is unsigned (fail-closed)",
            ));
        }
    };
    Ok((index, verified))
}

/// Check available disk space on the filesystem containing `path` (best-effort ancestor lookup).
pub(crate) fn check_free_space(path: &Path, required_bytes: u64) -> Result<(), ModuleError> {
    let mut probe = path;
    while !probe.exists() {
        match probe.parent() {
            Some(p) if p != probe => probe = p,
            _ => return Ok(()),
        }
    }
    let c_path = std::ffi::CString::new(probe.to_string_lossy().as_bytes())
        .map_err(|_| ModuleError::einval("invalid path for statvfs"))?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return Ok(());
    }
    #[allow(clippy::unnecessary_cast)]
    let avail = (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64);
    if avail < required_bytes {
        return Err(ModuleError::new(
            ErrorCode::Eio,
            format!(
                "insufficient free space at {}: need {} MiB, have {} MiB",
                probe.display(),
                required_bytes / (1024 * 1024),
                avail / (1024 * 1024)
            ),
        ));
    }
    Ok(())
}

/// Create a unique private staging directory under `base` (auto-cleaned by caller).
pub(crate) fn create_stage_dir(base: &Path, id: &str) -> Result<PathBuf, ModuleError> {
    let nonce = STAGE_NONCE.fetch_add(1, Ordering::Relaxed);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = base.join(format!("zora-mod-stage-{id}-{}-{ts}-{nonce}", std::process::id()));
    fs::create_dir_all(&dir)
        .map_err(|e| ModuleError::from_io("create module stage dir", e))?;
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    Ok(dir)
}

/// Verify `archive_bytes` SHA-256 and extract safely into `stage_dir` using `ustar`.
pub(crate) fn verify_and_extract_archive(
    archive_bytes: &[u8],
    expected_archive_sha256: &str,
    stage_dir: &Path,
) -> Result<usize, ModuleError> {
    if archive_bytes.is_empty() || archive_bytes.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(ModuleError::einval("archive size out of bounds"));
    }
    let got_sha = sha256_hex(archive_bytes);
    if !expected_archive_sha256.is_empty()
        && !got_sha.eq_ignore_ascii_case(expected_archive_sha256)
    {
        return Err(ModuleError::new(
            ErrorCode::Einval,
            format!(
                "archive sha256 mismatch (expected {expected_archive_sha256}, got {got_sha})"
            ),
        ));
    }
    let entries = read_tar_gz_with_limits(
        Cursor::new(archive_bytes),
        PACKAGE_MAX_FILES,
        PACKAGE_MAX_FILE_BYTES as usize,
        MAX_UNPACKED_BYTES as usize,
    )
    .map_err(ModuleError::einval)?;
    if entries.is_empty() {
        return Err(ModuleError::einval("module archive is empty"));
    }
    let mut written = 0usize;
    for entry in entries {
        let dest = stage_dir.join(&entry.path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| ModuleError::from_io("create extracted parent dir", e))?;
        }
        let is_exec = (entry.mode & 0o111) != 0 || entry.path.starts_with("bin/");
        let mode = if is_exec { 0o755 } else { 0o644 };
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(mode)
            .open(&dest)
            .map_err(|e| ModuleError::from_io("create extracted file", e))?;
        f.write_all(&entry.data)
            .map_err(|e| ModuleError::from_io("write extracted file", e))?;
        let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(mode));
        written += 1;
    }
    Ok(written)
}

/// Derive a safe OpenWrt procd init script name: `zora-mod-<id>`.
pub(crate) fn procd_service_name(id: &str) -> String {
    format!("zora-mod-{}", id.replace('.', "-"))
}

/// Render standardized hardened procd init script for an installed L2 module.
pub(crate) fn render_procd_init_script(id: &str, state_dir: &Path, binary_rel: &str) -> String {
    let mod_root = state_dir.join("modules").join(id);
    let bin_path = mod_root.join(binary_rel);
    let data_dir = mod_root.join("data");
    let sock_path = format!("{L2_SOCKET_REAL_DIR}/{id}.sock");
    format!(
        "#!/bin/sh /etc/rc.common\n\
         START=96\n\
         USE_PROCD=1\n\
         \n\
         start_service() {{\n\
         \tmkdir -p {L2_SOCKET_REAL_DIR} \"{data}\"\n\
         \tchmod 700 {L2_SOCKET_REAL_DIR} \"{data}\"\n\
         \tprocd_open_instance\n\
         \tprocd_set_param command \"{bin}\" \\\n\
         \t\t--socket \"{sock}\" \\\n\
         \t\t--data-dir \"{data}\"\n\
         \tprocd_set_param nice 5\n\
         \tprocd_set_param respawn 3600 5 5\n\
         \tprocd_set_param stdout 1\n\
         \tprocd_set_param stderr 1\n\
         \tprocd_close_instance\n\
         }}\n",
        data = data_dir.display(),
        bin = bin_path.display(),
        sock = sock_path,
    )
}

/// Find the primary executable under `<mod_dir>/bin/`.
pub(crate) fn detect_l2_binary_rel(mod_dir: &Path) -> Option<String> {
    let bin_dir = mod_dir.join("bin");
    let entries = fs::read_dir(&bin_dir).ok()?;
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                return Some(format!("bin/{name}"));
            }
        }
    }
    None
}

/// True only on OpenWrt hosts where `/etc/rc.common` exists.
pub(crate) fn is_openwrt_procd_host() -> bool {
    Path::new("/etc/rc.common").is_file() && Path::new(INIT_DIR).is_dir()
}

pub(crate) fn install_and_control_procd(
    id: &str,
    state_dir: &Path,
    op: &str,
) -> Result<(), ModuleError> {
    if !is_valid_module_id(id) {
        return Err(ModuleError::einval("invalid module id"));
    }
    if !is_openwrt_procd_host() {
        return Ok(());
    }
    let init_path = PathBuf::from(INIT_DIR).join(procd_service_name(id));
    match op {
        "install_and_start" => {
            let mod_dir = state_dir.join("modules").join(id);
            if let Some(bin_rel) = detect_l2_binary_rel(&mod_dir) {
                let script = render_procd_init_script(id, state_dir, &bin_rel);
                write_text_atomic(&init_path, &script, 0o755)
                    .map_err(|e| ModuleError::eio(format!("write procd script: {e}")))?;
                let _ = Command::new(&init_path).arg("enable").status();
                let _ = Command::new(&init_path).arg("restart").status();
            }
        }
        "start" | "restart" | "stop" | "enable" | "disable" => {
            if init_path.is_file() {
                let _ = Command::new(&init_path).arg(op).status();
            }
        }
        "remove" if init_path.is_file() => {
            let _ = Command::new(&init_path).arg("stop").status();
            let _ = Command::new(&init_path).arg("disable").status();
            let _ = fs::remove_file(&init_path);
        }
        _ => {}
    }
    Ok(())
}

/// Validate a flat LuCI JS module filename (`<name>.js`, lowercase/digit/underscore).
pub(crate) fn is_valid_luci_js_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".js") else {
        return false;
    };
    !stem.is_empty()
        && stem.len() <= 48
        && stem
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Detect the first valid `luci/<stem>.js` bundled inside an installed module directory.
/// Returns its LuCI `L.require` path (`zora.modules.<stem>`).
pub(crate) fn detect_luci_module_name(mod_dir: &Path) -> Option<String> {
    let luci_dir = mod_dir.join("luci");
    let rd = fs::read_dir(&luci_dir).ok()?;
    let mut names: Vec<String> = rd
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_valid_luci_js_name(n))
        .collect();
    names.sort();
    let first = names.into_iter().next()?;
    let path = luci_dir.join(&first);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_LUCI_JS_BYTES {
        return None;
    }
    let stem = first.strip_suffix(".js")?;
    Some(format!("zora.modules.{stem}"))
}

/// Atomically copy verified `luci/<name>.js` assets from `mod_dir/luci/` into `luci_root` (`0644`).
/// Rejects symlinks, subdirectories, invalid filenames, and files > 256 KiB.
pub(crate) fn sync_luci_assets_to(
    mod_dir: &Path,
    luci_root: &Path,
) -> Result<Vec<String>, ModuleError> {
    let luci_dir = mod_dir.join("luci");
    if !luci_dir.is_dir() {
        return Ok(Vec::new());
    }
    let rd = fs::read_dir(&luci_dir)
        .map_err(|e| ModuleError::from_io("read module luci dir", e))?;
    let mut files = Vec::new();
    for ent in rd.flatten() {
        let name = ent
            .file_name()
            .into_string()
            .map_err(|_| ModuleError::einval("non-UTF8 filename in luci/"))?;
        if !is_valid_luci_js_name(&name) {
            return Err(ModuleError::einval(format!(
                "invalid luci asset filename '{name}'"
            )));
        }
        let src = ent.path();
        let meta = fs::symlink_metadata(&src)
            .map_err(|e| ModuleError::from_io("stat luci asset", e))?;
        if !meta.file_type().is_file() {
            return Err(ModuleError::einval(format!(
                "luci asset '{name}' must be a regular file"
            )));
        }
        if meta.len() > MAX_LUCI_JS_BYTES {
            return Err(ModuleError::einval(format!(
                "luci asset '{name}' exceeds {MAX_LUCI_JS_BYTES} bytes"
            )));
        }
        let bytes = fs::read(&src).map_err(|e| ModuleError::from_io("read luci asset", e))?;
        files.push((name, bytes));
    }
    if files.is_empty() {
        return Ok(Vec::new());
    }
    fs::create_dir_all(luci_root)
        .map_err(|e| ModuleError::from_io("create luci modules dir", e))?;
    let _ = fs::set_permissions(luci_root, fs::Permissions::from_mode(0o755));
    let mut installed = Vec::with_capacity(files.len());
    for (name, bytes) in files {
        let dst = luci_root.join(&name);
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| ModuleError::einval(format!("luci asset '{name}' must be valid UTF-8")))?;
        write_text_atomic(&dst, text, 0o644)
            .map_err(|e| ModuleError::eio(format!("write luci asset '{name}': {e}")))?;
        installed.push(name);
    }
    Ok(installed)
}

pub(crate) fn sync_luci_assets(mod_dir: &Path) -> Result<Vec<String>, ModuleError> {
    if !is_openwrt_procd_host() {
        return Ok(Vec::new());
    }
    sync_luci_assets_to(mod_dir, Path::new(LUCI_MODULES_DIR))
}

/// Remove only the exact `luci/<name>.js` files belonging to `mod_dir` from `luci_root`.
pub(crate) fn remove_luci_assets_from(mod_dir: &Path, luci_root: &Path) {
    let luci_dir = mod_dir.join("luci");
    let Ok(rd) = fs::read_dir(&luci_dir) else {
        return;
    };
    for ent in rd.flatten() {
        let Ok(name) = ent.file_name().into_string() else {
            continue;
        };
        if !is_valid_luci_js_name(&name) {
            continue;
        }
        let target = luci_root.join(name);
        if target.is_file() {
            let _ = fs::remove_file(&target);
        }
    }
}

pub(crate) fn remove_luci_assets(mod_dir: &Path) {
    if is_openwrt_procd_host() {
        remove_luci_assets_from(mod_dir, Path::new(LUCI_MODULES_DIR));
    }
}

/// Remove installed module payload while preserving `data/` unless `purge_data` is true.
pub(crate) fn uninstall_module_files(
    state_dir: &Path,
    id: &str,
    purge_data: bool,
) -> Result<(), ModuleError> {
    if !is_valid_module_id(id) {
        return Err(ModuleError::einval("invalid module id"));
    }
    let _ = install_and_control_procd(id, state_dir, "remove");
    let manifest_d = state_dir.join("modules.d").join(format!("{id}.json"));
    if manifest_d.exists() {
        fs::remove_file(&manifest_d)
            .map_err(|e| ModuleError::from_io("remove modules.d manifest", e))?;
    }
    let mod_dir = state_dir.join("modules").join(id);
    remove_luci_assets(&mod_dir);
    if mod_dir.exists() {
        if purge_data {
            fs::remove_dir_all(&mod_dir)
                .map_err(|e| ModuleError::from_io("purge module dir", e))?;
        } else {
            for sub in ["bin", "ui", "luci", "fixtures"] {
                let p = mod_dir.join(sub);
                if p.exists() {
                    let _ = fs::remove_dir_all(&p);
                }
            }
            let mf = mod_dir.join("manifest.json");
            if mf.exists() {
                let _ = fs::remove_file(&mf);
            }
        }
    }
    let prev_dir = state_dir.join("modules").join(".prev").join(id);
    if prev_dir.exists() {
        let _ = fs::remove_dir_all(&prev_dir);
    }
    let ui_dir = PathBuf::from(STATIC_UI_BASE_DIR).join(id);
    if ui_dir.exists() {
        let _ = fs::remove_dir_all(&ui_dir);
    }
    Ok(())
}

/// Returns `true` if a previous version exists in `<state_dir>/modules/.prev/<id>`.
pub(crate) fn has_prev_version(state_dir: &Path, id: &str) -> bool {
    is_valid_module_id(id) && state_dir.join("modules").join(".prev").join(id).is_dir()
}

/// Current host arch mapped to catalog artifact keys (`x86_64` / `aarch64`).
pub(crate) const fn host_arch() -> &'static str {
    std::env::consts::ARCH
}
