//! Atomic package installer and rollback manager.
//!
//! Layout below an install root:
//! - `<root>/.staging/<id>` — staging directory before activation
//! - `<root>/<id>` — active module package
//! - `<root>/.prev/<id>` — previous active package for automatic rollback
//!
//! Package digest: SHA-256 over all payload files except root `manifest.json`,
//! sorted by UTF-8 relative path and framed as `len(path)||path||len(bytes)||bytes`
//! (u64 big-endian lengths). The digest must equal `manifest.sha256`.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use crate::error::ModuleError;
use crate::manifest::{is_safe_relative_path, is_valid_module_id, ModuleManifest};
use crate::verifier::{hex_encode, Verifier};

pub fn package_sha256(files: &[(String, Vec<u8>)]) -> String {
    let mut sorted: BTreeMap<&str, &[u8]> = BTreeMap::new();
    for (path, bytes) in files {
        sorted.insert(path.as_str(), bytes.as_slice());
    }
    let mut hasher = Sha256::new();
    for (path, bytes) in sorted {
        hasher.update((path.len() as u64).to_be_bytes());
        hasher.update(path.as_bytes());
        hasher.update((bytes.len() as u64).to_be_bytes());
        hasher.update(bytes);
    }
    hex_encode(&hasher.finalize())
}

fn read_package_tree(
    dir: &Path,
    rel_prefix: &Path,
    out: &mut Vec<(String, Vec<u8>, u32)>,
) -> Result<(), ModuleError> {
    let rd = fs::read_dir(dir).map_err(|e| ModuleError::from_io("read package dir", e))?;
    for entry in rd {
        let entry = entry.map_err(|e| ModuleError::from_io("read package entry", e))?;
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        let rel = if rel_prefix.as_os_str().is_empty() {
            PathBuf::from(&*name_s)
        } else {
            rel_prefix.join(&*name_s)
        };
        let rel_s = rel.to_string_lossy().replace('\\', "/");
        if !is_safe_relative_path(&rel_s) {
            return Err(ModuleError::einval(format!(
                "unsafe path in package: '{rel_s}'"
            )));
        }
        let full = entry.path();
        let meta = fs::symlink_metadata(&full)
            .map_err(|e| ModuleError::from_io("stat package entry", e))?;
        if meta.file_type().is_symlink() {
            return Err(ModuleError::einval(format!(
                "symlinks are not allowed in module packages: '{rel_s}'"
            )));
        }
        if meta.is_dir() {
            read_package_tree(&full, &rel, out)?;
        } else if meta.is_file() {
            let bytes =
                fs::read(&full).map_err(|e| ModuleError::from_io("read package file", e))?;
            let mode = meta.permissions().mode() & 0o777;
            out.push((rel_s, bytes, mode));
        } else {
            return Err(ModuleError::einval(format!(
                "special files are not allowed in module packages: '{rel_s}'"
            )));
        }
    }
    Ok(())
}

fn write_staged_files(
    staging: &Path,
    files: &[(String, Vec<u8>, u32)],
    manifest: &ModuleManifest,
) -> Result<(), ModuleError> {
    fs::create_dir_all(staging).map_err(|e| ModuleError::from_io("create staging dir", e))?;
    for (rel, bytes, mode) in files {
        if rel == "manifest.json" {
            continue;
        }
        if !is_safe_relative_path(rel) {
            return Err(ModuleError::einval(format!(
                "invalid payload path '{rel}'"
            )));
        }
        let dest = staging.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| ModuleError::from_io("create staging subdir", e))?;
        }
        fs::write(&dest, bytes).map_err(|e| ModuleError::from_io("write staging file", e))?;
        let safe_mode = if mode & 0o111 != 0 { 0o755 } else { 0o644 };
        let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(safe_mode));
    }
    let manifest_json = serde_json::to_vec_pretty(manifest)
        .map_err(|e| ModuleError::einval(format!("serialize manifest failed: {e}")))?;
    fs::write(staging.join("manifest.json"), manifest_json)
        .map_err(|e| ModuleError::from_io("write staging manifest", e))?;
    let _ = fs::set_permissions(
        staging.join("manifest.json"),
        fs::Permissions::from_mode(0o644),
    );
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    pub id: String,
    pub version: String,
    pub active_dir: PathBuf,
    pub prev_dir: Option<PathBuf>,
    pub files_installed: usize,
}

pub struct PackageInstaller {
    root: PathBuf,
    verifier: Option<Arc<dyn Verifier>>,
    require_signature: bool,
}

impl PackageInstaller {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            verifier: None,
            require_signature: false,
        }
    }

    pub fn with_verifier(mut self, verifier: Arc<dyn Verifier>) -> Self {
        self.verifier = Some(verifier);
        self
    }

    pub fn require_signature(mut self, required: bool) -> Self {
        self.require_signature = required;
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn staging_dir(&self, id: &str) -> PathBuf {
        self.root.join(".staging").join(id)
    }

    pub fn active_dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    pub fn prev_dir(&self, id: &str) -> PathBuf {
        self.root.join(".prev").join(id)
    }

    /// Atomically install a package directory. The manifest is validated, all
    /// files are copied into `.staging/<id>`, the current active package (if any)
    /// is moved to `.prev/<id>`, staging is renamed into place, and `hello_check`
    /// runs against the new active directory. Any failure after activation rolls
    /// the previous package back into `<root>/<id>` automatically.
    pub fn install_from_dir<F>(
        &self,
        source_dir: &Path,
        hello_check: F,
    ) -> Result<InstallReport, ModuleError>
    where
        F: FnOnce(&Path) -> Result<(), ModuleError>,
    {
        let source_meta = fs::symlink_metadata(source_dir)
            .map_err(|e| ModuleError::from_io("stat package source", e))?;
        if source_meta.file_type().is_symlink() || !source_meta.is_dir() {
            return Err(ModuleError::einval(
                "package source must be a real directory (not a symlink)",
            ));
        }
        let mut all_files = Vec::new();
        read_package_tree(source_dir, Path::new(""), &mut all_files)?;
        let manifest_bytes = all_files
            .iter()
            .find(|(p, _, _)| p == "manifest.json")
            .map(|(_, b, _)| b.clone())
            .ok_or_else(|| ModuleError::enoent("package is missing manifest.json"))?;
        let manifest: ModuleManifest = serde_json::from_slice(&manifest_bytes)
            .map_err(|e| ModuleError::einval(format!("invalid manifest.json: {e}")))?;
        manifest.validate()?;
        let payload: Vec<(String, Vec<u8>)> = all_files
            .iter()
            .filter(|(p, _, _)| p != "manifest.json")
            .map(|(p, b, _)| (p.clone(), b.clone()))
            .collect();
        let digest = package_sha256(&payload);
        if !manifest.sha256.eq_ignore_ascii_case(&digest) {
            return Err(ModuleError::einval(format!(
                "package sha256 mismatch: manifest {} != computed {digest}",
                manifest.sha256
            )));
        }
        if let Some(verifier) = self.verifier.as_ref() {
            verifier.verify(&manifest)?;
        } else if self.require_signature || manifest.signature.is_some() {
            return Err(ModuleError::esignature(
                "signed package requires a configured Verifier",
            ));
        }

        let staging_base = self.root.join(".staging");
        let prev_base = self.root.join(".prev");
        fs::create_dir_all(&staging_base)
            .map_err(|e| ModuleError::from_io("create .staging", e))?;
        fs::create_dir_all(&prev_base)
            .map_err(|e| ModuleError::from_io("create .prev", e))?;
        let staging = staging_base.join(&manifest.id);
        if staging.exists() {
            fs::remove_dir_all(&staging)
                .map_err(|e| ModuleError::from_io("clean stale staging", e))?;
        }
        write_staged_files(&staging, &all_files, &manifest)?;

        let active = self.root.join(&manifest.id);
        let prev = prev_base.join(&manifest.id);
        if prev.exists() {
            fs::remove_dir_all(&prev)
                .map_err(|e| ModuleError::from_io("clean stale .prev", e))?;
        }
        let had_active = active.exists();
        if had_active {
            if let Err(e) = fs::rename(&active, &prev) {
                let _ = fs::remove_dir_all(&staging);
                return Err(ModuleError::from_io("backup active module to .prev", e));
            }
        }
        if let Err(e) = fs::rename(&staging, &active) {
            if had_active {
                let _ = fs::rename(&prev, &active);
            }
            let _ = fs::remove_dir_all(&staging);
            return Err(ModuleError::from_io("activate staged module", e));
        }

        if let Err(check_err) = hello_check(&active) {
            // Automatic rollback to `.prev` (or remove a failed first install).
            let _ = fs::remove_dir_all(&active);
            if had_active {
                let _ = fs::rename(&prev, &active);
            }
            return Err(ModuleError::new(
                check_err.code,
                format!("hello check failed; rolled back: {}", check_err.message),
            ));
        }

        Ok(InstallReport {
            id: manifest.id.clone(),
            version: manifest.version.clone(),
            active_dir: active,
            prev_dir: had_active.then_some(prev),
            files_installed: payload.len(),
        })
    }

    /// Roll back `<root>/<id>` to `<root>/.prev/<id>`. The replaced package is
    /// moved under `.staging/<id>.failed` for inspection.
    pub fn rollback(&self, id: &str) -> Result<(), ModuleError> {
        if !is_valid_module_id(id) {
            return Err(ModuleError::einval(format!("invalid module id '{id}'")));
        }
        let active = self.root.join(id);
        let prev = self.root.join(".prev").join(id);
        if !prev.is_dir() {
            return Err(ModuleError::enoent(format!(
                "no previous package available for '{id}'"
            )));
        }
        let failed = self
            .root
            .join(".staging")
            .join(format!("{id}.failed"));
        if failed.exists() {
            let _ = fs::remove_dir_all(&failed);
        }
        let had_active = active.exists();
        if had_active {
            if let Some(parent) = failed.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| ModuleError::from_io("create staging dir", e))?;
            }
            fs::rename(&active, &failed)
                .map_err(|e| ModuleError::from_io("move active to failed", e))?;
        }
        if let Err(e) = fs::rename(&prev, &active) {
            if had_active {
                let _ = fs::rename(&failed, &active);
            }
            return Err(ModuleError::from_io("restore previous package", e));
        }
        Ok(())
    }
}
