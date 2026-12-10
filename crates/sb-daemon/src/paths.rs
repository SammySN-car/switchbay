use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use directories::BaseDirs;
use sb_ipc::payload::{PayloadError, PayloadManifest, verify_payload_dir};
use sb_ipc::security::{
    SecurityError, create_dir_user_only, current_user_sid, random_token_bytes, write_file_user_only,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PathsError {
    #[error("cannot resolve %LOCALAPPDATA%")]
    NoLocalAppData,
    #[error("security/ACL error: {0}")]
    Security(#[from] SecurityError),
    #[error("payload verification failed: {0}")]
    Payload(#[from] PayloadError),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Resolved data directory tree (`<data>` = `%LOCALAPPDATA%\Switchbay`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchbayPaths {
    pub data_dir: PathBuf,
}

impl SwitchbayPaths {
    /// Resolves `FOLDERID_LocalAppData\Switchbay`, with `SWITCHBAY_DATA_DIR` available in debug builds.
    ///
    /// # Errors
    /// Returns [`PathsError::NoLocalAppData`] if neither is available.
    pub fn resolve() -> Result<Self, PathsError> {
        #[cfg(debug_assertions)]
        if let Ok(override_dir) = std::env::var("SWITCHBAY_DATA_DIR")
            && !override_dir.trim().is_empty()
        {
            return Ok(Self {
                data_dir: PathBuf::from(override_dir),
            });
        }
        let base = BaseDirs::new().ok_or(PathsError::NoLocalAppData)?;
        Ok(Self {
            data_dir: base.data_local_dir().join("Switchbay"),
        })
    }

    #[must_use]
    pub fn from_data_dir(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }

    #[must_use]
    pub fn config_path(&self) -> PathBuf {
        self.data_dir.join("config.toml")
    }

    #[must_use]
    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("switchbay.db")
    }

    #[must_use]
    pub fn bin_dir(&self) -> PathBuf {
        self.data_dir.join("bin")
    }

    #[must_use]
    pub fn bin_version_dir(&self, version: &str) -> PathBuf {
        self.bin_dir().join(version)
    }

    #[must_use]
    pub fn run_dir(&self) -> PathBuf {
        self.data_dir.join("run")
    }

    #[must_use]
    pub fn daemon_json_path(&self) -> PathBuf {
        self.run_dir().join("daemon.json")
    }

    #[must_use]
    pub fn sessions_run_dir(&self) -> PathBuf {
        self.run_dir().join("sessions")
    }

    #[must_use]
    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir.join("cache")
    }

    #[must_use]
    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }

    #[must_use]
    pub fn scrollback_dir(&self) -> PathBuf {
        self.data_dir.join("scrollback")
    }

    #[must_use]
    pub fn profiles_dir(&self) -> PathBuf {
        self.data_dir.join("profiles")
    }

    #[must_use]
    pub fn cx_dir(&self) -> PathBuf {
        self.data_dir.join("cx")
    }

    /// Creates `<data>` and all standard subdirectories with user-only ACL `D:P(A;OICI;FA;;;<sid>)`.
    ///
    /// # Errors
    /// Returns [`PathsError`] if directory creation or ACL application fails.
    pub fn bootstrap_dirs(&self) -> Result<(), PathsError> {
        let dirs = [
            self.data_dir.clone(),
            self.bin_dir(),
            self.run_dir(),
            self.sessions_run_dir(),
            self.cache_dir(),
            self.logs_dir(),
            self.scrollback_dir(),
            self.profiles_dir(),
            self.cx_dir(),
        ];
        for dir in &dirs {
            create_dir_user_only(dir)?;
        }
        Ok(())
    }

    /// Writes `<data>\run\daemon.json` with user-only ACL `D:P(A;;FA;;;<sid>)`.
    ///
    /// # Errors
    /// Returns [`PathsError`] on serialization or write/ACL failure.
    pub fn write_daemon_json(&self, meta: &DaemonMetadata) -> Result<(), PathsError> {
        create_dir_user_only(&self.run_dir())?;
        let json = serde_json::to_vec_pretty(meta)?;
        write_file_user_only(&self.daemon_json_path(), &json)?;
        Ok(())
    }

    /// Reads `<data>\run\daemon.json`.
    ///
    /// # Errors
    /// Returns [`PathsError`] if reading or parsing fails.
    pub fn read_daemon_json(&self) -> Result<DaemonMetadata, PathsError> {
        let bytes = std::fs::read(self.daemon_json_path())?;
        Ok(serde_json::from_slice(&bytes)?)
    }
}

/// Contents of `<data>\run\daemon.json` ([`10 §6`](../../../docs/10-data-model.md#6-file-locations)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonMetadata {
    pub pid: u32,
    pub version: String,
    pub protocol_version: String,
    pub pipe: String,
    pub token: String,
    pub started_at: i64,
}

impl DaemonMetadata {
    /// Generates a fresh 32-byte base64url (43-char, no padding) pipe token via `BCryptGenRandom`.
    ///
    /// # Errors
    /// Returns [`PathsError::Security`] if CSPRNG fails.
    pub fn generate_token() -> Result<String, PathsError> {
        let bytes = random_token_bytes::<32>()?;
        Ok(URL_SAFE_NO_PAD.encode(bytes))
    }

    /// Returns the per-user pipe name `\\.\pipe\switchbay-<user-sid>`.
    ///
    /// # Errors
    /// Returns [`PathsError::Security`] if SID resolution fails.
    pub fn user_pipe_name() -> Result<String, PathsError> {
        let sid = current_user_sid()?;
        Ok(format!(r"\\.\pipe\switchbay-{sid}"))
    }
}

/// Verifies the daemon's own payload directory against `payload-manifest.json` (SC-H08).
///
/// # Errors
/// Returns [`PathsError::Payload`] if any file is missing or its SHA-256 differs.
pub fn verify_daemon_payload(
    bin_dir: &Path,
    expected_manifest: Option<&PayloadManifest>,
) -> Result<PayloadManifest, PathsError> {
    let disk_manifest = PayloadManifest::read_from_dir(bin_dir)?;
    if let Some(expected) = expected_manifest
        && disk_manifest != *expected
    {
        return Err(PathsError::Payload(PayloadError::Tampered {
            file: sb_ipc::payload::PAYLOAD_MANIFEST_FILE.to_string(),
            expected: expected.version.clone(),
            actual: disk_manifest.version,
        }));
    }
    verify_payload_dir(bin_dir, &disk_manifest)?;
    Ok(disk_manifest)
}
