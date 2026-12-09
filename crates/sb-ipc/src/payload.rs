//! Shared `payload-manifest.json` verification for SC-H08.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::security::{SecurityError, sha256_file_hex};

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
