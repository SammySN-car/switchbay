//! Per-session runtime directory `<run>\sessions\<ses_id>\` (`04 §9`): `hook.json`,
//! `launch.json`, user-only DACL, deletion 24 h after the run ends or the session is removed.

use std::collections::HashSet;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use sb_ipc::security::{SecurityError, create_dir_user_only, write_file_user_only};
use serde::Serialize;
use serde_json::Value;

/// Runtime dirs are kept this long after their run ended or the session was removed (`10 §5`).
pub const RUNTIME_DIR_TTL_MS: i64 = 24 * 60 * 60 * 1000;

/// Marker file holding the epoch-ms time the last run ended or the session was removed.
pub const ENDED_MARKER: &str = "ended-at";

/// `hook.json`, read by `switchbay-hook.exe` (`04 §9`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookConfig {
    pub session_id: String,
    pub run_id: String,
    pub agent: String,
    /// `http://127.0.0.1:<port>/v1/<nonce>`; `None` while the run has no hook receiver.
    pub endpoint: Option<String>,
    pub statusline_chain: Option<Value>,
    pub title_chain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_timeout_s: Option<u64>,
    pub strip_keys: Vec<String>,
    pub daemon_pid: u32,
}

/// `launch.json`: what was launched, for diagnostics; env **names** only, the prompt redacted.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRecord {
    pub session_id: String,
    pub run_id: String,
    pub program: String,
    pub command_line: String,
    pub cwd: String,
    /// `ConsoleHost::kind_str()`: `openconsole` | `inbox`.
    pub host: String,
    pub launch_mode: String,
    pub env_names: Vec<String>,
    pub credential_env_stripped: Vec<String>,
    pub credential_env_kept: Vec<String>,
    pub started_at: i64,
}

/// `<sessions_run_dir>\<session_id>`, created with the user-only DACL.
///
/// # Errors
/// Returns [`SecurityError`] when the directory or its DACL cannot be created.
pub fn create(sessions_run_dir: &Path, session_id: &str) -> Result<PathBuf, SecurityError> {
    let dir = sessions_run_dir.join(session_id);
    create_dir_user_only(&dir)?;
    // A new run makes the directory current again.
    let _ = std::fs::remove_file(dir.join(ENDED_MARKER));
    Ok(dir)
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), SecurityError> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| SecurityError::Io(std::io::Error::other(e.to_string())))?;
    write_file_user_only(path, &bytes)
}

/// Writes `<dir>\hook.json`.
///
/// # Errors
/// Returns [`SecurityError`] on write failure.
pub fn write_hook_json(dir: &Path, cfg: &HookConfig) -> Result<PathBuf, SecurityError> {
    let path = dir.join("hook.json");
    write_json(&path, cfg)?;
    Ok(path)
}

/// Writes `<dir>\launch.json`.
///
/// # Errors
/// Returns [`SecurityError`] on write failure.
pub fn write_launch_json(dir: &Path, rec: &LaunchRecord) -> Result<(), SecurityError> {
    write_json(&dir.join("launch.json"), rec)
}

/// Records that the run ended (or the session was removed) at `at_ms`; the sweep deletes the
/// directory [`RUNTIME_DIR_TTL_MS`] later.
pub fn mark_ended(sessions_run_dir: &Path, session_id: &str, at_ms: i64) {
    let dir = sessions_run_dir.join(session_id);
    if dir.is_dir() {
        let _ = write_file_user_only(&dir.join(ENDED_MARKER), at_ms.to_string().as_bytes());
    }
}

fn ended_at(dir: &Path) -> Option<i64> {
    if let Ok(text) = std::fs::read_to_string(dir.join(ENDED_MARKER)) {
        return text.trim().parse().ok();
    }
    // No marker: the daemon that owned the run is gone (crash); use the directory's age.
    let modified = std::fs::metadata(dir).ok()?.modified().ok()?;
    let ms = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    i64::try_from(ms).ok()
}

/// Deletes runtime dirs of sessions not in `live` whose run ended or which were removed at
/// least [`RUNTIME_DIR_TTL_MS`] before `now_ms`. Returns the deleted directories.
#[must_use]
pub fn sweep<S: BuildHasher>(
    sessions_run_dir: &Path,
    live: &HashSet<String, S>,
    now_ms: i64,
) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(sessions_run_dir) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !path.is_dir() || live.contains(&name) {
            continue;
        }
        let expired = ended_at(&path).is_some_and(|at| now_ms - at >= RUNTIME_DIR_TTL_MS);
        if expired && std::fs::remove_dir_all(&path).is_ok() {
            removed.push(path);
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{ENDED_MARKER, HookConfig, RUNTIME_DIR_TTL_MS, create, mark_ended, sweep};

    #[test]
    fn sweep_keeps_live_and_recent_dirs_and_deletes_expired_ones() {
        let tmp = tempfile::Builder::new()
            .prefix("sb-c09-runtime-")
            .tempdir()
            .expect("temp dir");
        let root = tmp.path();
        let now = 10 * RUNTIME_DIR_TTL_MS;
        for id in ["ses_live", "ses_recent", "ses_old"] {
            let dir = create(root, id).expect("create runtime dir");
            super::write_hook_json(
                &dir,
                &HookConfig {
                    session_id: id.to_string(),
                    run_id: "run_x".to_string(),
                    agent: "generic".to_string(),
                    endpoint: None,
                    statusline_chain: None,
                    title_chain: None,
                    permission_timeout_s: None,
                    strip_keys: Vec::new(),
                    daemon_pid: 1,
                },
            )
            .expect("hook.json");
        }
        mark_ended(root, "ses_live", now - 2 * RUNTIME_DIR_TTL_MS);
        mark_ended(root, "ses_recent", now - RUNTIME_DIR_TTL_MS + 1);
        mark_ended(root, "ses_old", now - RUNTIME_DIR_TTL_MS);
        let live: HashSet<String> = ["ses_live".to_string()].into();
        let removed = sweep(root, &live, now);
        assert_eq!(removed, vec![root.join("ses_old")]);
        assert!(root.join("ses_live").is_dir());
        assert!(root.join("ses_recent").join(ENDED_MARKER).is_file());

        // A new run clears the marker.
        create(root, "ses_recent").expect("re-create");
        assert!(!root.join("ses_recent").join(ENDED_MARKER).exists());
    }
}
