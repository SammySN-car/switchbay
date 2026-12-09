//! Invocation argv/env/cwd recorder for fake agent CLI binaries.

use crate::TestkitError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Captured CLI invocation metadata written by fake agent binaries.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InvocationRecord {
    /// Canonical fake binary identifier (e.g. `fake-claude`, `fake-codex`).
    pub binary: String,
    /// Arguments passed after `argv[0]`.
    pub argv: Vec<String>,
    /// Working directory of the spawned process.
    pub cwd: String,
    /// OS process ID.
    pub pid: u32,
    /// Snapshot of inherited environment variables.
    pub env: BTreeMap<String, String>,
}

/// Captures the current process's argv/cwd/env and writes it to `SWITCHBAY_RECORD_FILE` and/or `SWITCHBAY_RECORD_DIR`.
///
/// # Errors
/// Returns [`TestkitError`] if writing the JSON record fails.
pub fn record_invocation_if_requested(binary: &str, argv: &[String]) -> Result<(), TestkitError> {
    let record_file = std::env::var_os("SWITCHBAY_RECORD_FILE").map(PathBuf::from);
    let record_dir = std::env::var_os("SWITCHBAY_RECORD_DIR").map(PathBuf::from);
    if record_file.is_none() && record_dir.is_none() {
        return Ok(());
    }

    let cwd = std::env::current_dir()?.to_string_lossy().into_owned();
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let rec = InvocationRecord {
        binary: binary.to_string(),
        argv: argv.to_vec(),
        cwd,
        pid: std::process::id(),
        env,
    };
    let json = serde_json::to_vec_pretty(&rec)
        .map_err(|e| TestkitError::Parse(format!("serialize invocation record: {e}")))?;

    if let Some(path) = record_file {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, &json)?;
    }

    if let Some(dir) = record_dir {
        std::fs::create_dir_all(&dir)?;
        let per_pid = dir.join(format!("{}-{}.json", binary, rec.pid));
        std::fs::write(per_pid, &json)?;
    }

    Ok(())
}
