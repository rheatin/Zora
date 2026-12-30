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
use std::sync::Mutex;

use serde_json::{json, Value};
use tracing::warn;
use zora_module::broker::{authorize_admin, authorize_read, authorize_write};
use zora_module::uds::{
    exchange_with_manifest_timeout, peer_credentials_supported, verify_peer_credentials,
    WireRequest, WireResponse,
};
use zora_module::{
    is_safe_action, is_valid_module_id, validate_manifest, Ed25519Verifier, ErrorCode,
    ModuleContext, ModuleError, ModuleKind, ModuleLimits, ModuleManifest, MonotonicClock,
    PackageInstaller, Supervisor, Verifier, ZoraModule,
};

use crate::autodirect_l1::AutoDirectModule;
use crate::write_util::{write_json_atomic, write_text_atomic};

const L2_SOCKET_DIR: &str = "/var/run/zora-modules";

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

pub(crate) struct ModuleBroker {
    state_dir: PathBuf,
    modules_dir: PathBuf,
    l1: Mutex<BTreeMap<String, Box<dyn ZoraModule>>>,
    l2: Mutex<BTreeMap<String, L2Entry>>,
    disabled: Mutex<BTreeSet<String>>,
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
            let verifier = load_trusted_verifier(&self.state_dir);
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
                let verified = match (manifest.signature.as_deref(), verifier.as_ref()) {
                    (Some(_), Some(v)) => match v.verify(&manifest) {
                        Ok(()) => true,
                        Err(e) => {
                            warn!(id = %manifest.id, error = %e, "rejecting L2 manifest with invalid Ed25519 signature");
                            continue;
                        }
                    },
                    (Some(_), None) => {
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
                let (name, description) = module_display_meta(&mf.id, mf.kind);
                items.push(json!({
                    "id": mf.id,
                    "name": name,
                    "description": description,
                    "version": mf.version,
                    "kind": mf.kind.as_str(),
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
                let (name, description) = module_display_meta(&e.manifest.id, e.manifest.kind);
                items.push(json!({
                    "id": e.manifest.id,
                    "name": name,
                    "description": description,
                    "version": e.manifest.version,
                    "kind": e.manifest.kind.as_str(),
                    "state": state,
                    "enabled": enabled,
                    "verified": e.verified,
                    "limits": limits_to_json(&e.manifest.limits),
                    "read_actions": e.manifest.read_actions,
                    "write_actions": e.manifest.write_actions,
                    "ui_entry": e.manifest.ui_entry,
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
                let (name, description) = module_display_meta(&mf.id, mf.kind);
                return Ok(json!({
                    "success": true,
                    "id": mf.id,
                    "name": name,
                    "description": description,
                    "version": mf.version,
                    "kind": mf.kind.as_str(),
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
        let (name, description) = module_display_meta(&entry.manifest.id, entry.manifest.kind);
        Ok(json!({
            "success": true,
            "id": entry.manifest.id,
            "name": name,
            "description": description,
            "version": entry.manifest.version,
            "kind": entry.manifest.kind.as_str(),
            "state": state,
            "enabled": enabled,
            "verified": entry.verified,
            "limits": limits_to_json(&entry.manifest.limits),
            "crashes_in_window": entry.supervisor.crashes_in_window(self.clock.now_secs()),
            "read_actions": entry.manifest.read_actions,
            "write_actions": entry.manifest.write_actions,
            "ui_entry": entry.manifest.ui_entry,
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

    /// `module_manage` — admin lifecycle operations (`reload`, `rollback`, `install`, `enable`, `disable`).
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
        match op.as_str() {
            "reload" => {
                let count = self.reload_l2_manifests();
                Ok(json!({ "success": true, "op": "reload", "l2_loaded": count }))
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
                let installer = PackageInstaller::new(self.state_dir.join("modules"));
                installer
                    .rollback(target_id)
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                self.sync_installed_manifest(target_id)?;
                let _ = self.reload_l2_manifests();
                Ok(json!({ "success": true, "op": "rollback", "id": target_id }))
            }
            "install" => {
                if path_val.is_empty() {
                    return Err(BrokerRpcError::bad_request("install requires 'path'"));
                }
                let mut installer = PackageInstaller::new(self.state_dir.join("modules"));
                if let Some(v) = load_trusted_verifier(&self.state_dir) {
                    installer = installer.with_verifier(std::sync::Arc::new(v));
                }
                let report = installer
                    .install_from_dir(Path::new(path_val), |_| Ok(()))
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                self.sync_installed_manifest(&report.id)?;
                let _ = self.reload_l2_manifests();
                Ok(json!({
                    "success": true,
                    "op": "install",
                    "id": report.id,
                    "version": report.version,
                    "files_installed": report.files_installed,
                }))
            }
            other => Err(BrokerRpcError::bad_request(format!(
                "unsupported module_manage op '{other}'"
            ))),
        }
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

fn module_display_meta(id: &str, kind: ModuleKind) -> (String, &'static str) {
    match id {
        "zora.autodirect" => (
            "AutoDirect".to_string(),
            "Built-in L1 passive direct-routing engine for Honk, Mihomo, and sing-box",
        ),
        _ => (
            id.to_string(),
            match kind {
                ModuleKind::L1 => "Built-in L1 module",
                ModuleKind::L2 => "Supervised L2 UDS module",
            },
        ),
    }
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

/// Load optional trusted Ed25519 public key (64 hex chars) from `<state_dir>/module-pubkey.hex`.
fn load_trusted_verifier(state_dir: &Path) -> Option<Ed25519Verifier> {
    let raw = fs::read_to_string(state_dir.join("module-pubkey.hex")).ok()?;
    Ed25519Verifier::from_hex(raw.trim()).ok()
}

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
}
