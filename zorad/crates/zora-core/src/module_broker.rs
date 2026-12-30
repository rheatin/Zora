//! Fixed `zora-module` broker hosting built-in L1 modules (e.g. `zora.autodirect`)
//! and supervised L2 UDS modules loaded from `<state_dir>/modules.d/*.json`.
//!
//! Enforces manifest read/write ACL inside `zorad` via `zora_module::broker::{authorize_read,
//! authorize_write, authorize_admin}`, fail-closed Ed25519 signature policy on L2 manifests,
//! and `SO_PEERCRED` verification on Linux UDS connections.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tracing::warn;
use zora_module::broker::{authorize_admin, authorize_read, authorize_write};
use zora_module::uds::{
    exchange_with_manifest_timeout, peer_credentials_supported, verify_peer_credentials,
    WireRequest, WireResponse,
};
use zora_module::{
    compare_semver, is_safe_action, is_valid_module_id, is_zorad_compatible, validate_manifest,
    CatalogIndex, Ed25519Verifier, ErrorCode, ModuleContext, ModuleError, ModuleKind,
    ModuleLimits, ModuleManifest, MonotonicClock, PackageInstaller, Supervisor, Verifier,
    ZoraModule,
};

use crate::autodirect_l1::AutoDirectModule;
use crate::module_download::{
    check_free_space, create_stage_dir, detect_luci_module_name, fetch_and_verify_catalog,
    fetch_https_bytes, has_prev_version, host_arch, install_and_control_procd,
    load_trusted_verifiers, read_catalog_url, remove_luci_assets, save_catalog_url,
    sync_luci_assets, uninstall_module_files, verify_and_extract_archive,
};
use crate::write_util::{write_json_atomic, write_text_atomic};

const L2_SOCKET_DIR: &str = "/var/run/zora-modules";
const CATALOG_CACHE_TTL: Duration = Duration::from_secs(300);

/// Structured broker error carrying an HTTP-compatible status code (`400`/`403`/`404`/`500`).
#[derive(Debug, Clone)]
pub(crate) struct BrokerRpcError {
    pub status: u16,
    #[allow(dead_code)]
    pub code: &'static str,
    pub message: String,
}

impl BrokerRpcError {
    pub(crate) fn from_module_err(err: &ModuleError) -> Self {
        let status = match err.code {
            ErrorCode::Einval => 400,
            ErrorCode::Eacces | ErrorCode::Eperm | ErrorCode::Esignature => 403,
            ErrorCode::Enoent => 404,
            ErrorCode::Etimedout => 504,
            _ => 500,
        };
        Self {
            status,
            code: err.code.as_str(),
            message: err.message.clone(),
        }
    }

    pub(crate) fn bad_request(msg: impl Into<String>) -> Self {
        Self {
            status: 400,
            code: "EINVAL",
            message: msg.into(),
        }
    }

    pub(crate) fn forbidden(msg: impl Into<String>) -> Self {
        Self {
            status: 403,
            code: "EACCES",
            message: msg.into(),
        }
    }

    pub(crate) fn not_found(msg: impl Into<String>) -> Self {
        Self {
            status: 404,
            code: "ENOENT",
            message: msg.into(),
        }
    }
}

struct L2Entry {
    manifest: ModuleManifest,
    socket_path: PathBuf,
    supervisor: Supervisor,
    verified: bool,
}

struct CachedCatalog {
    fetched_at: Instant,
    url: String,
    index: CatalogIndex,
    verified: bool,
}

pub(crate) struct ModuleBroker {
    state_dir: PathBuf,
    modules_dir: PathBuf,
    l1: Mutex<BTreeMap<String, Box<dyn ZoraModule>>>,
    l2: Mutex<BTreeMap<String, L2Entry>>,
    disabled: Mutex<BTreeSet<String>>,
    catalog_cache: Mutex<Option<CachedCatalog>>,
    install_lock: tokio::sync::Mutex<()>,
    clock: MonotonicClock,
    read_only: bool,
}

impl ModuleBroker {
    pub(crate) fn new(state_dir: PathBuf, tmp_dir: PathBuf, read_only: bool) -> Self {
        let modules_dir = state_dir.join("modules.d");
        let disabled_set = load_disabled_modules(&state_dir);
        let mut l1_map: BTreeMap<String, Box<dyn ZoraModule>> = BTreeMap::new();
        let mut ad = AutoDirectModule::new(state_dir.clone(), tmp_dir);
        if !disabled_set.contains(ad.id()) {
            let ctx = ModuleContext::new(&state_dir, ad.id());
            let _ = ad.start(&ctx);
        }
        l1_map.insert(ad.id().to_string(), Box::new(ad));

        let broker = Self {
            state_dir,
            modules_dir,
            l1: Mutex::new(l1_map),
            l2: Mutex::new(BTreeMap::new()),
            disabled: Mutex::new(disabled_set),
            catalog_cache: Mutex::new(None),
            install_lock: tokio::sync::Mutex::new(()),
            clock: MonotonicClock::new(),
            read_only,
        };
        broker.reload_l2_manifests();
        broker
    }

    pub(crate) fn is_enabled(&self, id: &str) -> bool {
        !self
            .disabled
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(id)
    }

    fn save_disabled(&self, set: &BTreeSet<String>) -> Result<(), BrokerRpcError> {
        let arr: Vec<&str> = set.iter().map(String::as_str).collect();
        write_json_atomic(
            &self.state_dir.join("modules_disabled.json"),
            &json!(arr),
            0o644,
        )
        .map_err(|e| BrokerRpcError {
            status: 500,
            code: "EIO",
            message: format!("persist modules_disabled.json failed: {e}"),
        })
    }

    /// Resolve the confined `ui/` directory for a verified and enabled module.
    pub(crate) fn resolve_ui_root(&self, id: &str) -> Result<PathBuf, BrokerRpcError> {
        if !is_valid_module_id(id) {
            return Err(BrokerRpcError::bad_request(format!(
                "invalid module id '{id}'"
            )));
        }
        let verified = {
            let l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
            if l1.contains_key(id) {
                Some(true)
            } else {
                drop(l1);
                let l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
                l2.get(id).map(|e| e.verified)
            }
        };
        let Some(is_verified) = verified else {
            return Err(BrokerRpcError::not_found(format!("unknown module '{id}'")));
        };
        if !self.is_enabled(id) {
            return Err(BrokerRpcError::forbidden(format!(
                "module '{id}' is disabled"
            )));
        }
        if !is_verified {
            return Err(BrokerRpcError::forbidden(format!(
                "module '{id}' is unsigned or unverified"
            )));
        }
        let ui_dir = self.state_dir.join("modules").join(id).join("ui");
        if !ui_dir.is_dir() {
            return Err(BrokerRpcError::not_found(format!(
                "module '{id}' has no ui directory"
            )));
        }
        Ok(ui_dir)
    }

    /// Load validated L2 manifests from `<state_dir>/modules.d/*.json`.
    /// Graceful no-op when directory is absent or empty. Enforces fail-closed
    /// signature verification (rejecting unsigned L2 manifests unless a trusted
    /// verifier key is present or explicit `allow_unsigned` dev flag is set).
    /// Preserves existing `Supervisor` state across reloads and stops/unlinks removed sockets.
    pub(crate) fn reload_l2_manifests(&self) -> usize {
        let mut loaded = BTreeMap::new();
        if let Ok(entries) = fs::read_dir(&self.modules_dir) {
            let verifiers = load_trusted_verifiers(&self.state_dir);
            let allow_unsigned = self.state_dir.join("modules.d/.allow_unsigned").is_file();

            for ent in entries.flatten() {
                let path = ent.path();
                if path.extension().and_then(|s| s.to_str()) != Some("json") {
                    continue;
                }
                let Ok(raw) = fs::read(&path) else {
                    continue;
                };
                let manifest: ModuleManifest = match serde_json::from_slice(&raw) {
                    Ok(m) => m,
                    Err(e) => {
                        warn!(file = %path.display(), error = %e, "ignoring invalid L2 module manifest JSON");
                        continue;
                    }
                };
                if let Err(e) = validate_manifest(&manifest) {
                    warn!(id = %manifest.id, error = %e, "rejecting invalid L2 module manifest");
                    continue;
                }
                if manifest.kind != ModuleKind::L2 {
                    warn!(id = %manifest.id, "ignoring non-L2 manifest in modules.d");
                    continue;
                }
                let verified = match (manifest.signature.as_deref(), verifiers.is_empty()) {
                    (Some(_), false) => {
                        if verifiers.iter().any(|v| v.verify(&manifest).is_ok()) {
                            true
                        } else {
                            warn!(id = %manifest.id, "rejecting L2 manifest with invalid Ed25519 signature");
                            continue;
                        }
                    }
                    (Some(_), true) => {
                        warn!(id = %manifest.id, "rejecting signed L2 manifest without configured pubkey (fail-closed)");
                        continue;
                    }
                    (None, _) if allow_unsigned => false,
                    (None, _) => {
                        warn!(id = %manifest.id, "rejecting unsigned L2 manifest (fail-closed)");
                        continue;
                    }
                };
                let socket_path = PathBuf::from(format!("{L2_SOCKET_DIR}/{}.sock", manifest.id));
                loaded.insert(
                    manifest.id.clone(),
                    L2Entry {
                        manifest,
                        socket_path,
                        supervisor: Supervisor::default(),
                        verified,
                    },
                );
            }
        }

        let removed: Vec<(PathBuf, ModuleManifest)> = {
            let mut l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
            let mut prev = std::mem::take(&mut *l2);
            for (id, entry) in &mut loaded {
                if let Some(old) = prev.remove(id) {
                    entry.supervisor = old.supervisor;
                }
            }
            *l2 = loaded;
            prev.into_values()
                .map(|old| (old.socket_path, old.manifest))
                .collect()
        };

        // Best-effort stop and unlink sockets for removed L2 modules outside the mutex.
        for (sock, manifest) in removed {
            if sock.exists() {
                let _ = exchange_l2_blocking(&sock, &manifest, &WireRequest::Stop);
                unlink_if_socket(&sock);
            }
        }

        self.l2.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Gracefully stop all L1 modules and best-effort stop/unlink L2 module sockets on daemon exit.
    pub(crate) fn shutdown(&self) {
        {
            let mut l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
            for (id, m) in l1.iter_mut() {
                let ctx = ModuleContext::new(&self.state_dir, id);
                let _ = m.stop(&ctx);
            }
        }
        let targets: Vec<(PathBuf, ModuleManifest)> = {
            let l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
            l2.values()
                .map(|e| (e.socket_path.clone(), e.manifest.clone()))
                .collect()
        };
        for (sock, manifest) in targets {
            if sock.exists() {
                let _ = exchange_l2_blocking(&sock, &manifest, &WireRequest::Stop);
                unlink_if_socket(&sock);
            }
        }
    }

    /// Atomically sync `<state_dir>/modules/<id>/manifest.json` -> `<state_dir>/modules.d/<id>.json`.
    fn sync_installed_manifest(&self, id: &str) -> Result<(), BrokerRpcError> {
        let src = self.state_dir.join("modules").join(id).join("manifest.json");
        let raw = fs::read_to_string(&src).map_err(|e| BrokerRpcError {
            status: 500,
            code: "EIO",
            message: format!("read installed manifest {}: {e}", src.display()),
        })?;
        fs::create_dir_all(&self.modules_dir).map_err(|e| BrokerRpcError {
            status: 500,
            code: "EIO",
            message: format!("create modules.d dir failed: {e}"),
        })?;
        let dst = self.modules_dir.join(format!("{id}.json"));
        write_text_atomic(&dst, &raw, 0o644).map_err(|e| BrokerRpcError {
            status: 500,
            code: "EIO",
            message: format!("sync manifest to {}: {e}", dst.display()),
        })
    }

    /// `module_list` — list all registered L1 built-in and L2 supervised modules.
    pub(crate) fn list(&self) -> Value {
        let disabled = self
            .disabled
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut items = Vec::new();
        {
            let l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
            for m in l1.values() {
                let mf = m.manifest();
                let enabled = !disabled.contains(&mf.id);
                let (name, description) = manifest_display_meta(mf);
                items.push(json!({
                    "id": mf.id,
                    "name": name,
                    "description": description,
                    "version": mf.version,
                    "kind": mf.kind.as_str(),
                    "scope": mf.scope.as_str(),
                    "source": "builtin",
                    "min_zorad_version": mf.min_zorad_version,
                    "has_prev": false,
                    "state": if enabled { "running" } else { "disabled" },
                    "enabled": enabled,
                    "verified": true,
                    "limits": limits_to_json(&mf.limits),
                    "read_actions": mf.read_actions,
                    "write_actions": mf.write_actions,
                    "ui_entry": mf.ui_entry,
                }));
            }
        }
        {
            let l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
            for e in l2.values() {
                let enabled = !disabled.contains(&e.manifest.id);
                let state = if !enabled {
                    "disabled"
                } else if e.supervisor.is_tripped() {
                    "circuit_open"
                } else if e.socket_path.exists() {
                    "running"
                } else {
                    "stopped"
                };
                let (name, description) = manifest_display_meta(&e.manifest);
                items.push(json!({
                    "id": e.manifest.id,
                    "name": name,
                    "description": description,
                    "version": e.manifest.version,
                    "kind": e.manifest.kind.as_str(),
                    "scope": e.manifest.scope.as_str(),
                    "source": "installed",
                    "min_zorad_version": e.manifest.min_zorad_version,
                    "has_prev": has_prev_version(&self.state_dir, &e.manifest.id),
                    "state": state,
                    "enabled": enabled,
                    "verified": e.verified,
                    "limits": limits_to_json(&e.manifest.limits),
                    "read_actions": e.manifest.read_actions,
                    "write_actions": e.manifest.write_actions,
                    "ui_entry": e.manifest.ui_entry,
                    "ui_module": detect_luci_module_name(&self.state_dir.join("modules").join(&e.manifest.id)),
                }));
            }
        }
        json!({
            "success": true,
            "count": items.len(),
            "modules": items,
        })
    }

    /// `module_status` — inspect one module's health, manifest metadata, and supervisor state.
    pub(crate) async fn status(&self, id: &str) -> Result<Value, BrokerRpcError> {
        if !is_valid_module_id(id) {
            return Err(BrokerRpcError::bad_request(format!(
                "invalid module id '{id}'"
            )));
        }
        let enabled = self.is_enabled(id);
        {
            let mut l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(m) = l1.get_mut(id) {
                let mf = m.manifest().clone();
                let ctx = ModuleContext::new(&self.state_dir, &mf.id);
                let details = if enabled {
                    m.read("status", &json!({}), &ctx)
                        .unwrap_or_else(|_| json!({}))
                } else {
                    json!({})
                };
                let (name, description) = manifest_display_meta(&mf);
                return Ok(json!({
                    "success": true,
                    "id": mf.id,
                    "name": name,
                    "description": description,
                    "version": mf.version,
                    "kind": mf.kind.as_str(),
                    "scope": mf.scope.as_str(),
                    "source": "builtin",
                    "has_prev": false,
                    "state": if enabled { "running" } else { "disabled" },
                    "enabled": enabled,
                    "verified": true,
                    "limits": limits_to_json(&mf.limits),
                    "read_actions": mf.read_actions,
                    "write_actions": mf.write_actions,
                    "ui_entry": mf.ui_entry,
                    "details": details,
                }));
            }
        }
        let should_probe = {
            let l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = l2.get(id) else {
                return Err(BrokerRpcError::not_found(format!("unknown module '{id}'")));
            };
            enabled && !entry.supervisor.is_tripped() && entry.socket_path.exists()
        };
        let details = if should_probe {
            match self.call_l2_socket_async(id, WireRequest::Status).await {
                Ok(WireResponse::Status { details, .. }) => details,
                _ => json!({}),
            }
        } else {
            json!({})
        };
        let mut l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = l2.get_mut(id) else {
            return Err(BrokerRpcError::not_found(format!("unknown module '{id}'")));
        };
        let state = if !enabled {
            "disabled"
        } else if entry.supervisor.is_tripped() {
            "circuit_open"
        } else if entry.socket_path.exists() {
            "running"
        } else {
            "stopped"
        };
        let (name, description) = manifest_display_meta(&entry.manifest);
        Ok(json!({
            "success": true,
            "id": entry.manifest.id,
            "name": name,
            "description": description,
            "version": entry.manifest.version,
            "kind": entry.manifest.kind.as_str(),
            "scope": entry.manifest.scope.as_str(),
            "source": "installed",
            "has_prev": has_prev_version(&self.state_dir, &entry.manifest.id),
            "state": state,
            "enabled": enabled,
            "verified": entry.verified,
            "limits": limits_to_json(&entry.manifest.limits),
            "crashes_in_window": entry.supervisor.crashes_in_window(self.clock.now_secs()),
            "read_actions": entry.manifest.read_actions,
            "write_actions": entry.manifest.write_actions,
            "ui_entry": entry.manifest.ui_entry,
            "ui_module": detect_luci_module_name(&self.state_dir.join("modules").join(&entry.manifest.id)),
            "details": details,
        }))
    }

    /// `module_read` — enforce `authorize_read` ACL and invoke a declared read action.
    pub(crate) async fn read(
        &self,
        id: &str,
        action: &str,
        params: &Value,
    ) -> Result<Value, BrokerRpcError> {
        validate_id_and_action(id, action)?;
        if !self.is_enabled(id) {
            return Err(BrokerRpcError::forbidden(format!(
                "module '{id}' is disabled"
            )));
        }
        {
            let mut l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(m) = l1.get_mut(id) {
                let mf = m.manifest().clone();
                authorize_read(&mf, action).map_err(|e| BrokerRpcError::from_module_err(&e))?;
                let ctx = ModuleContext::new(&self.state_dir, &mf.id);
                let data = m
                    .read(action, params, &ctx)
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                return Ok(json!({
                    "success": true,
                    "id": mf.id,
                    "action": action,
                    "data": data,
                }));
            }
        }
        {
            let l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = l2.get(id) else {
                return Err(BrokerRpcError::not_found(format!("unknown module '{id}'")));
            };
            authorize_read(&entry.manifest, action)
                .map_err(|e| BrokerRpcError::from_module_err(&e))?;
        }
        let resp = self
            .call_l2_socket_async(
                id,
                WireRequest::Read {
                    action: action.to_string(),
                    params: params.clone(),
                },
            )
            .await?;
        unwrap_l2_data(id, action, resp)
    }

    /// `module_write` — enforce `authorize_write` (or `authorize_admin` when `allow_read_for_admin`
    /// is true, used by HTTP `POST /api/v1/modules/{id}/{action}` with Admin Bearer token).
    pub(crate) async fn write(
        &self,
        id: &str,
        action: &str,
        params: &Value,
        allow_read_for_admin: bool,
    ) -> Result<Value, BrokerRpcError> {
        validate_id_and_action(id, action)?;
        if !self.is_enabled(id) {
            return Err(BrokerRpcError::forbidden(format!(
                "module '{id}' is disabled"
            )));
        }
        {
            let mut l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(m) = l1.get_mut(id) {
                let mf = m.manifest().clone();
                let is_declared_read = mf.read_actions.iter().any(|a| a == action);
                if allow_read_for_admin && is_declared_read {
                    authorize_admin(&mf, action)
                        .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                    let ctx = ModuleContext::new(&self.state_dir, &mf.id);
                    let data = m
                        .read(action, params, &ctx)
                        .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                    return Ok(json!({
                        "success": true,
                        "id": mf.id,
                        "action": action,
                        "data": data,
                    }));
                }
                if self.read_only {
                    return Err(BrokerRpcError::forbidden(
                        "module write blocked in --read-only shadow mode",
                    ));
                }
                authorize_write(&mf, action).map_err(|e| BrokerRpcError::from_module_err(&e))?;
                let ctx = ModuleContext::new(&self.state_dir, &mf.id);
                let data = m
                    .write(action, params, &ctx)
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                return Ok(json!({
                    "success": true,
                    "id": mf.id,
                    "action": action,
                    "data": data,
                }));
            }
        }
        let wire_req = {
            let l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = l2.get(id) else {
                return Err(BrokerRpcError::not_found(format!("unknown module '{id}'")));
            };
            let is_declared_read = entry.manifest.read_actions.iter().any(|a| a == action);
            if allow_read_for_admin && is_declared_read {
                authorize_admin(&entry.manifest, action)
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                WireRequest::Read {
                    action: action.to_string(),
                    params: params.clone(),
                }
            } else {
                if self.read_only {
                    return Err(BrokerRpcError::forbidden(
                        "module write blocked in --read-only shadow mode",
                    ));
                }
                authorize_write(&entry.manifest, action)
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                WireRequest::Write {
                    action: action.to_string(),
                    params: params.clone(),
                }
            }
        };
        let resp = self.call_l2_socket_async(id, wire_req).await?;
        unwrap_l2_data(id, action, resp)
    }

    /// `module_manage` — admin lifecycle operations:
    /// `catalog`, `set_catalog_url`, `install`, `upgrade`, `rollback`, `uninstall`,
    /// `enable`, `disable`, `reload`.
    pub(crate) async fn manage(&self, params: &Value) -> Result<Value, BrokerRpcError> {
        if self.read_only {
            return Err(BrokerRpcError::forbidden(
                "module_manage blocked in --read-only shadow mode",
            ));
        }
        let op = params
            .get("op")
            .or_else(|| params.get("action"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let target_id = params
            .get("id")
            .or_else(|| params.get("module"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let path_val = params
            .get("path")
            .or_else(|| params.get("payload"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let path_opts = if path_val.starts_with('{') {
            serde_json::from_str::<Value>(path_val).ok()
        } else {
            None
        };
        let opt_val = |key: &str| -> Option<&Value> {
            params
                .get(key)
                .or_else(|| path_opts.as_ref().and_then(|o| o.get(key)))
        };
        let parse_bool = |key: &str| -> bool {
            match opt_val(key) {
                Some(Value::Bool(b)) => *b,
                Some(Value::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"),
                Some(Value::Number(n)) => n.as_u64() == Some(1),
                _ => false,
            }
        };
        let allow_unsigned_req = parse_bool("allow_unsigned")
            || self.state_dir.join("modules.d/.allow_unsigned").is_file();

        match op.as_str() {
            "reload" => {
                let count = self.reload_l2_manifests();
                Ok(json!({ "success": true, "op": "reload", "l2_loaded": count }))
            }
            "set_catalog_url" => {
                let url = opt_val("url")
                    .and_then(Value::as_str)
                    .or_else(|| if path_opts.is_none() && !path_val.is_empty() { Some(path_val) } else { None })
                    .unwrap_or("");
                let saved = save_catalog_url(&self.state_dir, url)
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                *self.catalog_cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
                Ok(json!({ "success": true, "op": "set_catalog_url", "catalog_url": saved }))
            }
            "catalog" => {
                let force_refresh = parse_bool("refresh");
                let url_override = opt_val("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let url = url_override
                    .map(str::to_string)
                    .unwrap_or_else(|| read_catalog_url(&self.state_dir));
                let cached = if !force_refresh {
                    self.catalog_cache
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .filter(|c| c.url == url && c.fetched_at.elapsed() < CATALOG_CACHE_TTL)
                        .map(|c| (c.index.clone(), c.verified))
                } else {
                    None
                };
                let (index, verified) = if let Some(pair) = cached {
                    pair
                } else {
                    let verifiers = load_trusted_verifiers(&self.state_dir);
                    let url_cl = url.clone();
                    let fetched = tokio::task::spawn_blocking(move || {
                        fetch_and_verify_catalog(&url_cl, &verifiers, allow_unsigned_req)
                    })
                    .await
                    .map_err(|e| BrokerRpcError {
                        status: 500,
                        code: "EIO",
                        message: format!("catalog fetch task failed: {e}"),
                    })?
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                    *self.catalog_cache.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(CachedCatalog {
                            fetched_at: Instant::now(),
                            url: url.clone(),
                            index: fetched.0.clone(),
                            verified: fetched.1,
                        });
                    fetched
                };
                let installed_versions: BTreeMap<String, String> = {
                    let l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
                    l2.iter()
                        .map(|(k, v)| (k.clone(), v.manifest.version.clone()))
                        .collect()
                };
                let arch = host_arch();
                let zorad_ver = env!("CARGO_PKG_VERSION");
                let modules_json: Vec<Value> = index
                    .modules
                    .iter()
                    .map(|m| {
                        let art = m.artifacts.get(arch);
                        let inst_ver = installed_versions.get(&m.id).cloned();
                        let update_available = inst_ver
                            .as_deref()
                            .and_then(|iv| compare_semver(iv, &m.version))
                            == Some(std::cmp::Ordering::Less);
                        let compatible =
                            is_zorad_compatible(zorad_ver, m.min_zorad_version.as_deref());
                        json!({
                            "id": m.id,
                            "name": m.name,
                            "description": m.description,
                            "version": m.version,
                            "kind": m.kind.as_str(),
                            "scope": m.scope.as_str(),
                            "source": "catalog",
                            "min_zorad_version": m.min_zorad_version,
                            "homepage": m.homepage,
                            "changelog": m.changelog,
                            "arch": arch,
                            "arch_supported": art.is_some(),
                            "compatible": compatible,
                            "installed_version": inst_ver,
                            "update_available": update_available,
                            "verified": verified,
                            "size_bytes": art.map(|a| a.size_bytes),
                            "archive_sha256": art.map(|a| a.archive_sha256.clone()),
                        })
                    })
                    .collect();
                Ok(json!({
                    "success": true,
                    "op": "catalog",
                    "catalog_url": url,
                    "arch": arch,
                    "zorad_version": zorad_ver,
                    "verified": verified,
                    "generated_at": index.generated_at,
                    "count": modules_json.len(),
                    "modules": modules_json,
                }))
            }
            "enable" => {
                if !is_valid_module_id(target_id) {
                    return Err(BrokerRpcError::bad_request("invalid module id"));
                }
                let mut found_l1 = false;
                {
                    let mut l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(m) = l1.get_mut(target_id) {
                        found_l1 = true;
                        let ctx = ModuleContext::new(&self.state_dir, target_id);
                        let _ = m.start(&ctx);
                    }
                }
                if !found_l1 {
                    let mut l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(entry) = l2.get_mut(target_id) else {
                        return Err(BrokerRpcError::not_found(format!(
                            "unknown module '{target_id}'"
                        )));
                    };
                    if entry.supervisor.is_tripped() {
                        entry.supervisor = Supervisor::default();
                    }
                    drop(l2);
                    let _ = install_and_control_procd(target_id, &self.state_dir, "enable");
                    let _ = install_and_control_procd(target_id, &self.state_dir, "start");
                }
                let mut set = self.disabled.lock().unwrap_or_else(|e| e.into_inner());
                set.remove(target_id);
                self.save_disabled(&set)?;
                Ok(json!({
                    "success": true,
                    "op": "enable",
                    "id": target_id,
                    "enabled": true,
                }))
            }
            "disable" => {
                if !is_valid_module_id(target_id) {
                    return Err(BrokerRpcError::bad_request("invalid module id"));
                }
                let mut found_l1 = false;
                {
                    let mut l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(m) = l1.get_mut(target_id) {
                        found_l1 = true;
                        let ctx = ModuleContext::new(&self.state_dir, target_id);
                        let _ = m.stop(&ctx);
                    }
                }
                if !found_l1 {
                    let has_sock = {
                        let l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
                        let Some(entry) = l2.get(target_id) else {
                            return Err(BrokerRpcError::not_found(format!(
                                "unknown module '{target_id}'"
                            )));
                        };
                        entry.socket_path.exists()
                    };
                    if has_sock {
                        let _ = self.call_l2_socket_async(target_id, WireRequest::Stop).await;
                    }
                    let _ = install_and_control_procd(target_id, &self.state_dir, "stop");
                    let _ = install_and_control_procd(target_id, &self.state_dir, "disable");
                }
                let mut set = self.disabled.lock().unwrap_or_else(|e| e.into_inner());
                set.insert(target_id.to_string());
                self.save_disabled(&set)?;
                Ok(json!({
                    "success": true,
                    "op": "disable",
                    "id": target_id,
                    "enabled": false,
                }))
            }
            "rollback" => {
                if !is_valid_module_id(target_id) {
                    return Err(BrokerRpcError::bad_request("invalid module id"));
                }
                let _guard = self.install_lock.lock().await;
                let _ = install_and_control_procd(target_id, &self.state_dir, "stop");
                let root = self.state_dir.join("modules");
                remove_luci_assets(&root.join(target_id));
                let live_data = root.join(target_id).join("data");
                let temp_data = root.join(format!(".data-preserve-{target_id}"));
                let moved_data = if live_data.is_dir() {
                    let _ = fs::remove_dir_all(&temp_data);
                    fs::rename(&live_data, &temp_data).is_ok()
                } else {
                    false
                };
                let installer = PackageInstaller::new(&root);
                let res = installer.rollback(target_id);
                if moved_data {
                    let dst_data = root.join(target_id).join("data");
                    let _ = fs::remove_dir_all(&dst_data);
                    let _ = fs::rename(&temp_data, &dst_data);
                }
                res.map_err(|e| BrokerRpcError::from_module_err(&e))?;
                sync_luci_assets(&root.join(target_id))
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                self.sync_installed_manifest(target_id)?;
                let _ = install_and_control_procd(target_id, &self.state_dir, "install_and_start");
                let _ = self.reload_l2_manifests();
                Ok(json!({ "success": true, "op": "rollback", "id": target_id }))
            }
            "uninstall" => {
                if !is_valid_module_id(target_id) {
                    return Err(BrokerRpcError::bad_request("invalid module id"));
                }
                {
                    let l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
                    if l1.contains_key(target_id) {
                        return Err(BrokerRpcError::forbidden(
                            "built-in L1 modules cannot be uninstalled",
                        ));
                    }
                }
                let _guard = self.install_lock.lock().await;
                let purge_data = parse_bool("purge_data");
                let _ = self.call_l2_socket_async(target_id, WireRequest::Stop).await;
                uninstall_module_files(&self.state_dir, target_id, purge_data)
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                {
                    let mut set = self.disabled.lock().unwrap_or_else(|e| e.into_inner());
                    if set.remove(target_id) {
                        let _ = self.save_disabled(&set);
                    }
                }
                let _ = self.reload_l2_manifests();
                Ok(json!({
                    "success": true,
                    "op": "uninstall",
                    "id": target_id,
                    "data_purged": purge_data,
                }))
            }
            "install" | "upgrade" => {
                let _guard = self.install_lock.lock().await;
                let root = self.state_dir.join("modules");
                let verifiers = load_trusted_verifiers(&self.state_dir);

                if !path_val.is_empty() && path_opts.is_none() && op == "install" {
                    let report = self.install_from_local_dir(
                        Path::new(path_val),
                        &verifiers,
                        allow_unsigned_req,
                    )?;
                    self.sync_installed_manifest(&report.id)?;
                    let _ = install_and_control_procd(&report.id, &self.state_dir, "install_and_start");
                    let _ = self.reload_l2_manifests();
                    return Ok(json!({
                        "success": true,
                        "op": op,
                        "id": report.id,
                        "version": report.version,
                        "files_installed": report.files_installed,
                    }));
                }

                if !is_valid_module_id(target_id) {
                    return Err(BrokerRpcError::bad_request(
                        "install/upgrade requires a valid module 'id' (or local 'path')",
                    ));
                }
                let url = read_catalog_url(&self.state_dir);
                let arch = host_arch();
                let zorad_ver = env!("CARGO_PKG_VERSION");
                let id_owned = target_id.to_string();
                let state_cl = self.state_dir.clone();

                let (report, verified) = tokio::task::spawn_blocking(move || -> Result<_, ModuleError> {
                    let (index, cat_verified) =
                        fetch_and_verify_catalog(&url, &verifiers, allow_unsigned_req)?;
                    let entry = index
                        .modules
                        .into_iter()
                        .find(|m| m.id == id_owned)
                        .ok_or_else(|| ModuleError::enoent(format!("module '{id_owned}' not found in catalog")))?;
                    if !is_zorad_compatible(zorad_ver, entry.min_zorad_version.as_deref()) {
                        return Err(ModuleError::einval(format!(
                            "module '{id_owned}' requires zorad >= {}",
                            entry.min_zorad_version.as_deref().unwrap_or("unknown")
                        )));
                    }
                    let art = entry.artifacts.get(arch).ok_or_else(|| {
                        ModuleError::einval(format!("module '{id_owned}' has no artifact for arch '{arch}'"))
                    })?;
                    let required = art.size_bytes.saturating_mul(2).saturating_add(4 * 1024 * 1024);
                    check_free_space(&state_cl, required)?;
                    check_free_space(Path::new("/tmp"), required)?;
                    let archive = fetch_https_bytes(&art.url, art.size_bytes as usize, 60)?;
                    let stage_dir = create_stage_dir(Path::new("/tmp"), &id_owned)?;
                    let extract_res =
                        verify_and_extract_archive(&archive, &art.archive_sha256, &stage_dir);
                    if let Err(e) = extract_res {
                        let _ = fs::remove_dir_all(&stage_dir);
                        return Err(e);
                    }
                    let install_res = install_staged_with_data_preserve(
                        &root,
                        &id_owned,
                        &stage_dir,
                        &verifiers,
                        allow_unsigned_req,
                    );
                    let _ = fs::remove_dir_all(&stage_dir);
                    let rep = install_res?;
                    Ok((rep, cat_verified))
                })
                .await
                .map_err(|e| BrokerRpcError {
                    status: 500,
                    code: "EIO",
                    message: format!("module install task failed: {e}"),
                })?
                .map_err(|e| BrokerRpcError::from_module_err(&e))?;

                let installed_dir = self.state_dir.join("modules").join(&report.id);
                let luci_files = sync_luci_assets(&installed_dir)
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                self.sync_installed_manifest(&report.id)?;
                let _ = install_and_control_procd(&report.id, &self.state_dir, "install_and_start");
                let _ = self.reload_l2_manifests();
                Ok(json!({
                    "success": true,
                    "op": op,
                    "id": report.id,
                    "version": report.version,
                    "files_installed": report.files_installed,
                    "luci_files": luci_files,
                    "ui_module": detect_luci_module_name(&installed_dir),
                    "verified": verified,
                }))
            }
            other => Err(BrokerRpcError::bad_request(format!(
                "unsupported module_manage op '{other}'"
            ))),
        }
    }

    fn install_from_local_dir(
        &self,
        source: &Path,
        verifiers: &[Ed25519Verifier],
        allow_unsigned: bool,
    ) -> Result<zora_module::InstallReport, BrokerRpcError> {
        let mf_raw = fs::read(source.join("manifest.json")).map_err(|e| BrokerRpcError {
            status: 400,
            code: "EINVAL",
            message: format!("read manifest.json: {e}"),
        })?;
        let mf: ModuleManifest = serde_json::from_slice(&mf_raw).map_err(|e| {
            BrokerRpcError::bad_request(format!("invalid manifest.json: {e}"))
        })?;
        install_staged_with_data_preserve(
            &self.state_dir.join("modules"),
            &mf.id,
            source,
            verifiers,
            allow_unsigned,
        )
        .map_err(|e| BrokerRpcError::from_module_err(&e))
    }

    async fn call_l2_socket_async(
        &self,
        id: &str,
        req: WireRequest,
    ) -> Result<WireResponse, BrokerRpcError> {
        let (socket_path, manifest) = {
            let l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = l2.get(id) else {
                return Err(BrokerRpcError::not_found(format!("unknown module '{id}'")));
            };
            if entry.supervisor.is_tripped() {
                return Err(BrokerRpcError {
                    status: 503,
                    code: "ECRASHED",
                    message: format!("module '{}' circuit breaker is open", entry.manifest.id),
                });
            }
            (entry.socket_path.clone(), entry.manifest.clone())
        };

        // Run blocking UDS I/O outside `self.l2` mutex and off Tokio worker threads.
        let io_res = tokio::task::spawn_blocking(move || {
            exchange_l2_blocking(&socket_path, &manifest, &req)
        })
        .await
        .map_err(|e| BrokerRpcError {
            status: 500,
            code: "EIO",
            message: format!("L2 module '{id}' blocking task failed: {e}"),
        })?;

        let mut l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
        match io_res {
            Ok(resp) => {
                if let Some(entry) = l2.get_mut(id) {
                    entry.supervisor.record_healthy();
                }
                Ok(resp)
            }
            Err((err, should_count_crash)) => {
                if should_count_crash {
                    if let Some(entry) = l2.get_mut(id) {
                        let _ = entry.supervisor.record_crash(self.clock.now_secs());
                    }
                }
                Err(err)
            }
        }
    }

    pub(crate) fn doctor_summary(&self) -> Value {
        let l1_count = self.l1.lock().map(|m| m.len()).unwrap_or(0);
        let l2_count = self.l2.lock().map(|m| m.len()).unwrap_or(0);
        let tripped = self
            .l2
            .lock()
            .map(|m| m.values().filter(|e| e.supervisor.is_tripped()).count())
            .unwrap_or(0);
        json!({
            "l1_count": l1_count,
            "l2_count": l2_count,
            "circuit_open": tripped,
            "modules_dir": self.modules_dir.display().to_string(),
        })
    }
}

fn unlink_if_socket(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_socket() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Blocking UDS exchange executed outside `self.l2` mutex (via `spawn_blocking`).
/// Returns `Err((error, should_count_crash))` and unlinks stale `.sock` on `ConnectionRefused`.
fn exchange_l2_blocking(
    socket_path: &Path,
    manifest: &ModuleManifest,
    req: &WireRequest,
) -> Result<WireResponse, (BrokerRpcError, bool)> {
    let mut stream = UnixStream::connect(socket_path).map_err(|e| {
        if e.kind() == ErrorKind::ConnectionRefused {
            unlink_if_socket(socket_path);
        }
        (
            BrokerRpcError {
                status: 502,
                code: "ECONNREFUSED",
                message: format!("connect L2 module '{}' failed: {e}", manifest.id),
            },
            true,
        )
    })?;
    if peer_credentials_supported() {
        let uid = unsafe { libc::getuid() };
        if let Err(e) = verify_peer_credentials(&stream, Some(uid), None) {
            return Err((BrokerRpcError::from_module_err(&e), false));
        }
    }
    exchange_with_manifest_timeout(&mut stream, req, manifest)
        .map_err(|e| (BrokerRpcError::from_module_err(&e), true))
}

fn validate_id_and_action(id: &str, action: &str) -> Result<(), BrokerRpcError> {
    if !is_valid_module_id(id) {
        return Err(BrokerRpcError::bad_request(format!(
            "invalid module id '{id}'"
        )));
    }
    if !is_safe_action(action) {
        return Err(BrokerRpcError::bad_request(format!(
            "invalid module action '{action}'"
        )));
    }
    Ok(())
}

fn unwrap_l2_data(id: &str, action: &str, resp: WireResponse) -> Result<Value, BrokerRpcError> {
    match resp {
        WireResponse::Read { data } | WireResponse::Write { data } => Ok(json!({
            "success": true,
            "id": id,
            "action": action,
            "data": data,
        })),
        WireResponse::Error { code, message } => {
            let status = match code.as_str() {
                "EINVAL" => 400,
                "EACCES" | "EPERM" | "ESIGNATURE" => 403,
                "ENOENT" => 404,
                "ETIMEDOUT" => 504,
                _ => 500,
            };
            Err(BrokerRpcError {
                status,
                code: "EIO",
                message,
            })
        }
        other => Err(BrokerRpcError {
            status: 502,
            code: "EIO",
            message: format!("unexpected L2 wire response: {other:?}"),
        }),
    }
}

struct MultiEd25519Verifier {
    keys: Vec<Ed25519Verifier>,
}

impl Verifier for MultiEd25519Verifier {
    fn verify(&self, manifest: &ModuleManifest) -> Result<(), ModuleError> {
        if self.keys.is_empty() {
            return Err(ModuleError::esignature("no trusted Ed25519 keys configured"));
        }
        for key in &self.keys {
            if key.verify(manifest).is_ok() {
                return Ok(());
            }
        }
        Err(ModuleError::esignature(
            "Ed25519 signature did not match any trusted key",
        ))
    }
}

/// Atomically install `stage_dir` into `<root>/<id>`, preserving existing `<root>/<id>/data/`
/// across upgrades (since `PackageInstaller` moves the old directory to `.prev/<id>`).
fn install_staged_with_data_preserve(
    root: &Path,
    id: &str,
    stage_dir: &Path,
    verifiers: &[Ed25519Verifier],
    allow_unsigned: bool,
) -> Result<zora_module::InstallReport, ModuleError> {
    let mut installer = PackageInstaller::new(root);
    if !verifiers.is_empty() {
        installer = installer.with_verifier(Arc::new(MultiEd25519Verifier {
            keys: verifiers.to_vec(),
        }));
    }
    if allow_unsigned {
        installer = installer.allow_unsigned(true);
    }
    let report = installer.install_from_dir(stage_dir, |_| Ok(()))?;
    let prev_data = root.join(".prev").join(id).join("data");
    let active_data = root.join(id).join("data");
    if prev_data.is_dir() && !active_data.exists() {
        let _ = fs::rename(&prev_data, &active_data);
    }
    Ok(report)
}

fn manifest_display_meta(mf: &ModuleManifest) -> (String, String) {
    let name = mf
        .display_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| match mf.id.as_str() {
            "zora.autodirect" => "AutoDirect".to_string(),
            other => other.to_string(),
        });
    let description = mf
        .description
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| match mf.id.as_str() {
            "zora.autodirect" => {
                "Built-in L1 passive direct-routing engine for Honk, Mihomo, and sing-box"
                    .to_string()
            }
            _ => match mf.kind {
                ModuleKind::L1 => "Built-in L1 module".to_string(),
                ModuleKind::L2 => "Supervised L2 UDS module".to_string(),
            },
        });
    (name, description)
}

fn limits_to_json(limits: &ModuleLimits) -> Value {
    json!({
        "mem_mb": limits.mem_mb,
        "max_rss_mb": limits.mem_mb,
        "rpc_timeout_ms": limits.rpc_timeout_ms,
        "timeout_ms": limits.rpc_timeout_ms,
        "job_timeout_ms": limits.job_timeout_ms,
    })
}

fn load_disabled_modules(state_dir: &Path) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let Ok(raw) = fs::read_to_string(state_dir.join("modules_disabled.json")) else {
        return set;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return set;
    };
    let arr = val
        .as_array()
        .or_else(|| val.get("disabled").and_then(Value::as_array));
    if let Some(items) = arr {
        for item in items {
            if let Some(id) = item.as_str().map(str::trim) {
                if is_valid_module_id(id) {
                    set.insert(id.to_string());
                }
            }
        }
    }
    set
}

// Trusted verifier loading moved to `crate::module_download::load_trusted_verifiers`.

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_broker_enforces_manifest_acl_and_l2_fail_closed() {
        let dir = std::env::temp_dir().join(format!("zora-broker-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("modules.d")).unwrap();

        // Drop an unsigned L2 manifest into modules.d — must be rejected fail-closed!
        fs::write(
            dir.join("modules.d/unsigned.json"),
            r#"{"id":"zora.test.unsigned","version":"0.1.0","kind":"l2","read_actions":["status"],"write_actions":[],"allowed_paths":["data"],"ui_entry":null,"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","signature":null,"limits":{"mem_mb":16,"rpc_timeout_ms":2000,"job_timeout_ms":5000}}"#,
        )
        .unwrap();

        let broker = ModuleBroker::new(dir.clone(), dir.clone(), false);
        let list = broker.list();
        assert_eq!(list["count"], json!(1), "only built-in L1 autodirect loaded; unsigned L2 rejected");

        // Built-in L1 status & read work.
        let st = broker.status("zora.autodirect").await.unwrap();
        assert_eq!(st["kind"], json!("l1"));
        let rd = broker.read("zora.autodirect", "status", &json!({})).await.unwrap();
        assert_eq!(rd["data"]["native_rust"], json!(true));

        // Manifest ACL: read channel MUST reject write action with 403 EACCES.
        let err = broker.read("zora.autodirect", "add_member", &json!({})).await.unwrap_err();
        assert_eq!(err.status, 403);
        assert_eq!(err.code, "EACCES");

        // Write channel rejects read action with 403 when allow_read_for_admin = false.
        let err = broker.write("zora.autodirect", "status", &json!({}), false).await.unwrap_err();
        assert_eq!(err.status, 403);
        // Write channel succeeds on declared write action.
        let ok = broker
            .write("zora.autodirect", "add_member", &json!({"target": "example.com"}), false)
            .await
            .unwrap();
        assert_eq!(ok["data"]["success"], json!(true));

        // Enriched metadata & limits fields are populated on list & status.
        let m0 = &list["modules"][0];
        assert_eq!(m0["name"], json!("AutoDirect"));
        assert_eq!(m0["enabled"], json!(true));
        assert_eq!(m0["verified"], json!(true));
        assert_eq!(m0["limits"]["max_rss_mb"], json!(32));
        assert_eq!(m0["limits"]["timeout_ms"], json!(2000));
        assert_eq!(st["name"], json!("AutoDirect"));
        assert_eq!(st["enabled"], json!(true));
        assert_eq!(st["verified"], json!(true));
        assert_eq!(st["limits"]["max_rss_mb"], json!(32));

        // Disable via fallback keys (`action` + `module`), verify persistence & 403 refusal.
        let dis = broker
            .manage(&json!({ "action": "disable", "module": "zora.autodirect" }))
            .await
            .unwrap();
        assert_eq!(dis["enabled"], json!(false));
        assert!(dir.join("modules_disabled.json").is_file());
        assert_eq!(broker.status("zora.autodirect").await.unwrap()["state"], json!("disabled"));
        assert_eq!(broker.status("zora.autodirect").await.unwrap()["enabled"], json!(false));
        assert_eq!(
            broker.read("zora.autodirect", "status", &json!({})).await.unwrap_err().status,
            403
        );
        assert_eq!(
            broker.write("zora.autodirect", "add_member", &json!({"target": "a.com"}), false).await.unwrap_err().status,
            403
        );

        // Fresh broker reloads persisted disabled state, then re-enables cleanly.
        let broker2 = ModuleBroker::new(dir.clone(), dir.clone(), false);
        assert!(!broker2.is_enabled("zora.autodirect"));
        let en = broker2
            .manage(&json!({ "op": "enable", "id": "zora.autodirect" }))
            .await
            .unwrap();
        assert_eq!(en["enabled"], json!(true));
        assert!(broker2.read("zora.autodirect", "status", &json!({})).await.is_ok());

        // Invalid ID -> 400; unknown ID -> 404.
        assert_eq!(broker.status("../bad").await.unwrap_err().status, 400);
        assert_eq!(broker.status("zora.missing").await.unwrap_err().status, 404);

        broker2.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_catalog_url_archive_extract_and_uninstall_preserves_data() {
        let dir = std::env::temp_dir().join(format!(
            "zora-broker-lc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let broker = ModuleBroker::new(dir.clone(), dir.clone(), false);

        // Reject insecure http:// catalog URL.
        assert!(broker
            .manage(&json!({ "op": "set_catalog_url", "url": "http://bad.example/index.json" }))
            .await
            .is_err());
        let saved = broker
            .manage(&json!({ "op": "set_catalog_url", "url": "https://mirror.example/index.json" }))
            .await
            .unwrap();
        assert_eq!(saved["catalog_url"], "https://mirror.example/index.json");

        // Built-in L1 module cannot be uninstalled.
        let err = broker
            .manage(&json!({ "op": "uninstall", "id": "zora.autodirect" }))
            .await
            .unwrap_err();
        assert_eq!(err.status, 403);

        // Tar.gz verify + safe extract + bad sha256 rejection.
        let mut tar_buf = Vec::new();
        crate::ustar::write_tar_gz(
            &mut tar_buf,
            &[crate::ustar::TarEntry {
                path: "bin/demo".to_string(),
                mode: 0o755,
                mtime: 1_700_000_000,
                data: b"#!/bin/sh\necho ok\n".to_vec(),
            }],
        )
        .unwrap();
        let good_sha = zora_module::sha256_hex(&tar_buf);
        let stage = create_stage_dir(&dir, "demo").unwrap();
        assert!(verify_and_extract_archive(&tar_buf, &"0".repeat(64), &stage).is_err());
        assert_eq!(verify_and_extract_archive(&tar_buf, &good_sha, &stage).unwrap(), 1);
        assert!(stage.join("bin/demo").is_file());

        // Uninstall preserves data/ by default, purges only when purge_data=true.
        let mod_data = dir.join("modules/zora.demo.mod/data");
        fs::create_dir_all(&mod_data).unwrap();
        fs::write(mod_data.join("secret.json"), b"{}").unwrap();
        fs::create_dir_all(dir.join("modules/zora.demo.mod/bin")).unwrap();
        fs::write(dir.join("modules/zora.demo.mod/bin/demo"), b"x").unwrap();
        uninstall_module_files(&dir, "zora.demo.mod", false).unwrap();
        assert!(!dir.join("modules/zora.demo.mod/bin").exists());
        assert!(mod_data.join("secret.json").is_file());
        uninstall_module_files(&dir, "zora.demo.mod", true).unwrap();
        assert!(!dir.join("modules/zora.demo.mod").exists());

        // LuCI JS hot-delivery sync, detection, invalid-name rejection, and removal.
        let fake_mod = dir.join("modules/zora.demo.ui");
        let fake_luci_root = dir.join("www-modules");
        fs::create_dir_all(fake_mod.join("luci")).unwrap();
        fs::write(fake_mod.join("luci/demo_ui.js"), b"'use strict';\n").unwrap();
        assert_eq!(
            detect_luci_module_name(&fake_mod).as_deref(),
            Some("zora.modules.demo_ui")
        );
        let synced = crate::module_download::sync_luci_assets_to(&fake_mod, &fake_luci_root).unwrap();
        assert_eq!(synced, vec!["demo_ui.js".to_string()]);
        assert!(fake_luci_root.join("demo_ui.js").is_file());
        crate::module_download::remove_luci_assets_from(&fake_mod, &fake_luci_root);
        assert!(!fake_luci_root.join("demo_ui.js").exists());
        fs::write(fake_mod.join("luci/Bad-Name.js"), b"x").unwrap();
        assert!(crate::module_download::sync_luci_assets_to(&fake_mod, &fake_luci_root).is_err());

        // Read-only broker blocks all manage ops.
        let ro = ModuleBroker::new(dir.clone(), dir.clone(), true);
        let ro_err = ro.manage(&json!({ "op": "catalog" })).await.unwrap_err();
        assert_eq!(ro_err.status, 403);

        let _ = fs::remove_dir_all(&dir);
    }
}
