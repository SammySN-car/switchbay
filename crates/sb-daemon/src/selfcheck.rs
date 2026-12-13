//! Runtime self-check cache, state change notes, and `agents.list` capability merge (`docs/16-runtime-self-checks.md`, `C-28`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sb_ipc::security::write_file_user_only;
use sb_protocol::{AgentId, CapabilityStatus, SelfCheckStatus, TimelineEventKind};
use sb_store::{Store, WriteOp};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Cache scope corresponding to `<data>\cache\<scope>-caps.json` (`16 §1.3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SelfCheckScope {
    Host,
    Claude,
    Codex,
    Gemini,
    Agy,
}

impl SelfCheckScope {
    /// Returns lowercase scope filename stem (`host`, `claude`, `codex`, `gemini`, `agy`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
            Self::Agy => "agy",
        }
    }

    /// Returns all supported cache scopes.
    #[must_use]
    pub const fn all() -> [Self; 5] {
        [
            Self::Host,
            Self::Claude,
            Self::Codex,
            Self::Gemini,
            Self::Agy,
        ]
    }
}

#[derive(Debug, Error)]
pub enum SelfCheckError {
    #[error("I/O error on capability cache: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error on capability cache: {0}")]
    Json(#[from] serde_json::Error),
    #[error("ACL error writing capability cache: {0}")]
    Security(#[from] sb_ipc::security::SecurityError),
}

/// Cached flag entry per version (`{"<version>":{"<flag>":true|false|null,"checkedAt":<ms>}}`, `16 §1.3`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VersionCaps {
    #[serde(rename = "checkedAt")]
    pub checked_at: i64,
    #[serde(flatten)]
    pub flags: BTreeMap<String, Option<bool>>,
}

/// On-disk capability cache file for a single [`SelfCheckScope`].
pub type ScopeCapsFile = BTreeMap<String, VersionCaps>;

#[derive(Debug, Clone)]
struct RunObservation {
    run_id: Option<String>,
    version: String,
    value: Option<bool>,
}

/// Thread-safe in-memory view backed by `<cache_dir>\<scope>-caps.json`.
#[derive(Debug, Clone)]
pub struct SelfCheckCache {
    cache_dir: PathBuf,
    scopes: BTreeMap<SelfCheckScope, ScopeCapsFile>,
    last_osc_handshake: BTreeMap<Option<String>, RunObservation>,
}

impl SelfCheckCache {
    /// Loads existing `<scope>-caps.json` files from `cache_dir` (missing/corrupt falls back to empty).
    #[must_use]
    pub fn load(cache_dir: &Path) -> Self {
        let mut scopes = BTreeMap::new();
        for scope in SelfCheckScope::all() {
            let path = Self::file_path(cache_dir, scope);
            let parsed = std::fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<ScopeCapsFile>(&bytes).ok())
                .unwrap_or_default();
            scopes.insert(scope, parsed);
        }
        Self::from_scopes(cache_dir, scopes)
    }

    pub(crate) fn from_scopes(
        cache_dir: &Path,
        scopes: BTreeMap<SelfCheckScope, ScopeCapsFile>,
    ) -> Self {
        Self {
            cache_dir: cache_dir.to_path_buf(),
            scopes,
            last_osc_handshake: BTreeMap::new(),
        }
    }

    /// Returns exact file path `<cache_dir>\<scope>-caps.json`.
    #[must_use]
    pub fn file_path(cache_dir: &Path, scope: SelfCheckScope) -> PathBuf {
        cache_dir.join(format!("{}-caps.json", scope.as_str()))
    }

    /// Reads cached flag value for `(scope, version, flag)`:
    /// `None` if no entry for `version` OR flag is unset/null (`pending_check`).
    #[must_use]
    pub fn flag(&self, scope: SelfCheckScope, version: &str, flag: &str) -> Option<bool> {
        self.scopes
            .get(&scope)
            .and_then(|file| file.get(version))
            .and_then(|entry| entry.flags.get(flag))
            .and_then(|opt| *opt)
    }

    /// Maps a flag lookup to [`SelfCheckStatus`].
    #[must_use]
    pub fn check_result(
        &self,
        scope: SelfCheckScope,
        version: &str,
        flag: &str,
        pass_when: bool,
    ) -> SelfCheckStatus {
        match self.flag(scope, version, flag) {
            None => SelfCheckStatus::PendingCheck,
            Some(v) if v == pass_when => SelfCheckStatus::Pass,
            Some(_) => SelfCheckStatus::Fallback,
        }
    }

    /// Returns full raw JSON snapshot of a scope file (`diag.collect`, `16 §1.6`).
    #[must_use]
    pub fn scope_file(&self, scope: SelfCheckScope) -> ScopeCapsFile {
        self.scopes.get(&scope).cloned().unwrap_or_default()
    }

    /// Records a check flag decision under `(scope, version)` and persists atomically (`16 §1.3`).
    ///
    /// Failed `SC-H03` handshakes are per-run observations and do not update the cache (`16 §1.4`).
    /// When the decision changes, logs with `check_id` and emits a daemon timeline `note` event (`16 §1.5`).
    ///
    /// # Errors
    /// Returns [`SelfCheckError`] if serialization or user-only file write fails.
    #[allow(clippy::too_many_arguments)]
    pub fn record_flag(
        &mut self,
        scope: SelfCheckScope,
        version: &str,
        check_id: &str,
        flag: &str,
        value: Option<bool>,
        now_ms: i64,
        session_id: Option<&str>,
        run_id: Option<&str>,
        store: Option<&Store>,
    ) -> Result<bool, SelfCheckError> {
        let per_run = scope == SelfCheckScope::Host && check_id == "SC-H03";
        let previous_cached = self.flag(scope, version, flag);
        if !per_run || value != Some(false) {
            let mut file = self.scope_file(scope);
            let entry = file.entry(version.to_string()).or_default();
            entry.checked_at = now_ms;
            entry.flags.insert(flag.to_string(), value);

            std::fs::create_dir_all(&self.cache_dir)?;
            let json = serde_json::to_vec_pretty(&file)?;
            write_file_user_only(&Self::file_path(&self.cache_dir, scope), &json)?;
            self.scopes.insert(scope, file);
        }

        // Keep the latest observation per session for note and log de-duplication only.
        let prev = if per_run {
            self.last_osc_handshake
                .insert(
                    session_id.map(str::to_owned),
                    RunObservation {
                        run_id: run_id.map(str::to_owned),
                        version: version.to_owned(),
                        value,
                    },
                )
                .filter(|previous| {
                    previous.run_id.as_deref() == run_id && previous.version == version
                })
                .and_then(|previous| previous.value)
        } else {
            previous_cached
        };

        let changed = prev != value;
        if changed {
            tracing::info!(
                event = "self_check",
                check_id = check_id,
                source = scope.as_str(),
                version = version,
                state = match value {
                    Some(true) => "true",
                    Some(false) => "false",
                    None => "null",
                },
                session_id = session_id.unwrap_or(""),
                run_id = run_id.unwrap_or(""),
                "runtime self-check state changed"
            );

            if let (Some(st), Some(sid)) = (store, session_id) {
                let summary = format!(
                    "{check_id}: {flag}={}",
                    match value {
                        Some(true) => "true",
                        Some(false) => "false",
                        None => "pending_check",
                    }
                );
                let _ = st.writer().try_send(WriteOp::AppendTimeline {
                    session_id: sid.to_string(),
                    run_id: run_id.map(str::to_string),
                    at: now_ms,
                    kind: TimelineEventKind::Note,
                    source: "daemon".to_string(),
                    summary,
                    data_json: Some(
                        serde_json::json!({
                            "checkId": check_id,
                            "scope": scope.as_str(),
                            "flag": flag,
                            "value": value,
                        })
                        .to_string(),
                    ),
                });
            }
        }
        Ok(changed)
    }
}

/// Records the once-per-daemon console host result (`SC-H01`) and the passthrough state
/// (`SC-H02`) under the pinned `OpenConsole` version in `host-caps.json` (`16 §1.3`, `16 §2`).
///
/// # Errors
/// Returns [`SelfCheckError`] if the cache file cannot be written.
pub fn record_host_selection(
    cache: &mut SelfCheckCache,
    host: &sb_pty::HostSelection,
    now_ms: i64,
    store: Option<&Store>,
) -> Result<(), SelfCheckError> {
    let version = sb_pty::host::OPENCONSOLE_VERSION;
    cache.record_flag(
        SelfCheckScope::Host,
        version,
        "SC-H01",
        "openconsole",
        Some(host.is_openconsole()),
        now_ms,
        None,
        None,
        store,
    )?;
    if host.is_openconsole() {
        cache.record_flag(
            SelfCheckScope::Host,
            version,
            "SC-H02",
            "passthrough",
            Some(!host.passthrough_rejected()),
            now_ms,
            None,
            None,
            store,
        )?;
    }
    Ok(())
}

/// Builds merged `(capabilities, capabilityText)` for `agents.list` (`16 §9`, `05 §6`, `03 §6.5`).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn build_agent_capabilities(
    agent: AgentId,
    version: Option<&str>,
    host_version: Option<&str>,
    cache: &SelfCheckCache,
) -> (BTreeMap<String, CapabilityStatus>, BTreeMap<String, String>) {
    let mut caps = BTreeMap::new();
    let mut text = BTreeMap::new();
    let ver = version.unwrap_or("unknown");

    // Host OSC 7501 capability (`SC-H01` / `SC-H02`)
    let host_passthrough = host_version
        .and_then(|hv| cache.flag(SelfCheckScope::Host, hv, "passthrough"))
        .unwrap_or(true);
    let host_openconsole = host_version
        .and_then(|hv| cache.flag(SelfCheckScope::Host, hv, "openconsole"))
        .unwrap_or(true);

    match agent {
        AgentId::Claude => populate_claude_caps(
            ver,
            host_openconsole && host_passthrough,
            cache,
            &mut caps,
            &mut text,
        ),
        AgentId::Codex => {
            populate_codex_caps(version, ver, cache, &mut caps, &mut text);
        }
        AgentId::Agy => {
            let tui_hooks = cache.flag(SelfCheckScope::Agy, ver, "tuiHooks");
            caps.insert("statusCmd".to_string(), CapabilityStatus::Yes);
            caps.insert(
                "hooks".to_string(),
                match tui_hooks {
                    Some(true) => CapabilityStatus::Yes,
                    Some(false) => CapabilityStatus::Degraded,
                    None => CapabilityStatus::PendingCheck,
                },
            );
            caps.insert("approvals".to_string(), CapabilityStatus::No);
            caps.insert("osc7501".to_string(), CapabilityStatus::Yes);
            caps.insert("resume".to_string(), CapabilityStatus::Yes);
            caps.insert("worktree".to_string(), CapabilityStatus::No);
            caps.insert("profile".to_string(), CapabilityStatus::No);
            caps.insert("quota".to_string(), CapabilityStatus::Yes);
            let settings = cache.flag(SelfCheckScope::Agy, ver, "settingsFlag");
            let footprint = cache.flag(SelfCheckScope::Agy, ver, "injection");
            let missing = [
                ("settingsFlag", "--settings"),
                ("conversationFlag", "--conversation"),
                ("interactivePromptFlag", "--prompt-interactive"),
            ]
            .into_iter()
            .find(|(key, _)| cache.flag(SelfCheckScope::Agy, ver, key) == Some(false));
            if let Some((_, flag)) = missing {
                text.insert("flags".into(), format!("agy flags: missing {flag}"));
            } else if settings.is_some() {
                text.insert("flags".into(), "agy flags: complete".into());
            }
            let status_text = if footprint == Some(false) {
                "agy status: OSC 7501 (title relay inactive: footprint failure)"
            } else if settings == Some(false) {
                "agy status: OSC 7501 (title relay inactive: --settings unavailable)"
            } else {
                "agy status: title relay"
            };
            if footprint == Some(false) || settings == Some(false) {
                caps.insert("statusCmd".into(), CapabilityStatus::Degraded);
            }
            text.insert("statusCmd".into(), status_text.into());
            text.insert("approvals".into(), "alert-only (ACP later)".into());
            text.insert(
                "injection".into(),
                if footprint == Some(false) {
                    "agy injection: off (footprint failure)".into()
                } else {
                    "agy injection: --settings".into()
                },
            );
            text.insert(
                "osc7501".into(),
                if cache.flag(SelfCheckScope::Agy, ver, "forceOsc7501") == Some(true) {
                    "agy OSC 7501: forced on".into()
                } else {
                    "agy OSC 7501: auto".into()
                },
            );
            if let Some(valid) = tui_hooks {
                text.insert(
                    "hooks".into(),
                    if valid {
                        "agy hooks: active".into()
                    } else {
                        "agy hooks: inactive (falling back to title relay)".into()
                    },
                );
            }
        }
        AgentId::Gemini => {
            let title_ok = cache.flag(SelfCheckScope::Gemini, ver, "titleSignal");
            caps.insert("hooks".to_string(), CapabilityStatus::Yes);
            caps.insert("approvals".to_string(), CapabilityStatus::No);
            caps.insert(
                "title".to_string(),
                match title_ok {
                    Some(true) => CapabilityStatus::Yes,
                    Some(false) => CapabilityStatus::Degraded,
                    None => CapabilityStatus::PendingCheck,
                },
            );
            caps.insert("osc9".to_string(), CapabilityStatus::Yes);
            caps.insert("resume".to_string(), CapabilityStatus::Yes);
            caps.insert("worktree".to_string(), CapabilityStatus::Yes);
            caps.insert("profile".to_string(), CapabilityStatus::Yes);
            text.insert(
                "title".to_string(),
                if title_ok == Some(false) {
                    "Window-title status: off (dynamic titles disabled)".to_string()
                } else {
                    "Window-title status: on".to_string()
                },
            );
        }
        AgentId::Generic => {
            caps.insert("approvals".to_string(), CapabilityStatus::No);
            caps.insert("osc7501".to_string(), CapabilityStatus::Yes);
            caps.insert("osc9".to_string(), CapabilityStatus::Yes);
            caps.insert("resume".to_string(), CapabilityStatus::No);
            caps.insert("worktree".to_string(), CapabilityStatus::No);
            caps.insert("profile".to_string(), CapabilityStatus::Yes);
        }
    }

    (caps, text)
}

fn populate_claude_caps(
    ver: &str,
    host_ok: bool,
    cache: &SelfCheckCache,
    caps: &mut BTreeMap<String, CapabilityStatus>,
    text: &mut BTreeMap<String, String>,
) {
    let http_broken = cache.flag(SelfCheckScope::Claude, ver, "httpHooksBroken");
    let hooks_status = match http_broken {
        Some(true) => CapabilityStatus::Degraded,
        _ => CapabilityStatus::Yes,
    };
    caps.insert("hooks".to_string(), hooks_status);
    text.insert(
        "hooks".to_string(),
        if http_broken == Some(true) {
            "Hooks: command relay (httpHooksBroken cached)".to_string()
        } else {
            "Hooks: http (127.0.0.1)".to_string()
        },
    );

    let concurrent = cache.flag(SelfCheckScope::Claude, ver, "permissionDialogConcurrent");
    caps.insert("approvals".to_string(), CapabilityStatus::Yes);
    text.insert(
        "approvals".to_string(),
        match concurrent {
            Some(true) => "Approvals: answer from inbox (native dialog stays live)".to_string(),
            _ => "Approvals: answer from inbox within 20 s, then in pane".to_string(),
        },
    );

    let session_rules = cache.flag(SelfCheckScope::Claude, ver, "session_rules_ok");
    caps.insert(
        "allowForSession".to_string(),
        match session_rules {
            Some(true) => CapabilityStatus::Yes,
            Some(false) => CapabilityStatus::No,
            None => CapabilityStatus::PendingCheck,
        },
    );
    text.insert(
        "allowForSession".to_string(),
        match session_rules {
            Some(false) => "Allow for session: hidden (not honoured by this version)".to_string(),
            _ => "Allow for session: available".to_string(),
        },
    );

    let sessions_file = cache.flag(SelfCheckScope::Claude, ver, "sessionsFile");
    caps.insert(
        "agentsJson".to_string(),
        match sessions_file {
            Some(false) => CapabilityStatus::Degraded,
            _ => CapabilityStatus::Yes,
        },
    );
    text.insert(
        "agentsJson".to_string(),
        if sessions_file == Some(false) {
            "Session registry: claude agents --json (file schema changed)".to_string()
        } else {
            "Session registry: sessions/<pid>.json".to_string()
        },
    );

    caps.insert(
        "osc7501".to_string(),
        if host_ok {
            CapabilityStatus::Yes
        } else {
            CapabilityStatus::Degraded
        },
    );
    caps.insert("statusline".to_string(), CapabilityStatus::Yes);
    caps.insert("resume".to_string(), CapabilityStatus::Yes);
    caps.insert("worktree".to_string(), CapabilityStatus::Yes);
    caps.insert("profile".to_string(), CapabilityStatus::Yes);
}

fn populate_codex_caps(
    version: Option<&str>,
    ver: &str,
    cache: &SelfCheckCache,
    caps: &mut BTreeMap<String, CapabilityStatus>,
    text: &mut BTreeMap<String, String>,
) {
    let approval_broken = cache.flag(SelfCheckScope::Codex, ver, "approvalRouting");
    let unix_broken = cache.flag(SelfCheckScope::Codex, ver, "unixSocket");
    let app_server_status = if ver == sb_adapters::codex::app_server::PINNED_VERSION {
        if unix_broken == Some(true) {
            CapabilityStatus::Degraded
        } else {
            CapabilityStatus::Yes
        }
    } else if version.is_some() {
        CapabilityStatus::Degraded
    } else {
        CapabilityStatus::PendingCheck
    };
    caps.insert("appServer".to_string(), app_server_status);
    caps.insert(
        "approvals".to_string(),
        if approval_broken == Some(false) {
            CapabilityStatus::Degraded
        } else {
            CapabilityStatus::Yes
        },
    );
    text.insert(
        "approvals".to_string(),
        if approval_broken == Some(false) {
            "Codex approvals: alert-only (routing check failed)".to_string()
        } else {
            "Codex approvals: answer from inbox".to_string()
        },
    );
    let osc7501 = cache.flag(SelfCheckScope::Codex, ver, "osc7501");
    caps.insert(
        "osc7501".to_string(),
        match osc7501 {
            Some(false) => CapabilityStatus::Degraded,
            _ => CapabilityStatus::Yes,
        },
    );
    let osc9 = cache.flag(SelfCheckScope::Codex, ver, "osc9");
    caps.insert(
        "osc9".to_string(),
        match osc9 {
            Some(false) => CapabilityStatus::Degraded,
            _ => CapabilityStatus::Yes,
        },
    );
    caps.insert("resume".to_string(), CapabilityStatus::Yes);
    caps.insert("worktree".to_string(), CapabilityStatus::Yes);
    caps.insert("profile".to_string(), CapabilityStatus::Yes);
}

#[cfg(test)]
#[path = "../../../tests/support/database_temp_dir.rs"]
mod database_temp_dir;

#[cfg(test)]
mod tests {
    use super::database_temp_dir::DatabaseTempDir;
    use super::*;
    use crate::logging::{AllowlistJsonLayer, SizeRollingWriter};
    use tracing_subscriber::prelude::*;

    fn temp_cache_dir(label: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(&format!("sb-selfcheck-{label}-"))
            .tempdir()
            .expect("create self-check test directory")
    }

    #[test]
    fn cache_format_version_invalidation_and_pending_check_merge() {
        let temp = temp_cache_dir("merge");
        let dir = temp.path();
        let mut cache = SelfCheckCache::load(dir);

        // Before any check ran: `allowForSession` is `pending_check`.
        let (caps0, _) = build_agent_capabilities(AgentId::Claude, Some("2.1.295"), None, &cache);
        assert_eq!(
            caps0.get("allowForSession"),
            Some(&CapabilityStatus::PendingCheck)
        );

        // Null (`None`) preserves `pending_check` ("until decided").
        cache
            .record_flag(
                SelfCheckScope::Claude,
                "2.1.295",
                "SC-C05",
                "session_rules_ok",
                None,
                1_700_000_000_000,
                None,
                None,
                None,
            )
            .expect("record null");
        assert_eq!(
            cache.check_result(SelfCheckScope::Claude, "2.1.295", "session_rules_ok", true),
            SelfCheckStatus::PendingCheck
        );

        // Recording `false` updates capabilities to `No`, persists JSON per 16 §1.3, and reloads cleanly.
        let changed = cache
            .record_flag(
                SelfCheckScope::Claude,
                "2.1.295",
                "SC-C05",
                "session_rules_ok",
                Some(false),
                1_700_000_001_000,
                None,
                None,
                None,
            )
            .expect("record false");
        assert!(changed);

        let raw = std::fs::read_to_string(SelfCheckCache::file_path(dir, SelfCheckScope::Claude))
            .expect("read json");
        let val: serde_json::Value = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(
            val["2.1.295"]["checkedAt"],
            serde_json::json!(1_700_000_001_000_i64)
        );
        assert_eq!(val["2.1.295"]["session_rules_ok"], serde_json::json!(false));

        let reloaded = SelfCheckCache::load(dir);
        let (caps1, _) =
            build_agent_capabilities(AgentId::Claude, Some("2.1.295"), None, &reloaded);
        assert_eq!(caps1.get("allowForSession"), Some(&CapabilityStatus::No));

        // Version change invalidates prior decision -> back to `PendingCheck`.
        let (caps_new_ver, _) =
            build_agent_capabilities(AgentId::Claude, Some("2.1.300"), None, &reloaded);
        assert_eq!(
            caps_new_ver.get("allowForSession"),
            Some(&CapabilityStatus::PendingCheck)
        );
        assert_eq!(
            reloaded.check_result(SelfCheckScope::Claude, "2.1.300", "session_rules_ok", true),
            SelfCheckStatus::PendingCheck
        );
    }

    #[test]
    fn per_session_negative_is_pending_for_the_next_run_and_never_written() {
        let temp = temp_cache_dir("per-session");
        let dir = temp.path();
        let scope = SelfCheckScope::Host;
        let version = "1.0.0";
        let mut cache = SelfCheckCache::load(dir);
        let mut record = |run, at| {
            cache
                .record_flag(
                    scope,
                    version,
                    "SC-H03",
                    "osc7501",
                    Some(false),
                    at,
                    Some("ses_1"),
                    Some(run),
                    None,
                )
                .expect("record failed handshake")
        };

        assert!(record("run_1", 1000));
        assert!(!record("run_1", 1001));
        assert!(record("run_2", 1002));
        assert_eq!(
            cache.check_result(scope, version, "osc7501", true),
            SelfCheckStatus::PendingCheck
        );
        assert!(!SelfCheckCache::file_path(dir, scope).exists());
        assert_eq!(
            SelfCheckCache::load(dir).check_result(scope, version, "osc7501", true),
            SelfCheckStatus::PendingCheck
        );
    }

    #[test]
    fn missing_or_corrupt_scope_files_leave_the_capability_pending() {
        let temp = temp_cache_dir("unreadable");
        let dir = temp.path();
        let path = SelfCheckCache::file_path(dir, SelfCheckScope::Claude);
        let status = || {
            let cache = SelfCheckCache::load(dir);
            let (caps, _) =
                build_agent_capabilities(AgentId::Claude, Some("2.1.295"), None, &cache);
            caps["allowForSession"]
        };

        assert_eq!(status(), CapabilityStatus::PendingCheck);
        std::fs::write(
            &path,
            r#"{"2.1.295":{"session_rules_ok":true,"checkedAt":1000}}"#,
        )
        .expect("write valid file");
        assert_eq!(status(), CapabilityStatus::Yes);
        std::fs::write(&path, r#"{"2.1.295":{"session_rules_ok":true,"#)
            .expect("write corrupt file");
        assert_eq!(status(), CapabilityStatus::PendingCheck);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn each_result_change_writes_one_daemon_timeline_note_and_one_log_line() {
        let temp = DatabaseTempDir::new("sb-selfcheck-timeline-");
        let dir = temp.path();
        let store = Store::open(&dir.join("test.db")).expect("open store");
        store
            .writer()
            .send(WriteOp::UpsertSession {
                session_id: "ses_1".to_string(),
                name: "s1".to_string(),
                agent: "claude".to_string(),
                preset_id: None,
                profile_id: "prf_default".to_string(),
                cwd: r"C:\repo".to_string(),
                repo_root: None,
                worktree_path: None,
                worktree_name: None,
                worktree_created_by_agent: false,
                agent_session_id: None,
                launch_options_json: "{}".to_string(),
                state: "idle".to_string(),
                state_json: "{}".to_string(),
                live: true,
                created_at: 1000,
                updated_at: 1000,
                last_activity_at: Some(1000),
            })
            .await
            .expect("insert session");
        store.writer().flush().await.expect("flush session");

        let log_name = "switchbayd.log";
        let log_writer = SizeRollingWriter::open(dir, log_name, 1024 * 1024, 1).expect("open log");
        let subscriber = tracing_subscriber::registry().with(AllowlistJsonLayer::new(log_writer));
        let mut cache = SelfCheckCache::load(dir);
        tracing::subscriber::with_default(subscriber, || {
            for (at, value, changed) in [
                (2000, Some(false), true),
                (2001, Some(false), false),
                (2002, Some(true), true),
                (2003, Some(true), false),
                (2004, None, true),
                (2005, None, false),
            ] {
                assert_eq!(
                    cache
                        .record_flag(
                            SelfCheckScope::Claude,
                            "2.1.295",
                            "SC-C06",
                            "sessionsFile",
                            value,
                            at,
                            Some("ses_1"),
                            None,
                            Some(&store),
                        )
                        .expect("record decision"),
                    changed
                );
            }
        });
        store.writer().flush().await.expect("flush notes");

        {
            let conn = store.read_conn().expect("read_conn");
            let mut query = conn
                .prepare("SELECT at, kind, source, summary FROM timeline_events WHERE session_id = 'ses_1' ORDER BY at")
                .expect("prepare timeline query");
            let notes = query
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .expect("query notes")
                .collect::<Result<Vec<_>, _>>()
                .expect("read notes");
            assert_eq!(
                notes,
                [(2000, "false"), (2002, "true"), (2004, "pending_check")].map(|(at, state)| (
                    at,
                    "note".to_string(),
                    "daemon".to_string(),
                    format!("SC-C06: sessionsFile={state}"),
                ))
            );
        }
        store.writer().shutdown().await.expect("close writer");
        drop(store);

        let log_file = std::fs::read_to_string(dir.join(log_name)).expect("read log");
        let lines: Vec<serde_json::Value> = log_file
            .lines()
            .map(|line| serde_json::from_str(line).expect("parse log line"))
            .collect();
        assert_eq!(lines.len(), 3);
        for (line, state) in lines.iter().zip(["false", "true", "null"]) {
            assert_eq!(line["fields"]["event"], "self_check");
            assert_eq!(line["fields"]["check_id"], "SC-C06");
            assert_eq!(line["fields"]["state"], state);
        }
    }
}
