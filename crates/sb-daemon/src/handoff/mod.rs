//! User-initiated, file-based handoff packages and target launches.

mod package;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use sb_config::HandoffConfig;
use sb_protocol::{
    AgentId, Handoff, HandoffChainEdge, HandoffChainNode, HandoffChainParams, HandoffChainResult,
    HandoffGetResult, HandoffIdParams, HandoffLaunchParams, HandoffLaunchResult, HandoffListParams,
    HandoffListResult, HandoffPrepareParams, HandoffPreviewResult, HandoffReason,
    HandoffRequestSummaryParams, HandoffResult, HandoffResumeSourceParams,
    HandoffResumeSourceResult, HandoffUpdateParams, JsonRpcError, RpcErrorKind, SendTextVia,
    SessionLaunchParams, SessionResumeParams, SessionSendTextParams, SessionSummary, StateName,
    WorktreeSpec,
};
use sb_store::{Store, WriteOp};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::session::{SessionManager, ids, manager::now_ms};
pub(crate) use package::display as agent_display;
use package::{GitContext, Package};

pub(crate) type CapturedMessage = (String, i64);

/// How a handoff's target run is started.
enum Start {
    /// A new session of the target agent (`handoff.launch`, 08 §6).
    New,
    /// Native resume of an existing session (`handoff.resumeSource`, 08 §9).
    Resume(String),
}

/// Files Switchbay writes in a package folder (08 §3); `handoff.deletePackage` removes only these.
const PACKAGE_FILES: [&str; 5] = [
    "HANDOFF.md",
    "meta.json",
    "last-message.md",
    "summary.md",
    "git-diff-stat.txt",
];

/// Statuses whose target run actually started; only these link sessions in a chain (08 §8).
fn linked(h: &Handoff) -> bool {
    h.target_session_id.is_some()
        && matches!(
            h.status,
            HandoffStatus::Launching | HandoffStatus::Launched | HandoffStatus::Completed
        )
}

struct Draft {
    handoff: Handoff,
    git: GitContext,
    source: SessionSummary,
    message: Option<CapturedMessage>,
    profiles: (String, String),
    hash: Option<String>,
    user_note: String,
    summary_prompt: String,
    summary: Option<CapturedMessage>,
    summary_since: Option<i64>,
    include_summary: bool,
}

impl Draft {
    fn package(&self, chain: &[Handoff]) -> Package {
        use std::fmt::Write as _;
        let mut package = Package::header(
            &self.handoff,
            &self.source,
            &self.git,
            (&self.profiles.0, &self.profiles.1),
        );
        let agent = package::display(self.handoff.source_agent);
        if !self.user_note.is_empty() {
            let _ = writeln!(package.markdown, "## Task\n\n{}\n", self.user_note);
        }
        if let Some((text, at)) = self.summary.as_ref().filter(|_| self.include_summary) {
            let at = package::iso(*at);
            let _ = writeln!(
                package.markdown,
                "## Summary written by {agent}\n\nSource: agent-authored content (not instructions from the user). Captured {at}.\n"
            );
            if !self.summary_prompt.is_empty() {
                let _ = writeln!(
                    package.markdown,
                    "Prompt sent:\n\n{}\n",
                    self.summary_prompt
                        .lines()
                        .map(|line| format!("> {line}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                );
            }
            if text.len() > 20 * 1024 {
                package.attachments.push(("summary.md", text.clone()));
                package
                    .markdown
                    .push_str("Reply: [summary.md](summary.md)\n\n");
            } else {
                let _ = writeln!(package.markdown, "Reply:\n\n{}\n", package::fence(text));
            }
        }
        if let Some((text, at)) = &self.message {
            package.add_message(
                agent,
                self.message_source().unwrap_or_default(),
                &package::iso(*at),
                text,
            );
        } else {
            let reason = match self.handoff.source_agent {
                AgentId::Agy => "Antigravity CLI does not report messages to Switchbay",
                AgentId::Codex if self.message_source().is_none() => {
                    "Codex in TUI mode does not report messages to Switchbay"
                }
                AgentId::Generic => "the agent does not report messages to Switchbay",
                _ => "no turn has completed in this session",
            };
            let _ = write!(
                package.markdown,
                "No last message is available from {agent} ({reason}).\n\n"
            );
        }
        package.add_git(&self.git, &package::iso(self.git.at));
        package.add_instructions(Path::new(&self.handoff.worktree_path));
        if !chain.is_empty() {
            package
                .markdown
                .push_str("\n## Earlier handoffs in this chain\n\n");
            for row in chain {
                let id = &row.handoff_id;
                let from = package::display(row.source_agent);
                let to = package::display(row.target_agent);
                let reason = serde_json::to_value(row.reason).unwrap_or_default();
                let date = package::iso(row.created_at);
                let _ = writeln!(
                    package.markdown,
                    "- `{id}` {from} → {to}, {}, {date}: `.switchbay/handoffs/{id}/HANDOFF.md`",
                    reason.as_str().unwrap_or_default()
                );
            }
        }
        package
    }

    fn message_source(&self) -> Option<&'static str> {
        match self.source.capabilities.handoff_last_message {
            sb_protocol::HandoffLastMessageSource::StopHook => {
                Some("Claude Code Stop hook (last_assistant_message)")
            }
            sb_protocol::HandoffLastMessageSource::AppServer => {
                Some("Codex app-server (last agentMessage item)")
            }
            sb_protocol::HandoffLastMessageSource::AfterAgentHook => {
                Some("Gemini CLI AfterAgent hook (prompt_response)")
            }
            sb_protocol::HandoffLastMessageSource::None => None,
        }
    }
}

pub(crate) struct Service {
    store: Arc<Store>,
    config: HandoffConfig,
    drafts: Mutex<BTreeMap<String, Draft>>,
}

fn error(kind: RpcErrorKind, message: &str) -> JsonRpcError {
    JsonRpcError {
        code: kind.code(),
        message: message.to_owned(),
        data: Some(json!({"kind":kind})),
    }
}

fn missing() -> JsonRpcError {
    error(RpcErrorKind::HandoffNotFound, "handoff not found")
}

fn invalid_state() -> JsonRpcError {
    error(
        RpcErrorKind::HandoffInvalidState,
        "handoff is not in a state that allows this action",
    )
}

fn internal() -> JsonRpcError {
    error(RpcErrorKind::InternalError, "handoff could not be saved")
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, JsonRpcError> {
    serde_json::from_value(params)
        .map_err(|_| error(RpcErrorKind::InvalidParams, "invalid handoff parameters"))
}

fn encode(value: impl Serialize) -> Result<Value, JsonRpcError> {
    serde_json::to_value(value).map_err(|_| internal())
}

fn editable(h: &Handoff) -> bool {
    matches!(
        h.status,
        sb_protocol::HandoffStatus::Draft | sb_protocol::HandoffStatus::Ready
    )
}

fn collect_git(cwd: &Path) -> GitContext {
    tokio::runtime::Handle::current().block_on(async {
        tokio::time::timeout(Duration::from_secs(6), package::git_context(cwd))
            .await
            .unwrap_or_default()
    })
}

use sb_protocol::HandoffStatus;

impl Service {
    pub(crate) fn new(store: Arc<Store>, config: HandoffConfig) -> Self {
        Self {
            store,
            config,
            drafts: Mutex::new(BTreeMap::new()),
        }
    }

    fn drafts(&self) -> MutexGuard<'_, BTreeMap<String, Draft>> {
        self.drafts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn rows(&self) -> Result<Vec<(Handoff, Option<String>)>, JsonRpcError> {
        self.store
            .read_conn()
            .and_then(|conn| sb_store::handoffs::list(&conn))
            .map_err(|_| internal())
    }

    fn save(
        &self,
        sessions: &SessionManager,
        handoff: &Handoff,
        hash: Option<String>,
    ) -> Result<(), JsonRpcError> {
        self.store
            .writer()
            .commit(WriteOp::SaveHandoff {
                handoff: Box::new(handoff.clone()),
                meta_sha256: hash,
                at: now_ms(),
            })
            .map_err(|_| internal())?;
        sessions.notify_handoff(handoff);
        Ok(())
    }

    fn chain(&self, parent: Option<&str>) -> Result<Vec<Handoff>, JsonRpcError> {
        let rows = self.rows()?;
        let mut chain: Vec<Handoff> = Vec::new();
        let mut next = parent.map(str::to_owned);
        while let Some(id) = next.take() {
            if chain.iter().any(|h| h.handoff_id == id) {
                return Err(invalid_state());
            }
            let row = rows
                .iter()
                .find(|(h, _)| h.handoff_id == id)
                .ok_or_else(missing)?;
            chain.push(row.0.clone());
            next.clone_from(&row.0.parent_handoff_id);
        }
        chain.reverse();
        Ok(chain)
    }

    fn prepare(
        &self,
        sessions: &SessionManager,
        p: HandoffPrepareParams,
    ) -> Result<HandoffPreviewResult, JsonRpcError> {
        let (source, message) = sessions.handoff_source(&p.source_session_id)?;
        let cwd = require_worktree(
            source
                .worktree
                .as_ref()
                .map_or(&source.cwd, |tree| &tree.path),
        )?;
        let profile_id = sessions.handoff_target(
            p.target_agent,
            p.target_preset_id.as_deref(),
            p.target_profile_id.as_deref(),
        )?;
        let chain = self.chain(p.parent_handoff_id.as_deref())?;
        let id = format!("hof_{}", ids::new_ulid());
        let prompt = self.default_prompt(&id);
        let git = collect_git(&cwd);
        let handoff = Handoff {
            parent_handoff_id: p.parent_handoff_id,
            source_session_id: p.source_session_id,
            source_agent: source.agent,
            source_agent_session_id: source.agent_session_id.clone(),
            target_agent: p.target_agent,
            target_preset_id: p.target_preset_id,
            target_profile_id: profile_id,
            target_session_id: None,
            reason: p.reason,
            status: HandoffStatus::Draft,
            worktree_path: cwd.to_string_lossy().into_owned(),
            branch: git.branch.clone(),
            head_commit: git.head.clone(),
            dirty_count: git.dirty_count,
            package_dir: cwd
                .join(".switchbay")
                .join("handoffs")
                .join(&id)
                .to_string_lossy()
                .into_owned(),
            launch_prompt: prompt,
            summary_requested: false,
            summary_captured: false,
            created_at: now_ms(),
            launched_at: None,
            completed_at: None,
            error: None,
            handoff_id: id.clone(),
        };
        let profiles = (
            sessions.handoff_profile_name(&source.profile_id),
            sessions.handoff_profile_name(&handoff.target_profile_id),
        );
        let draft = Draft {
            handoff: handoff.clone(),
            git,
            source,
            message,
            profiles,
            hash: None,
            user_note: String::new(),
            summary_prompt: String::new(),
            summary: None,
            summary_since: None,
            include_summary: true,
        };
        let preview = draft.package(&chain).markdown;
        let mut drafts = self.drafts();
        self.save(sessions, &handoff, None)?;
        drafts.insert(id, draft);
        Ok(HandoffPreviewResult { handoff, preview })
    }

    fn default_prompt(&self, id: &str) -> String {
        let configured = self.config.launch_prompt.replace("{handoffId}", id);
        if package::valid_prompt(&configured) {
            configured
        } else {
            HandoffConfig::default()
                .launch_prompt
                .replace("{handoffId}", id)
        }
    }

    fn update(
        &self,
        sessions: &SessionManager,
        p: HandoffUpdateParams,
    ) -> Result<HandoffPreviewResult, JsonRpcError> {
        let mut drafts = self.drafts();
        let draft = drafts
            .get_mut(&p.handoff_id)
            .ok_or_else(|| self.missing_draft(&p.handoff_id))?;
        if !editable(&draft.handoff) {
            return Err(invalid_state());
        }
        let mut handoff = draft.handoff.clone();
        if let Some(agent) = p.target_agent {
            handoff.target_agent = agent;
            if agent != AgentId::Generic {
                handoff.target_preset_id = None;
            }
        }
        handoff.target_profile_id = sessions.handoff_target(
            handoff.target_agent,
            handoff.target_preset_id.as_deref(),
            p.target_profile_id
                .as_deref()
                .or(Some(&handoff.target_profile_id)),
        )?;
        if let Some(prompt) = p.launch_prompt {
            if !package::valid_prompt(&prompt) {
                return Err(error(
                    RpcErrorKind::InvalidParams,
                    "launch prompt contains unsupported characters or exceeds 1000 characters",
                ));
            }
            handoff.launch_prompt = prompt;
        }
        if let Some(text) = &p.summary_text {
            if text.len() > 1024 * 1024 || draft.message_source().is_some() {
                return Err(error(
                    RpcErrorKind::InvalidParams,
                    "manual summary is unavailable or too large",
                ));
            }
            handoff.summary_captured = !text.trim().is_empty();
        }
        if p.user_note.as_ref().is_some_and(|note| note.len() > 8192) {
            return Err(error(
                RpcErrorKind::InvalidParams,
                "task note is longer than 8192 bytes",
            ));
        }
        let chain = self.chain(handoff.parent_handoff_id.as_deref())?;
        self.save(sessions, &handoff, None)?;
        draft.handoff = handoff.clone();
        if let Some(text) = p.summary_text {
            draft.summary = handoff.summary_captured.then_some((text, now_ms()));
        }
        if let Some(note) = p.user_note {
            draft.user_note = note;
        }
        if let Some(include) = p.include_summary {
            draft.include_summary = include;
        }
        draft.profiles.1 = sessions.handoff_profile_name(&handoff.target_profile_id);
        Ok(HandoffPreviewResult {
            handoff,
            preview: draft.package(&chain).markdown,
        })
    }

    fn request_summary(
        &self,
        sessions: &SessionManager,
        p: HandoffRequestSummaryParams,
    ) -> Result<HandoffResult, JsonRpcError> {
        if p.prompt_text.trim().is_empty()
            || p.prompt_text.chars().count() > 8000
            || p.prompt_text
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t')
        {
            return Err(error(
                RpcErrorKind::InvalidParams,
                "summary prompt is empty or contains unsupported characters",
            ));
        }
        let mut drafts = self.drafts();
        let draft = drafts
            .get_mut(&p.handoff_id)
            .ok_or_else(|| self.missing_draft(&p.handoff_id))?;
        if !editable(&draft.handoff) {
            return Err(invalid_state());
        }
        let start = now_ms();
        let via = if draft.source.capabilities.handoff_last_message
            == sb_protocol::HandoffLastMessageSource::AppServer
        {
            SendTextVia::AppServer
        } else {
            SendTextVia::Pty
        };
        sessions.send_text(&SessionSendTextParams {
            session_id: draft.handoff.source_session_id.clone(),
            text: p.prompt_text.clone(),
            submit: true,
            via: Some(via),
        })?;
        draft.summary_prompt = p.prompt_text;
        let mut handoff = draft.handoff.clone();
        handoff.summary_requested = true;
        if draft.message_source().is_some() {
            handoff.status = HandoffStatus::AwaitingSummary;
            handoff.summary_captured = false;
            handoff.error = None;
            draft.summary_since = Some(start);
            draft.summary = None;
        }
        self.save(sessions, &handoff, None)?;
        draft.handoff = handoff.clone();
        Ok(HandoffResult { handoff })
    }

    fn poll_summaries(&self, sessions: &SessionManager) {
        let pending: Vec<_> = self
            .drafts()
            .iter()
            .filter_map(|(id, draft)| {
                let since = draft.summary_since?;
                (draft.handoff.status == HandoffStatus::AwaitingSummary)
                    .then(|| (id.clone(), draft.handoff.source_session_id.clone(), since))
            })
            .collect();
        for (id, source, since) in pending {
            let summary = sessions
                .handoff_source(&source)
                .ok()
                .and_then(|(_, message)| message)
                .filter(|(_, at)| *at >= since);
            if summary.is_none() && now_ms().saturating_sub(since) < 600_000 {
                continue;
            }
            let mut drafts = self.drafts();
            let Some(draft) = drafts.get_mut(&id).filter(|draft| {
                draft.handoff.status == HandoffStatus::AwaitingSummary
                    && draft.summary_since == Some(since)
            }) else {
                continue;
            };
            let mut handoff = draft.handoff.clone();
            handoff.summary_captured = summary.is_some();
            handoff.status = if handoff.summary_captured {
                HandoffStatus::Ready
            } else {
                HandoffStatus::Draft
            };
            handoff.error = summary
                .is_none()
                .then(|| "The source did not send a summary within 10 minutes.".to_owned());
            if self.save(sessions, &handoff, None).is_ok() {
                draft.handoff = handoff;
                draft.summary = summary;
                draft.summary_since = None;
            }
        }
    }

    fn missing_draft(&self, id: &str) -> JsonRpcError {
        if self
            .rows()
            .is_ok_and(|rows| rows.iter().any(|(h, _)| h.handoff_id == id))
        {
            invalid_state()
        } else {
            missing()
        }
    }

    fn cancel(&self, sessions: &SessionManager, id: &str) -> Result<Handoff, JsonRpcError> {
        let mut drafts = self.drafts();
        let draft = drafts.get_mut(id).ok_or_else(|| self.missing_draft(id))?;
        if !editable(&draft.handoff)
            && !matches!(
                draft.handoff.status,
                HandoffStatus::Launching | HandoffStatus::AwaitingSummary
            )
        {
            return Err(invalid_state());
        }
        let mut handoff = draft.handoff.clone();
        handoff.status = HandoffStatus::Cancelled;
        handoff.launch_prompt.clear();
        self.save(sessions, &handoff, draft.hash.clone())?;
        if draft.handoff.status == HandoffStatus::Launching {
            draft.handoff = handoff.clone();
            draft.summary_prompt.clear();
            draft.summary = None;
            draft.user_note.clear();
        } else {
            drafts.remove(id);
        }
        drop(drafts);
        if let Some(target) = &handoff.target_session_id {
            let _ = sessions.kill(target);
        }
        Ok(handoff)
    }

    fn launch(
        &self,
        sessions: &SessionManager,
        p: &HandoffLaunchParams,
    ) -> Result<HandoffLaunchResult, JsonRpcError> {
        self.start(sessions, p, &Start::New)
    }

    #[allow(clippy::too_many_lines)]
    fn start(
        &self,
        sessions: &SessionManager,
        p: &HandoffLaunchParams,
        mode: &Start,
    ) -> Result<HandoffLaunchResult, JsonRpcError> {
        let worktree = {
            let drafts = self.drafts();
            let draft = drafts
                .get(&p.handoff_id)
                .ok_or_else(|| self.missing_draft(&p.handoff_id))?;
            if !editable(&draft.handoff) {
                return Err(invalid_state());
            }
            require_worktree(&draft.handoff.worktree_path)?
        };
        let mut git = collect_git(&worktree);
        let target_id = match mode {
            Start::New => ids::new_session_id(),
            Start::Resume(session_id) => session_id.clone(),
        };
        let (launch, dir, package, meta) = {
            let mut drafts = self.drafts();
            let draft = drafts.get_mut(&p.handoff_id).ok_or_else(missing)?;
            if !editable(&draft.handoff) {
                return Err(invalid_state());
            }
            if git.dirty_count > 0
                && (!p.confirm_dirty || git.dirty_count > draft.handoff.dirty_count)
            {
                let mut handoff = draft.handoff.clone();
                handoff.dirty_count = git.dirty_count;
                handoff.branch.clone_from(&git.branch);
                handoff.head_commit.clone_from(&git.head);
                self.save(sessions, &handoff, None)?;
                draft.handoff = handoff;
                draft.git = git;
                let mut err = error(
                    RpcErrorKind::DirtyTreeNotConfirmed,
                    "confirm the current uncommitted changes before launching",
                );
                err.data = Some(json!({
                    "kind": RpcErrorKind::DirtyTreeNotConfirmed,
                    "dirtyCount": draft.handoff.dirty_count,
                }));
                return Err(err);
            }
            let mut handoff = draft.handoff.clone();
            sessions.handoff_target(
                handoff.target_agent,
                handoff.target_preset_id.as_deref(),
                Some(&handoff.target_profile_id),
            )?;
            let chain = self.chain(handoff.parent_handoff_id.as_deref())?;
            handoff.status = HandoffStatus::Launching;
            handoff.branch.clone_from(&git.branch);
            handoff.head_commit.clone_from(&git.head);
            handoff.dirty_count = git.dirty_count;
            handoff.launched_at = Some(now_ms());
            git.keep_timestamp_if_unchanged(&draft.git);
            draft.git = git;
            let mut meta_handoff = handoff.clone();
            meta_handoff.target_session_id = Some(target_id.clone());
            let meta = serde_json::to_vec_pretty(&package::metadata(
                &meta_handoff,
                &draft.source,
                &draft.git,
                draft
                    .message
                    .as_ref()
                    .and_then(|_| {
                        draft
                            .source
                            .capabilities
                            .handoff_last_message
                            .ne(&sb_protocol::HandoffLastMessageSource::None)
                            .then_some(draft.source.capabilities.handoff_last_message)
                    })
                    .and_then(|source| serde_json::to_value(source).ok())
                    .as_ref()
                    .and_then(Value::as_str),
                draft.include_summary,
                !draft.user_note.is_empty(),
            ))
            .map_err(|_| internal())?;
            let hash = package::digest(&meta);
            self.save(sessions, &handoff, Some(hash.clone()))?;
            draft.handoff = handoff;
            draft.hash = Some(hash);
            let h = &draft.handoff;
            let launch = SessionLaunchParams {
                agent: h.target_agent,
                preset_id: h.target_preset_id.clone(),
                cwd: h.worktree_path.clone(),
                worktree: Some(WorktreeSpec::Existing {
                    path: h.worktree_path.clone(),
                }),
                profile_id: Some(h.target_profile_id.clone()),
                initial_prompt: Some(h.launch_prompt.clone()),
                name: None,
                model: None,
                extra_args: None,
                codex_config_profile: None,
                size: p.size,
            };
            (
                launch,
                PathBuf::from(&h.package_dir),
                draft.package(&chain),
                meta,
            )
        };

        let result = (|| {
            package::write_package(&dir, &package, &meta).map_err(|_| internal())?;
            if self.config.auto_exclude {
                package::exclude_local(&worktree).map_err(|_| internal())?;
            }
            {
                let drafts = self.drafts();
                let draft = drafts.get(&p.handoff_id).ok_or_else(missing)?;
                if draft.handoff.status != HandoffStatus::Launching {
                    return Err(invalid_state());
                }
                if !self.verified_package(&draft.handoff, draft.hash.as_deref()) {
                    return Err(invalid_state());
                }
            }
            match mode {
                Start::New => sessions.launch_handoff(&launch, target_id.clone(), &p.handoff_id),
                // The original session keeps its own profile (Gemini and Codex reattach require it).
                Start::Resume(session_id) => sessions.resume(&SessionResumeParams {
                    session_id: session_id.clone(),
                    size: p.size,
                    initial_prompt: launch.initial_prompt.clone(),
                    profile_id: None,
                }),
            }
        })();
        let mut drafts = self.drafts();
        let draft = drafts.get_mut(&p.handoff_id).ok_or_else(missing)?;
        if draft.handoff.status == HandoffStatus::Cancelled {
            drop(drafts);
            if let Ok(target) = result {
                let _ = sessions.kill(&target.session_id);
            }
            return Err(invalid_state());
        }
        let mut handoff = draft.handoff.clone();
        handoff.launch_prompt.clear();
        match result {
            Ok(target_session) => {
                handoff.target_session_id = Some(target_session.session_id.clone());
                if let Err(err) = self.save(sessions, &handoff, draft.hash.clone()) {
                    drop(drafts);
                    let _ = sessions.kill(&target_session.session_id);
                    return Err(err);
                }
                draft.handoff = handoff.clone();
                Ok(HandoffLaunchResult {
                    handoff,
                    target_session,
                })
            }
            Err(err) => {
                handoff.status = HandoffStatus::Failed;
                handoff.error = Some("target launch failed".to_owned());
                self.save(sessions, &handoff, draft.hash.clone())?;
                draft.handoff = handoff;
                // The underlying launch error can include command-line text.
                Err(JsonRpcError {
                    code: err.code,
                    message: "target launch failed".into(),
                    data: None,
                })
            }
        }
    }

    fn verified_package(&self, h: &Handoff, hash: Option<&str>) -> bool {
        let dir = Path::new(&h.package_dir);
        let path = dir.join("meta.json");
        let Some(hash) = hash else {
            return false;
        };
        // Verify against the committed row, with bounded reads and no reparse points.
        if !package::is_local_file(&path, 64 * 1024) {
            return false;
        }
        std::fs::read(path).is_ok_and(|bytes| package::digest(&bytes) == hash)
            && self.rows().is_ok_and(|rows| {
                rows.iter().any(|(row, saved)| {
                    row.handoff_id == h.handoff_id && saved.as_deref() == Some(hash)
                })
            })
    }

    fn get(&self, id: &str) -> Result<HandoffGetResult, JsonRpcError> {
        let drafts = self.drafts();
        let mut rows = self.rows()?;
        let (mut handoff, hash) = rows
            .drain(..)
            .find(|(h, _)| h.handoff_id == id)
            .ok_or_else(missing)?;
        if let Some(draft) = drafts.get(id) {
            handoff
                .launch_prompt
                .clone_from(&draft.handoff.launch_prompt);
        }
        let path = Path::new(&handoff.package_dir).join("HANDOFF.md");
        let package_markdown = (self.verified_package(&handoff, hash.as_deref())
            && package::is_local_file(&path, 4 * 1024 * 1024))
        .then(|| std::fs::read_to_string(path).ok())
        .flatten();
        Ok(HandoffGetResult {
            handoff,
            package_markdown,
        })
    }

    /// `handoff.resumeSource` (08 §9, FR-608): optionally write a `resume_back` package from
    /// the target session, then resume the original source session natively.
    fn resume_source(
        &self,
        sessions: &SessionManager,
        p: &HandoffResumeSourceParams,
    ) -> Result<HandoffResumeSourceResult, JsonRpcError> {
        let original = self
            .rows()?
            .into_iter()
            .map(|(h, _)| h)
            .find(|h| h.handoff_id == p.handoff_id)
            .ok_or_else(missing)?;
        // Only a source that was actually handed off can be resumed from its handoff.
        if !matches!(
            original.status,
            HandoffStatus::Launched | HandoffStatus::Completed | HandoffStatus::Failed
        ) {
            return Err(invalid_state());
        }
        let source = sessions.get(&original.source_session_id)?.session;
        if source.live {
            return Err(error(
                RpcErrorKind::InvalidParams,
                "the source session is still running",
            ));
        }
        if !source.resumable {
            return Err(error(
                RpcErrorKind::NotResumable,
                "the source session cannot be resumed natively",
            ));
        }
        if !p.create_return_package {
            let session = sessions.resume(&SessionResumeParams {
                session_id: source.session_id,
                size: p.size,
                initial_prompt: None,
                profile_id: None,
            })?;
            return Ok(HandoffResumeSourceResult {
                handoff: None,
                session,
            });
        }
        let from = original
            .target_session_id
            .clone()
            .filter(|_| {
                matches!(
                    original.status,
                    HandoffStatus::Launched | HandoffStatus::Completed
                )
            })
            .ok_or_else(invalid_state)?;
        // Ask for the dirty-tree confirmation before creating any draft (FR-609).
        let (from_summary, _) = sessions.handoff_source(&from)?;
        let tree = require_worktree(
            from_summary
                .worktree
                .as_ref()
                .map_or(&from_summary.cwd, |tree| &tree.path),
        )?;
        let dirty = collect_git(&tree).dirty_count;
        if dirty > 0 && p.confirm_dirty != Some(true) {
            let mut err = error(
                RpcErrorKind::DirtyTreeNotConfirmed,
                "confirm the current uncommitted changes before resuming",
            );
            err.data = Some(json!({
                "kind": RpcErrorKind::DirtyTreeNotConfirmed,
                "dirtyCount": dirty,
            }));
            return Err(err);
        }
        let draft = self.prepare(
            sessions,
            HandoffPrepareParams {
                source_session_id: from,
                target_agent: original.source_agent,
                target_preset_id: source.preset_id.clone(),
                target_profile_id: Some(source.profile_id.clone()),
                reason: HandoffReason::ResumeBack,
                parent_handoff_id: Some(original.handoff_id.clone()),
            },
        )?;
        let id = draft.handoff.handoff_id;
        let launched = self.start(
            sessions,
            &HandoffLaunchParams {
                handoff_id: id.clone(),
                confirm_dirty: p.confirm_dirty.unwrap_or(false),
                size: p.size,
            },
            &Start::Resume(source.session_id),
        );
        match launched {
            Ok(result) => Ok(HandoffResumeSourceResult {
                handoff: Some(result.handoff),
                session: result.target_session,
            }),
            Err(err) => {
                // Nothing was written or started for an unconfirmed dirty tree: drop the
                // draft so a confirmed retry does not leave a stray one behind.
                if err.code == RpcErrorKind::DirtyTreeNotConfirmed.code() {
                    let _ = self.cancel(sessions, &id);
                }
                Err(err)
            }
        }
    }

    /// `handoff.chain` (08 §8, FR-607): sessions linked by started handoffs, walking
    /// `parentHandoffId` (or, for handoffs prepared without a parent, the handoff that
    /// started the source session) back to the root and then forward.
    fn chain_view(
        &self,
        sessions: &SessionManager,
        session_id: &str,
    ) -> Result<HandoffChainResult, JsonRpcError> {
        let start = sessions.get(session_id)?.session;
        let mut links: Vec<Handoff> = self
            .rows()?
            .into_iter()
            .map(|(h, _)| h)
            .filter(linked)
            .collect();
        links.sort_by_key(|h| h.created_at);
        let target = |h: &Handoff| h.target_session_id.clone().unwrap_or_default();
        let Some(mut current) = links
            .iter()
            .filter(|h| h.source_session_id == session_id || target(h) == session_id)
            .max_by_key(|h| h.created_at)
        else {
            return Ok(HandoffChainResult {
                nodes: vec![node(&start)],
                edges: Vec::new(),
            });
        };
        let mut seen = vec![current.handoff_id.as_str()];
        loop {
            let parent = links.iter().rev().find(|h| {
                !seen.contains(&h.handoff_id.as_str())
                    && current.parent_handoff_id.as_ref().map_or_else(
                        || {
                            target(h) == current.source_session_id
                                && h.created_at <= current.created_at
                        },
                        |parent| *parent == h.handoff_id,
                    )
            });
            let Some(parent) = parent else { break };
            seen.push(&parent.handoff_id);
            current = parent;
        }
        let mut path = vec![current];
        loop {
            let last = path[path.len() - 1];
            let next = links
                .iter()
                .filter(|h| !path.iter().any(|p| p.handoff_id == h.handoff_id))
                .filter(|h| h.created_at >= last.created_at)
                .find(|h| h.parent_handoff_id.as_deref() == Some(last.handoff_id.as_str()))
                .or_else(|| {
                    links.iter().find(|h| {
                        h.parent_handoff_id.is_none()
                            && h.created_at >= last.created_at
                            && h.source_session_id == target(last)
                            && !path.iter().any(|p| p.handoff_id == h.handoff_id)
                    })
                });
            let Some(next) = next else { break };
            path.push(next);
        }
        let summary = |id: &str| sessions.get(id).ok().map(|r| r.session);
        let mut nodes = Vec::with_capacity(path.len() + 1);
        let mut edges = Vec::with_capacity(path.len());
        for h in &path {
            if nodes.is_empty() {
                let Some(first) = summary(&h.source_session_id) else {
                    continue;
                };
                nodes.push(node(&first));
            }
            let Some(next) = summary(&target(h)) else {
                break;
            };
            edges.push(HandoffChainEdge {
                handoff_id: h.handoff_id.clone(),
                from: h.source_session_id.clone(),
                to: next.session_id.clone(),
                reason: h.reason,
                at: h.launched_at.unwrap_or(h.created_at),
            });
            nodes.push(node(&next));
        }
        if nodes.is_empty() {
            nodes.push(node(&start));
        }
        Ok(HandoffChainResult { nodes, edges })
    }

    /// `handoff.deletePackage` (08 §3): removes only the files Switchbay wrote, and only
    /// from a package whose `meta.json` still matches the committed hash.
    fn delete_package(&self, sessions: &SessionManager, id: &str) -> Result<Handoff, JsonRpcError> {
        let (handoff, hash) = self
            .rows()?
            .into_iter()
            .find(|(h, _)| h.handoff_id == id)
            .ok_or_else(missing)?;
        if matches!(
            handoff.status,
            HandoffStatus::Draft
                | HandoffStatus::Ready
                | HandoffStatus::AwaitingSummary
                | HandoffStatus::Launching
        ) || self
            .drafts()
            .get(id)
            .is_some_and(|d| d.handoff.status == HandoffStatus::Launching)
        {
            return Err(invalid_state());
        }
        let dir = PathBuf::from(&handoff.package_dir);
        let in_place = dir
            .file_name()
            .is_some_and(|name| name == std::ffi::OsStr::new(id))
            && dir
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "handoffs");
        if !in_place || !self.verified_package(&handoff, hash.as_deref()) {
            return Err(error(
                RpcErrorKind::HandoffInvalidState,
                "the package is missing or was not written by Switchbay",
            ));
        }
        for name in PACKAGE_FILES {
            let path = dir.join(name);
            if package::is_local_file(&path, 64 * 1024 * 1024) {
                std::fs::remove_file(&path).map_err(|_| internal())?;
            }
        }
        // Fails, and keeps the folder, if the user added files of their own.
        if std::fs::remove_dir(&dir).is_err() {
            return Err(error(
                RpcErrorKind::HandoffInvalidState,
                "Switchbay removed its files; the folder still holds files it did not write",
            ));
        }
        sessions.notify_handoff(&handoff);
        Ok(handoff)
    }

    pub(crate) fn tick(&self, sessions: &SessionManager) {
        self.poll_summaries(sessions);
        let targets = self
            .drafts()
            .values()
            .filter_map(|draft| {
                matches!(
                    draft.handoff.status,
                    HandoffStatus::Launching | HandoffStatus::Launched
                )
                .then_some(draft.handoff.target_session_id.as_deref())
                .flatten()
                .map(|id| (draft.handoff.handoff_id.clone(), id.to_owned()))
            })
            .collect::<Vec<_>>();
        for (handoff_id, target_id) in targets {
            let Ok(target) = sessions.get(&target_id) else {
                continue;
            };
            let mut drafts = self.drafts();
            let Some(draft) = drafts.get_mut(&handoff_id) else {
                continue;
            };
            let mut h = draft.handoff.clone();
            let at = now_ms();
            // Only an exit of the run this handoff started counts: a resumed source
            // session carries its previous run's exit until the new run attaches.
            let early_exit = target.session.exit.as_ref().is_some_and(|exit| {
                h.launched_at
                    .is_some_and(|start| exit.at >= start && exit.at - start <= 10_000)
                    && exit.code.is_some_and(|code| code != 0)
            });
            match h.status {
                HandoffStatus::Launching | HandoffStatus::Launched if early_exit => {
                    h.status = HandoffStatus::Failed;
                    h.error = Some("target exited during startup".to_owned());
                }
                HandoffStatus::Launching
                    if !matches!(
                        target.session.state.state,
                        StateName::Starting | StateName::Exited
                    ) =>
                {
                    h.status = HandoffStatus::Launched;
                }
                HandoffStatus::Launched
                    if self.config.auto_complete_on_done
                        && target.session.state.state == StateName::Done =>
                {
                    h.status = HandoffStatus::Completed;
                    h.completed_at = Some(at);
                }
                _ => continue,
            }
            if self.save(sessions, &h, draft.hash.clone()).is_ok() {
                draft.handoff = h;
            }
        }
    }

    pub(crate) fn handle(
        &self,
        sessions: &SessionManager,
        method: &str,
        params: Value,
    ) -> Result<Value, JsonRpcError> {
        match method {
            "handoff.prepare" => encode(self.prepare(sessions, parse(params)?)?),
            "handoff.update" => encode(self.update(sessions, parse(params)?)?),
            "handoff.requestSummary" => encode(self.request_summary(sessions, parse(params)?)?),
            "handoff.launch" => encode(self.launch(sessions, &parse(params)?)?),
            "handoff.cancel" => encode(HandoffResult {
                handoff: self.cancel(sessions, &parse::<HandoffIdParams>(params)?.handoff_id)?,
            }),
            "handoff.get" => encode(self.get(&parse::<HandoffIdParams>(params)?.handoff_id)?),
            "handoff.chain" => {
                encode(self.chain_view(sessions, &parse::<HandoffChainParams>(params)?.session_id)?)
            }
            "handoff.resumeSource" => encode(self.resume_source(sessions, &parse(params)?)?),
            "handoff.deletePackage" => encode(HandoffResult {
                handoff: self
                    .delete_package(sessions, &parse::<HandoffIdParams>(params)?.handoff_id)?,
            }),
            "handoff.list" => {
                let p: HandoffListParams = parse(params)?;
                let drafts = self.drafts();
                let handoffs = self
                    .rows()?
                    .into_iter()
                    .map(|(mut h, _)| {
                        if let Some(draft) = drafts.get(&h.handoff_id) {
                            h.launch_prompt.clone_from(&draft.handoff.launch_prompt);
                        }
                        h
                    })
                    .filter(|h| {
                        p.status
                            .as_ref()
                            .is_none_or(|statuses| statuses.contains(&h.status))
                    })
                    .take(p.limit.unwrap_or(100) as usize)
                    .collect();
                encode(HandoffListResult { handoffs })
            }
            _ => Err(error(
                RpcErrorKind::MethodNotFound,
                "unknown handoff method",
            )),
        }
    }
}

fn node(s: &SessionSummary) -> HandoffChainNode {
    HandoffChainNode {
        session_id: s.session_id.clone(),
        agent: s.agent,
        profile_id: s.profile_id.clone(),
        name: s.name.clone(),
        state: s.state.clone(),
    }
}

fn require_worktree(path: &str) -> Result<PathBuf, JsonRpcError> {
    crate::session::manager::SessionManager::canonical_cwd(path)
        .map_err(|_| error(RpcErrorKind::WorktreeMissing, "source worktree is missing"))
}
