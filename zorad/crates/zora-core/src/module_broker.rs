//! Fixed `zora-module` broker hosting built-in L1 modules (e.g. `zora.autodirect`)
//! and supervised L2 UDS modules loaded from `<state_dir>/modules.d/*.json`.
//!
//! Enforces manifest read/write ACL inside `zorad` via `zora_module::broker::{authorize_read,
//! authorize_write, authorize_admin}`, fail-closed Ed25519 signature policy on L2 manifests,
//! and `SO_PEERCRED` verification on Linux UDS connections.

use std::collections::BTreeMap;
use std::fs;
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
    ModuleContext, ModuleError, ModuleKind, ModuleManifest, MonotonicClock, PackageInstaller,
    Supervisor, Verifier, ZoraModule,
};

use crate::autodirect_l1::AutoDirectModule;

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
    clock: MonotonicClock,
    read_only: bool,
}

impl ModuleBroker {
    pub(crate) fn new(state_dir: PathBuf, tmp_dir: PathBuf, read_only: bool) -> Self {
        let modules_dir = state_dir.join("modules.d");
        let mut l1_map: BTreeMap<String, Box<dyn ZoraModule>> = BTreeMap::new();
        let mut ad = AutoDirectModule::new(state_dir.clone(), tmp_dir);
        let ctx = ModuleContext::new(&state_dir, ad.id());
        let _ = ad.start(&ctx);
        l1_map.insert(ad.id().to_string(), Box::new(ad));

        let broker = Self {
            state_dir,
            modules_dir,
            l1: Mutex::new(l1_map),
            l2: Mutex::new(BTreeMap::new()),
            clock: MonotonicClock::new(),
            read_only,
        };
        broker.reload_l2_manifests();
        broker
    }

    /// Load validated L2 manifests from `<state_dir>/modules.d/*.json`.
    /// Graceful no-op when directory is absent or empty. Enforces fail-closed
    /// signature verification (rejecting unsigned L2 manifests unless a trusted
    /// verifier key is present or explicit `allow_unsigned` dev flag is set).
    pub(crate) fn reload_l2_manifests(&self) -> usize {
        let Ok(entries) = fs::read_dir(&self.modules_dir) else {
            return 0;
        };
        let verifier = load_trusted_verifier(&self.state_dir);
        let allow_unsigned = self.state_dir.join("modules.d/.allow_unsigned").is_file();

        let mut loaded = BTreeMap::new();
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
            let socket_path = PathBuf::from(format!("/run/zora-modules/{}.sock", manifest.id));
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
        let count = loaded.len();
        *self.l2.lock().unwrap_or_else(|e| e.into_inner()) = loaded;
        count
    }

    /// `module_list` — list all registered L1 built-in and L2 supervised modules.
    pub(crate) fn list(&self) -> Value {
        let mut items = Vec::new();
        {
            let l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
            for m in l1.values() {
                let mf = m.manifest();
                items.push(json!({
                    "id": mf.id,
                    "version": mf.version,
                    "kind": mf.kind.as_str(),
                    "state": "running",
                    "read_actions": mf.read_actions,
                    "write_actions": mf.write_actions,
                    "ui_entry": mf.ui_entry,
                    "verified": true,
                }));
            }
        }
        {
            let l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
            for e in l2.values() {
                let state = if e.supervisor.is_tripped() {
                    "circuit_open"
                } else if e.socket_path.exists() {
                    "running"
                } else {
                    "stopped"
                };
                items.push(json!({
                    "id": e.manifest.id,
                    "version": e.manifest.version,
                    "kind": e.manifest.kind.as_str(),
                    "state": state,
                    "read_actions": e.manifest.read_actions,
                    "write_actions": e.manifest.write_actions,
                    "ui_entry": e.manifest.ui_entry,
                    "verified": e.verified,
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
    pub(crate) fn status(&self, id: &str) -> Result<Value, BrokerRpcError> {
        if !is_valid_module_id(id) {
            return Err(BrokerRpcError::bad_request(format!(
                "invalid module id '{id}'"
            )));
        }
        {
            let mut l1 = self.l1.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(m) = l1.get_mut(id) {
                let mf = m.manifest().clone();
                let ctx = ModuleContext::new(&self.state_dir, &mf.id);
                let details = m
                    .read("status", &json!({}), &ctx)
                    .unwrap_or_else(|_| json!({}));
                return Ok(json!({
                    "success": true,
                    "id": mf.id,
                    "version": mf.version,
                    "kind": mf.kind.as_str(),
                    "state": "running",
                    "read_actions": mf.read_actions,
                    "write_actions": mf.write_actions,
                    "details": details,
                }));
            }
        }
        let mut l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = l2.get_mut(id) else {
            return Err(BrokerRpcError::not_found(format!("unknown module '{id}'")));
        };
        let state = if entry.supervisor.is_tripped() {
            "circuit_open"
        } else if entry.socket_path.exists() {
            "running"
        } else {
            "stopped"
        };
        let details = if state == "running" {
            match self.call_l2_socket(entry, &WireRequest::Status) {
                Ok(WireResponse::Status { details, .. }) => details,
                _ => json!({}),
            }
        } else {
            json!({})
        };
        Ok(json!({
            "success": true,
            "id": entry.manifest.id,
            "version": entry.manifest.version,
            "kind": entry.manifest.kind.as_str(),
            "state": state,
            "verified": entry.verified,
            "crashes_in_window": entry.supervisor.crashes_in_window(self.clock.now_secs()),
            "read_actions": entry.manifest.read_actions,
            "write_actions": entry.manifest.write_actions,
            "details": details,
        }))
    }

    /// `module_read` — enforce `authorize_read` ACL and invoke a declared read action.
    pub(crate) fn read(&self, id: &str, action: &str, params: &Value) -> Result<Value, BrokerRpcError> {
        validate_id_and_action(id, action)?;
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
        let mut l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = l2.get_mut(id) else {
            return Err(BrokerRpcError::not_found(format!("unknown module '{id}'")));
        };
        authorize_read(&entry.manifest, action).map_err(|e| BrokerRpcError::from_module_err(&e))?;
        let resp = self.call_l2_socket(
            entry,
            &WireRequest::Read {
                action: action.to_string(),
                params: params.clone(),
            },
        )?;
        unwrap_l2_data(id, action, resp)
    }

    /// `module_write` — enforce `authorize_write` (or `authorize_admin` when `allow_read_for_admin`
    /// is true, used by HTTP `POST /api/v1/modules/{id}/{action}` with Admin Bearer token).
    pub(crate) fn write(
        &self,
        id: &str,
        action: &str,
        params: &Value,
        allow_read_for_admin: bool,
    ) -> Result<Value, BrokerRpcError> {
        validate_id_and_action(id, action)?;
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
        let mut l2 = self.l2.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = l2.get_mut(id) else {
            return Err(BrokerRpcError::not_found(format!("unknown module '{id}'")));
        };
        let is_declared_read = entry.manifest.read_actions.iter().any(|a| a == action);
        if allow_read_for_admin && is_declared_read {
            authorize_admin(&entry.manifest, action)
                .map_err(|e| BrokerRpcError::from_module_err(&e))?;
            let resp = self.call_l2_socket(
                entry,
                &WireRequest::Read {
                    action: action.to_string(),
                    params: params.clone(),
                },
            )?;
            return unwrap_l2_data(id, action, resp);
        }
        if self.read_only {
            return Err(BrokerRpcError::forbidden(
                "module write blocked in --read-only shadow mode",
            ));
        }
        authorize_write(&entry.manifest, action)
            .map_err(|e| BrokerRpcError::from_module_err(&e))?;
        let resp = self.call_l2_socket(
            entry,
            &WireRequest::Write {
                action: action.to_string(),
                params: params.clone(),
            },
        )?;
        unwrap_l2_data(id, action, resp)
    }

    /// `module_manage` — admin lifecycle operations (`reload`, `rollback`, `install`).
    pub(crate) fn manage(&self, params: &Value) -> Result<Value, BrokerRpcError> {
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
            .trim();
        match op {
            "reload" => {
                let count = self.reload_l2_manifests();
                Ok(json!({ "success": true, "op": "reload", "l2_loaded": count }))
            }
            "rollback" => {
                let id = params.get("id").and_then(Value::as_str).unwrap_or("");
                if !is_valid_module_id(id) {
                    return Err(BrokerRpcError::bad_request("invalid module id"));
                }
                let installer = PackageInstaller::new(self.state_dir.join("modules"));
                installer
                    .rollback(id)
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
                let _ = self.reload_l2_manifests();
                Ok(json!({ "success": true, "op": "rollback", "id": id }))
            }
            "install" => {
                let src = params.get("path").and_then(Value::as_str).unwrap_or("");
                if src.is_empty() {
                    return Err(BrokerRpcError::bad_request("install requires 'path'"));
                }
                let mut installer = PackageInstaller::new(self.state_dir.join("modules"));
                if let Some(v) = load_trusted_verifier(&self.state_dir) {
                    installer = installer.with_verifier(std::sync::Arc::new(v));
                }
                let report = installer
                    .install_from_dir(Path::new(src), |_| Ok(()))
                    .map_err(|e| BrokerRpcError::from_module_err(&e))?;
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

    fn call_l2_socket(
        &self,
        entry: &mut L2Entry,
        req: &WireRequest,
    ) -> Result<WireResponse, BrokerRpcError> {
        if entry.supervisor.is_tripped() {
            return Err(BrokerRpcError {
                status: 503,
                code: "ECRASHED",
                message: format!("module '{}' circuit breaker is open", entry.manifest.id),
            });
        }
        let mut stream = UnixStream::connect(&entry.socket_path).map_err(|e| {
            let _ = entry.supervisor.record_crash(self.clock.now_secs());
            BrokerRpcError {
                status: 502,
                code: "ECONNREFUSED",
                message: format!("connect L2 module '{}' failed: {e}", entry.manifest.id),
            }
        })?;
        if peer_credentials_supported() {
            let uid = unsafe { libc::getuid() };
            if let Err(e) = verify_peer_credentials(&stream, Some(uid), None) {
                return Err(BrokerRpcError::from_module_err(&e));
            }
        }
        let resp = exchange_with_manifest_timeout(&mut stream, req, &entry.manifest).map_err(|e| {
            let _ = entry.supervisor.record_crash(self.clock.now_secs());
            BrokerRpcError::from_module_err(&e)
        })?;
        entry.supervisor.record_healthy();
        Ok(resp)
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

/// Load optional trusted Ed25519 public key (64 hex chars) from `<state_dir>/module-pubkey.hex`.
fn load_trusted_verifier(state_dir: &Path) -> Option<Ed25519Verifier> {
    let raw = fs::read_to_string(state_dir.join("module-pubkey.hex")).ok()?;
    Ed25519Verifier::from_hex(raw.trim()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_broker_enforces_manifest_acl_and_l2_fail_closed() {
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
        let st = broker.status("zora.autodirect").unwrap();
        assert_eq!(st["kind"], json!("l1"));
        let rd = broker.read("zora.autodirect", "status", &json!({})).unwrap();
        assert_eq!(rd["data"]["native_rust"], json!(true));

        // Manifest ACL: read channel MUST reject write action with 403 EACCES.
        let err = broker.read("zora.autodirect", "add_member", &json!({})).unwrap_err();
        assert_eq!(err.status, 403);
        assert_eq!(err.code, "EACCES");

        // Write channel rejects read action with 403 when allow_read_for_admin = false.
        let err = broker.write("zora.autodirect", "status", &json!({}), false).unwrap_err();
        assert_eq!(err.status, 403);
        // Write channel succeeds on declared write action.
        let ok = broker
            .write("zora.autodirect", "add_member", &json!({"target": "example.com"}), false)
            .unwrap();
        assert_eq!(ok["data"]["success"], json!(true));

        // Invalid ID -> 400; unknown ID -> 404.
        assert_eq!(broker.status("../bad").unwrap_err().status, 400);
        assert_eq!(broker.status("zora.missing").unwrap_err().status, 404);

        let _ = fs::remove_dir_all(&dir);
    }
}
