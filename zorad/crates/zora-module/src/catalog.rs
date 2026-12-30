//! Signed remote module catalog index (`index.json`) and semver compatibility helpers.
//!
//! `zorad` only fetches catalog indices over HTTPS when an administrator explicitly
//! triggers a refresh. Archives and indices are strictly validated before extraction
//! or installation.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::ModuleError;
use crate::manifest::{
    is_safe_version, is_valid_module_id, ModuleKind, ModuleScope,
};
use crate::verifier::{hex_decode, Ed25519Verifier};

pub const CATALOG_SCHEMA_VERSION: u32 = 1;
pub const MAX_CATALOG_BYTES: usize = 1024 * 1024;
pub const MAX_ARCHIVE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_UNPACKED_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_CATALOG_MODULES: usize = 256;
pub const SUPPORTED_ARCHES: [&str; 2] = ["x86_64", "aarch64"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogArchArtifact {
    pub url: String,
    pub archive_sha256: String,
    pub package_sha256: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub signature: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogModule {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub version: String,
    pub kind: ModuleKind,
    #[serde(default)]
    pub scope: ModuleScope,
    #[serde(default)]
    pub min_zorad_version: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub changelog: Option<String>,
    #[serde(default)]
    pub artifacts: BTreeMap<String, CatalogArchArtifact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogIndex {
    pub schema_version: u32,
    pub generated_at: u64,
    #[serde(default)]
    pub modules: Vec<CatalogModule>,
    #[serde(default)]
    pub signature: Option<String>,
}

impl CatalogIndex {
    /// Canonical length-prefixed bytes covered by the index Ed25519 signature.
    /// Modules are sorted by ID so serialization order never breaks verification.
    pub fn signing_bytes(&self) -> Vec<u8> {
        fn push_bytes(out: &mut Vec<u8>, label: &str, value: &[u8]) {
            out.extend_from_slice(label.as_bytes());
            out.push(b'\n');
            out.extend_from_slice(&(value.len() as u64).to_be_bytes());
            out.extend_from_slice(value);
        }
        let mut out = Vec::new();
        push_bytes(&mut out, "zora-catalog-v1", b"");
        push_bytes(
            &mut out,
            "schema_version",
            self.schema_version.to_string().as_bytes(),
        );
        push_bytes(
            &mut out,
            "generated_at",
            self.generated_at.to_string().as_bytes(),
        );
        let mut mods: Vec<&CatalogModule> = self.modules.iter().collect();
        mods.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        push_bytes(&mut out, "module_count", mods.len().to_string().as_bytes());
        for m in mods {
            push_bytes(&mut out, "id", m.id.as_bytes());
            push_bytes(&mut out, "name", m.name.as_bytes());
            push_bytes(&mut out, "description", m.description.as_bytes());
            push_bytes(&mut out, "version", m.version.as_bytes());
            push_bytes(&mut out, "kind", m.kind.as_str().as_bytes());
            push_bytes(&mut out, "scope", m.scope.as_str().as_bytes());
            push_bytes(
                &mut out,
                "min_zorad_version",
                m.min_zorad_version.as_deref().unwrap_or("").as_bytes(),
            );
            push_bytes(
                &mut out,
                "homepage",
                m.homepage.as_deref().unwrap_or("").as_bytes(),
            );
            push_bytes(
                &mut out,
                "changelog",
                m.changelog.as_deref().unwrap_or("").as_bytes(),
            );
            push_bytes(
                &mut out,
                "artifact_count",
                m.artifacts.len().to_string().as_bytes(),
            );
            for (arch, art) in &m.artifacts {
                push_bytes(&mut out, "arch", arch.as_bytes());
                push_bytes(&mut out, "url", art.url.as_bytes());
                push_bytes(
                    &mut out,
                    "archive_sha256",
                    art.archive_sha256.to_ascii_lowercase().as_bytes(),
                );
                push_bytes(
                    &mut out,
                    "package_sha256",
                    art.package_sha256.to_ascii_lowercase().as_bytes(),
                );
                push_bytes(
                    &mut out,
                    "size_bytes",
                    art.size_bytes.to_string().as_bytes(),
                );
                push_bytes(
                    &mut out,
                    "artifact_sig",
                    art.signature.as_deref().unwrap_or("").as_bytes(),
                );
            }
        }
        out
    }

    pub fn validate(&self) -> Result<(), ModuleError> {
        validate_catalog(self)
    }

    pub fn verify_signature(&self, verifier: &Ed25519Verifier) -> Result<(), ModuleError> {
        let sig_hex = self
            .signature
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ModuleError::esignature("catalog index is unsigned"))?;
        let sig = hex_decode(sig_hex)?;
        verifier.verify_raw(&self.signing_bytes(), &sig)
    }
}

fn is_hex64_lower(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn is_safe_https_url(raw: &str) -> bool {
    let s = raw.trim();
    if !s.starts_with("https://") || s.len() > 1024 {
        return false;
    }
    if s.chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '\\'))
    {
        return false;
    }
    let rest = &s["https://".len()..];
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && !host.contains('@')
}

fn is_clean_text(s: &str, max_len: usize) -> bool {
    s.len() <= max_len && !s.chars().any(|c| c.is_control())
}

pub fn validate_catalog(index: &CatalogIndex) -> Result<(), ModuleError> {
    if index.schema_version != CATALOG_SCHEMA_VERSION {
        return Err(ModuleError::einval(format!(
            "unsupported catalog schema_version {} (expected {CATALOG_SCHEMA_VERSION})",
            index.schema_version
        )));
    }
    if index.generated_at == 0 {
        return Err(ModuleError::einval("catalog generated_at must be non-zero"));
    }
    if index.modules.len() > MAX_CATALOG_MODULES {
        return Err(ModuleError::einval(format!(
            "catalog exceeds {MAX_CATALOG_MODULES} modules"
        )));
    }
    if let Some(sig) = index.signature.as_deref() {
        if sig.is_empty() || sig.len() > 256 || sig.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(ModuleError::einval("invalid catalog signature format"));
        }
    }
    let mut seen_ids = HashSet::with_capacity(index.modules.len());
    for m in &index.modules {
        if !is_valid_module_id(&m.id) {
            return Err(ModuleError::einval(format!(
                "invalid catalog module id '{}'",
                m.id
            )));
        }
        if !seen_ids.insert(m.id.as_str()) {
            return Err(ModuleError::einval(format!(
                "duplicate catalog module id '{}'",
                m.id
            )));
        }
        if m.name.trim().is_empty() || !is_clean_text(&m.name, 80) {
            return Err(ModuleError::einval(format!(
                "invalid catalog module name for '{}'",
                m.id
            )));
        }
        if !is_clean_text(&m.description, 280) {
            return Err(ModuleError::einval(format!(
                "invalid catalog description for '{}'",
                m.id
            )));
        }
        if m.kind != ModuleKind::L2 {
            return Err(ModuleError::einval(format!(
                "catalog module '{}' must be kind 'l2'",
                m.id
            )));
        }
        if !is_safe_version(&m.version) {
            return Err(ModuleError::einval(format!(
                "invalid catalog version '{}' for '{}'",
                m.version, m.id
            )));
        }
        if let Some(min_v) = m.min_zorad_version.as_deref() {
            if !is_safe_version(min_v) {
                return Err(ModuleError::einval(format!(
                    "invalid min_zorad_version '{min_v}' for '{}'",
                    m.id
                )));
            }
        }
        if let Some(hp) = m.homepage.as_deref() {
            if !hp.is_empty() && !is_safe_https_url(hp) {
                return Err(ModuleError::einval(format!(
                    "invalid homepage URL for '{}'",
                    m.id
                )));
            }
        }
        if let Some(cl) = m.changelog.as_deref() {
            if cl.len() > 2048 || cl.chars().any(|c| c.is_control() && c != '\n') {
                return Err(ModuleError::einval(format!(
                    "invalid changelog for '{}'",
                    m.id
                )));
            }
        }
        if m.artifacts.is_empty() {
            return Err(ModuleError::einval(format!(
                "catalog module '{}' has no artifacts",
                m.id
            )));
        }
        for (arch, art) in &m.artifacts {
            if !SUPPORTED_ARCHES.contains(&arch.as_str()) {
                return Err(ModuleError::einval(format!(
                    "unsupported arch '{arch}' for '{}'",
                    m.id
                )));
            }
            if !is_safe_https_url(&art.url) {
                return Err(ModuleError::einval(format!(
                    "artifact URL for '{}/{}' must be valid https://",
                    m.id, arch
                )));
            }
            if !is_hex64_lower(&art.archive_sha256) {
                return Err(ModuleError::einval(format!(
                    "archive_sha256 for '{}/{}' must be 64 lowercase hex chars",
                    m.id, arch
                )));
            }
            if !is_hex64_lower(&art.package_sha256) {
                return Err(ModuleError::einval(format!(
                    "package_sha256 for '{}/{}' must be 64 lowercase hex chars",
                    m.id, arch
                )));
            }
            if art.size_bytes == 0 || art.size_bytes > MAX_ARCHIVE_BYTES {
                return Err(ModuleError::einval(format!(
                    "size_bytes for '{}/{}' must be 1..={MAX_ARCHIVE_BYTES}",
                    m.id, arch
                )));
            }
            if let Some(sig) = art.signature.as_deref() {
                if sig.is_empty() || sig.len() > 256 || sig.chars().any(|c| c.is_control() || c.is_whitespace()) {
                    return Err(ModuleError::einval(format!(
                        "invalid artifact signature format for '{}/{}'",
                        m.id, arch
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Parse a semver core triple `(major, minor, patch)` plus optional pre-release tag.
fn parse_semver(raw: &str) -> Option<(u64, u64, u64, Option<&str>)> {
    let s = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let no_build = s.split('+').next()?;
    let (core, pre) = match no_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (no_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, pre))
}

/// Compare two semver strings; pre-release versions rank below their release.
pub fn compare_semver(a: &str, b: &str) -> Option<Ordering> {
    let (amaj, amin, apat, apre) = parse_semver(a)?;
    let (bmaj, bmin, bpat, bpre) = parse_semver(b)?;
    let ord = (amaj, amin, apat).cmp(&(bmaj, bmin, bpat));
    if ord != Ordering::Equal {
        return Some(ord);
    }
    match (apre, bpre) {
        (None, None) => Some(Ordering::Equal),
        (None, Some(_)) => Some(Ordering::Greater),
        (Some(_), None) => Some(Ordering::Less),
        (Some(ap), Some(bp)) => Some(ap.cmp(bp)),
    }
}

/// Check whether `current_zorad_version` satisfies `min_zorad_version`.
pub fn is_zorad_compatible(current_zorad_version: &str, min_zorad_version: Option<&str>) -> bool {
    let Some(min_v) = min_zorad_version.filter(|s| !s.trim().is_empty()) else {
        return true;
    };
    match compare_semver(current_zorad_version, min_v) {
        Some(Ordering::Greater | Ordering::Equal) => true,
        Some(Ordering::Less) => false,
        None => false,
    }
}
