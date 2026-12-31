//! Shared `payload-manifest.json` verification for SC-H08.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::security::{SecurityError, create_dir_user_only, sha256_file_hex, write_file_user_only};

pub const PAYLOAD_MANIFEST_FILE: &str = "payload-manifest.json";

#[derive(Debug, Error)]
pub enum PayloadError {
    #[error("payload manifest missing or unreadable: {0}")]
    ManifestIo(String),
    #[error("payload manifest invalid JSON: {0}")]
    ManifestParse(String),
    #[error("payload file `{file}` missing in {dir}")]
    MissingFile { dir: String, file: String },
    #[error(
        "Switchbay files were modified; reinstall (tampered `{file}`: expected {expected}, got {actual})"
    )]
    Tampered {
        file: String,
        expected: String,
        actual: String,
    },
    #[error("security error: {0}")]
    Security(#[from] SecurityError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Embedded or on-disk `payload-manifest.json` mapping file name -> lowercase SHA-256 hex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PayloadManifest {
    pub version: String,
    pub files: BTreeMap<String, String>,
}

impl PayloadManifest {
    /// Parses `payload-manifest.json` from bytes.
    ///
    /// # Errors
    /// Returns [`PayloadError::ManifestParse`] if JSON is malformed.
    pub fn from_json_str(s: &str) -> Result<Self, PayloadError> {
        serde_json::from_str(s).map_err(|e| PayloadError::ManifestParse(e.to_string()))
    }

    /// Reads and parses `<dir>\payload-manifest.json`.
    ///
    /// # Errors
    /// Returns [`PayloadError`] if reading or parsing fails.
    pub fn read_from_dir(dir: &Path) -> Result<Self, PayloadError> {
        let path = dir.join(PAYLOAD_MANIFEST_FILE);
        let text =
            std::fs::read_to_string(&path).map_err(|e| PayloadError::ManifestIo(e.to_string()))?;
        Self::from_json_str(&text)
    }
}

/// Verifies every file in `manifest.files` inside `dir` against its expected SHA-256.
///
/// # Errors
/// Returns [`PayloadError::MissingFile`] or [`PayloadError::Tampered`] on mismatch.
pub fn verify_payload_dir(dir: &Path, manifest: &PayloadManifest) -> Result<(), PayloadError> {
    for (name, expected_sha) in &manifest.files {
        let file_path = dir.join(name);
        if !file_path.is_file() {
            return Err(PayloadError::MissingFile {
                dir: dir.display().to_string(),
                file: name.clone(),
            });
        }
        let actual = sha256_file_hex(&file_path)?;
        if !actual.eq_ignore_ascii_case(expected_sha) {
            return Err(PayloadError::Tampered {
                file: name.clone(),
                expected: expected_sha.clone(),
                actual,
            });
        }
    }
    Ok(())
}

/// Ensures `<data>\bin\<version>\` exists with all files matching `embedded_manifest`.
///
/// Per SC-H08 (`docs/16-runtime-self-checks.md`):
/// - If `<data>\bin\<version>\` already verifies against `embedded_manifest`, returns it.
/// - Otherwise copies the payload from `install_dir` (once) and re-verifies; if still bad or
///   `install_dir` is tampered, refuses with [`PayloadError::Tampered`].
///
/// # Errors
/// Returns [`PayloadError`] if files are missing or fail SHA-256 verification.
pub fn ensure_versioned_payload(
    install_dir: &Path,
    data_bin_dir: &Path,
    embedded_manifest: &PayloadManifest,
) -> Result<PathBuf, PayloadError> {
    let version_dir = data_bin_dir.join(&embedded_manifest.version);

    if version_dir.is_dir() && verify_manifest_and_dir(&version_dir, embedded_manifest).is_ok() {
        return Ok(version_dir);
    }

    // Re-copy from `install_dir` once after checking `install_dir` itself against embedded_manifest.
    verify_payload_dir(install_dir, embedded_manifest)?;
    create_dir_user_only(data_bin_dir)?;
    create_dir_user_only(&version_dir)?;

    for file_name in embedded_manifest.files.keys() {
        let src = install_dir.join(file_name);
        let bytes = std::fs::read(&src)?;
        write_file_user_only(&version_dir.join(file_name), &bytes)?;
    }

    let manifest_bytes = serde_json::to_vec_pretty(embedded_manifest)
        .map_err(|e| PayloadError::ManifestParse(e.to_string()))?;
    write_file_user_only(&version_dir.join(PAYLOAD_MANIFEST_FILE), &manifest_bytes)?;

    verify_manifest_and_dir(&version_dir, embedded_manifest)?;
    Ok(version_dir)
}

fn verify_manifest_and_dir(
    dir: &Path,
    embedded_manifest: &PayloadManifest,
) -> Result<(), PayloadError> {
    let on_disk = PayloadManifest::read_from_dir(dir)?;
    if on_disk != *embedded_manifest {
        return Err(PayloadError::Tampered {
            file: PAYLOAD_MANIFEST_FILE.to_string(),
            expected: embedded_manifest.version.clone(),
            actual: on_disk.version,
        });
    }
    verify_payload_dir(dir, embedded_manifest)
}
