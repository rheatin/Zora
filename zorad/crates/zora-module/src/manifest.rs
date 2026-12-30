//! Module manifest schema and strict validation.
//!
//! A manifest is the security contract between `zorad`'s fixed module broker and
//! an L1 (in-process) or L2 (out-of-process UDS) module. Paths are always relative
//! and confined below the module data root; read and write action sets are disjoint.

use std::collections::HashSet;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, ModuleError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModuleKind {
    L1,
    L2,
}

impl ModuleKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::L1 => "l1",
            Self::L2 => "l2",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModuleLimits {
    pub mem_mb: u64,
    pub rpc_timeout_ms: u64,
    pub job_timeout_ms: u64,
}

impl Default for ModuleLimits {
    fn default() -> Self {
        Self {
            mem_mb: 32,
            rpc_timeout_ms: 2_000,
            job_timeout_ms: 10_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleManifest {
    pub id: String,
    pub version: String,
    pub kind: ModuleKind,
    #[serde(default)]
    pub read_actions: Vec<String>,
    #[serde(default)]
    pub write_actions: Vec<String>,
    #[serde(default)]
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub ui_entry: Option<String>,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(default)]
    pub limits: ModuleLimits,
}

impl ModuleManifest {
    /// Canonical bytes that are signed by an Ed25519 module signature.
    /// All fields except `signature` are included; action lists are sorted so
    /// reordering does not invalidate an otherwise equivalent manifest.
    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut read = self.read_actions.clone();
        let mut write = self.write_actions.clone();
        let mut paths = self.allowed_paths.clone();
        read.sort();
        write.sort();
        paths.sort();
        let mut out = String::from("zora-module-v1\n");
        out.push_str(&format!("id={}\n", self.id));
        out.push_str(&format!("version={}\n", self.version));
        out.push_str(&format!("kind={}\n", self.kind.as_str()));
        out.push_str(&format!("read_actions={}\n", read.join(",")));
        out.push_str(&format!("write_actions={}\n", write.join(",")));
        out.push_str(&format!("allowed_paths={}\n", paths.join(",")));
        out.push_str(&format!(
            "ui_entry={}\n",
            self.ui_entry.as_deref().unwrap_or("")
        ));
        out.push_str(&format!("sha256={}\n", self.sha256.to_ascii_lowercase()));
        out.push_str(&format!("mem_mb={}\n", self.limits.mem_mb));
        out.push_str(&format!(
            "rpc_timeout_ms={}\n",
            self.limits.rpc_timeout_ms
        ));
        out.push_str(&format!(
            "job_timeout_ms={}\n",
            self.limits.job_timeout_ms
        ));
        out.into_bytes()
    }

    pub fn validate(&self) -> Result<(), ModuleError> {
        validate_manifest(self)
    }
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Safe module ID: lowercase ASCII alphanumerics plus `. _ -`, no `..`,
/// no path separators or whitespace, 1..=64 chars.
pub fn is_valid_module_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 64 || id.contains("..") {
        return false;
    }
    let mut bytes = id.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    if id.ends_with(['.', '-', '_']) {
        return false;
    }
    id.bytes().all(|b| {
        b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
    })
}

pub fn is_safe_version(version: &str) -> bool {
    if version.is_empty() || version.len() > 64 || version.contains("..") {
        return false;
    }
    let mut bytes = version.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphanumeric()) {
        return false;
    }
    version
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
}

pub fn is_safe_action(action: &str) -> bool {
    if action.is_empty() || action.len() > 64 || action.contains("..") {
        return false;
    }
    let mut bytes = action.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    action.bytes().all(|b| {
        b.is_ascii_lowercase()
            || b.is_ascii_digit()
            || matches!(b, b'.' | b'_' | b':' | b'-')
    })
}

/// Relative manifest/package path syntax check: no absolute paths, no `..`,
/// no `.` segments, no empty segments, no backslashes, quotes or control bytes.
pub fn is_safe_relative_path(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > 512 {
        return false;
    }
    if raw.contains('\\') || raw.contains("..") {
        return false;
    }
    if raw
        .chars()
        .any(|c| c.is_control() || matches!(c, '"' | '\'' | '\0'))
    {
        return false;
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return false;
    }
    for segment in raw.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return false;
        }
    }
    path.components().all(|c| matches!(c, Component::Normal(_)))
}

fn is_safe_ui_entry(raw: &str) -> bool {
    if !is_safe_relative_path(raw) {
        return false;
    }
    let lower = raw.to_ascii_lowercase();
    [".html", ".htm", ".js", ".mjs", ".css", ".svg", ".png", ".jpg", ".jpeg", ".webp"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn validate_action_list<'a>(
    list: &'a [String],
    field: &str,
) -> Result<HashSet<&'a str>, ModuleError> {
    if list.len() > 256 {
        return Err(ModuleError::einval(format!(
            "{field} must contain at most 256 actions"
        )));
    }
    let mut seen = HashSet::with_capacity(list.len());
    for action in list {
        if !is_safe_action(action) {
            return Err(ModuleError::einval(format!(
                "invalid action '{action}' in {field}"
            )));
        }
        if !seen.insert(action.as_str()) {
            return Err(ModuleError::einval(format!(
                "duplicate action '{action}' in {field}"
            )));
        }
    }
    Ok(seen)
}

/// Strict manifest validation. Returns `EINVAL` with a precise reason on failure.
pub fn validate_manifest(manifest: &ModuleManifest) -> Result<(), ModuleError> {
    if !is_valid_module_id(&manifest.id) {
        return Err(ModuleError::new(
            ErrorCode::Einval,
            format!("invalid module id '{}'", manifest.id),
        ));
    }
    if !is_safe_version(&manifest.version) {
        return Err(ModuleError::einval(format!(
            "invalid module version '{}'",
            manifest.version
        )));
    }
    let read = validate_action_list(&manifest.read_actions, "read_actions")?;
    let write = validate_action_list(&manifest.write_actions, "write_actions")?;
    for action in &write {
        if read.contains(action) {
            return Err(ModuleError::einval(format!(
                "read_actions and write_actions must be disjoint (overlap: '{action}')"
            )));
        }
    }
    if manifest.allowed_paths.len() > 128 {
        return Err(ModuleError::einval(
            "allowed_paths must contain at most 128 entries",
        ));
    }
    for raw in &manifest.allowed_paths {
        if !is_safe_relative_path(raw) {
            return Err(ModuleError::einval(format!(
                "invalid allowed_path '{raw}' (relative, no traversal)"
            )));
        }
    }
    if let Some(ui) = manifest.ui_entry.as_deref() {
        if !is_safe_ui_entry(ui) {
            return Err(ModuleError::einval(format!(
                "invalid ui_entry '{ui}'"
            )));
        }
    }
    if !is_hex64(&manifest.sha256) {
        return Err(ModuleError::einval(
            "sha256 must be exactly 64 hexadecimal characters",
        ));
    }
    if let Some(sig) = manifest.signature.as_deref() {
        if sig.is_empty()
            || sig.len() > 512
            || sig.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(ModuleError::einval("invalid module signature format"));
        }
    }
    if manifest.limits.mem_mb == 0 || manifest.limits.mem_mb > 4096 {
        return Err(ModuleError::einval("limits.mem_mb must be 1..=4096"));
    }
    if !(10..=60_000).contains(&manifest.limits.rpc_timeout_ms) {
        return Err(ModuleError::einval(
            "limits.rpc_timeout_ms must be 10..=60000",
        ));
    }
    if !(10..=600_000).contains(&manifest.limits.job_timeout_ms) {
        return Err(ModuleError::einval(
            "limits.job_timeout_ms must be 10..=600000",
        ));
    }
    Ok(())
}
