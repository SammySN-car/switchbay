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

/// Thread-safe in-memory view backed by `<cache_dir>\<scope>-caps.json`.
#[derive(Debug, Clone)]
pub struct SelfCheckCache {
    cache_dir: PathBuf,
    scopes: BTreeMap<SelfCheckScope, ScopeCapsFile>,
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
        Self {
            cache_dir: cache_dir.to_path_buf(),
            scopes,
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
        let prev = self
            .scopes
            .get(&scope)
            .and_then(|f| f.get(version))
            .and_then(|e| e.flags.get(flag))
            .copied()
            .flatten();

        let file = self.scopes.entry(scope).or_default();
        let entry = file.entry(version.to_string()).or_default();
        entry.checked_at = now_ms;
        entry.flags.insert(flag.to_string(), value);

        std::fs::create_dir_all(&self.cache_dir)?;
        let json = serde_json::to_vec_pretty(file)?;
        write_file_user_only(&Self::file_path(&self.cache_dir, scope), &json)?;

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

/// Builds merged `(capabilities, capabilityText)` for `agents.list` (`16 §9`, `05 §6`, `03 §6.5`).
#[must_use]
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
            text.insert(
                "statusCmd".to_string(),
                "agy status: title relay".to_string(),
            );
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
    let app_server_status = if ver == "0.174.0" {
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
mod tests {
    use super::*;

    fn temp_cache_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "sb-selfcheck-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn cache_format_version_invalidation_and_pending_check_merge() {
        let dir = temp_cache_dir("merge");
        let mut cache = SelfCheckCache::load(&dir);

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

        let raw = std::fs::read_to_string(SelfCheckCache::file_path(&dir, SelfCheckScope::Claude))
            .expect("read json");
        let val: serde_json::Value = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(
            val["2.1.295"]["checkedAt"],
            serde_json::json!(1_700_000_001_000_i64)
        );
        assert_eq!(val["2.1.295"]["session_rules_ok"], serde_json::json!(false));

        let reloaded = SelfCheckCache::load(&dir);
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

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn result_change_writes_daemon_timeline_note() {
        let dir = temp_cache_dir("timeline");
        let db_path = dir.join("test.db");
        let store = Store::open(&db_path).expect("open store");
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

        let mut cache = SelfCheckCache::load(&dir);
        cache
            .record_flag(
                SelfCheckScope::Claude,
                "2.1.295",
                "SC-C06",
                "sessionsFile",
                Some(false),
                2000,
                Some("ses_1"),
                None,
                Some(&store),
            )
            .expect("record change");
        store.writer().flush().await.expect("flush note");

        let conn = store.read_conn().expect("read_conn");
        let (kind, source, summary): (String, String, String) = conn
            .query_row(
                "SELECT kind, source, summary FROM timeline_events WHERE session_id = 'ses_1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .expect("query timeline");
        assert_eq!(kind, "note");
        assert_eq!(source, "daemon");
        assert!(summary.contains("SC-C06"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
