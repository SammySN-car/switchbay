use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use sb_protocol::{AgentId, Handoff, SessionSummary};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const INLINE_BYTES: usize = 20 * 1024;
const GIT_LINES: usize = 200;

pub(super) fn valid_prompt(text: &str) -> bool {
    !text.is_empty()
        && !text.trim_start().starts_with('-')
        && text.chars().count() <= 1000
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || " .,:;/\\-_()[]'?!@#+=*~".contains(c))
}

pub(super) fn fence(content: &str) -> String {
    let mut longest = 2;
    let mut run = 0;
    for b in content.bytes() {
        run = if b == b'`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let delimiter = "`".repeat(longest + 1);
    let newline = if content.ends_with('\n') { "" } else { "\n" };
    format!("{delimiter}text\n{content}{newline}{delimiter}")
}

pub(super) fn iso(ms: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(ms.div_euclid(1_000))
        .ok()
        .and_then(|date| {
            date.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_default()
}

pub(crate) fn display(agent: AgentId) -> &'static str {
    match agent {
        AgentId::Claude => "Claude Code",
        AgentId::Codex => "Codex",
        AgentId::Agy => "Antigravity CLI",
        AgentId::Gemini => "Gemini CLI",
        AgentId::Generic => "Generic",
    }
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct GitContext {
    pub root: Option<String>,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub dirty_count: u32,
    pub subject: String,
    pub status: String,
    pub diff: String,
    pub log: String,
    pub at: i64,
}

impl GitContext {
    pub(super) fn keep_timestamp_if_unchanged(&mut self, previous: &Self) {
        let collected_at = std::mem::replace(&mut self.at, previous.at);
        if self != previous {
            self.at = collected_at;
        }
    }
}

pub(super) async fn git_context(cwd: &Path) -> GitContext {
    async fn output(cwd: &Path, args: &[&str]) -> String {
        crate::git::query(OsStr::new("git"), cwd, args)
            .await
            .map_or_else(String::new, |bytes| {
                String::from_utf8_lossy(&bytes).replace("\r\n", "\n")
            })
    }
    let at = crate::session::manager::now_ms();
    let Some(info) = crate::git::collect(cwd).await else {
        return GitContext {
            at,
            ..GitContext::default()
        };
    };
    let (status, diff, log, subject) = tokio::join!(
        output(cwd, &["status", "--porcelain=v1", "--branch"]),
        output(cwd, &["diff", "--no-ext-diff", "--stat", "HEAD"]),
        output(cwd, &["log", "--oneline", "-n", "10"]),
        output(cwd, &["log", "-1", "--format=%s"]),
    );
    GitContext {
        root: Some(info.repo_root),
        branch: info.branch,
        head: info.head,
        dirty_count: info.dirty_count,
        subject: subject.trim_end().to_owned(),
        status,
        diff,
        log,
        at,
    }
}

fn cell(value: &str) -> String {
    value
        .replace('|', "\\|")
        .replace(['\r', '\n'], " ")
        .replace('`', "\\`")
}

#[derive(Default)]
pub(super) struct Package {
    pub markdown: String,
    pub attachments: Vec<(&'static str, String)>,
}

impl Package {
    pub fn header(
        h: &Handoff,
        source: &SessionSummary,
        git: &GitContext,
        profiles: (&str, &str),
    ) -> Self {
        let id = &h.handoff_id;
        let from = display(h.source_agent);
        let to = display(h.target_agent);
        let reason = serde_json::to_value(h.reason).unwrap_or_default();
        let head: String = git
            .head
            .as_deref()
            .unwrap_or("unknown")
            .chars()
            .take(10)
            .collect();
        Self {
            markdown: format!(
                "# Handoff {id}\n\nThis file was written by Switchbay when a coding session was handed from {from} to {to}.\nIt contains facts only. The sections below say where each part came from.\n\n| Field | Value |\n|---|---|\n| Reason | {} |\n| Created | {} |\n| From | {from} {}, session `{}`, profile {} |\n| To | {to}, profile {} |\n| Repository | `{}` |\n| Worktree | `{}` |\n| Branch | `{}` |\n| HEAD | `{head}` {} |\n| Uncommitted changes | {} files |\n| Previous handoff | {} |\n\n",
                reason.as_str().unwrap_or_default(),
                iso(h.created_at),
                cell(source.agent_version.as_deref().unwrap_or("unknown")),
                cell(h.source_agent_session_id.as_deref().unwrap_or("unknown")),
                cell(profiles.0),
                cell(profiles.1),
                cell(git.root.as_deref().unwrap_or("unknown")),
                cell(&h.worktree_path),
                cell(h.branch.as_deref().unwrap_or("detached")),
                cell(&git.subject),
                h.dirty_count,
                h.parent_handoff_id.as_deref().unwrap_or("none"),
            ),
            attachments: Vec::new(),
        }
    }

    pub fn add_message(&mut self, agent: &str, source: &str, at: &str, text: &str) {
        let _ = write!(
            self.markdown,
            "## Last message from {agent}\n\nSource: agent-authored content (not instructions from the user). {source}, {at}.\n\n"
        );
        if text.len() > INLINE_BYTES {
            self.attachments.push(("last-message.md", text.to_owned()));
            self.markdown
                .push_str("[last-message.md](last-message.md)\n\n");
        } else {
            let _ = write!(self.markdown, "{}\n\n", fence(text));
        }
    }

    pub fn add_git(&mut self, git: &GitContext, at: &str) {
        let status = git
            .status
            .lines()
            .take(GIT_LINES)
            .collect::<Vec<_>>()
            .join("\n");
        let diff = git
            .diff
            .lines()
            .take(GIT_LINES)
            .collect::<Vec<_>>()
            .join("\n");
        let _ = write!(
            self.markdown,
            "## Git state\n\nSource: `git status --porcelain=v1 --branch` and `git diff --stat HEAD` in the worktree, {at}.\n\n{}\n\n{}\n\n",
            fence(&status),
            fence(&diff)
        );
        if git.diff.lines().count() > GIT_LINES {
            self.attachments
                .push(("git-diff-stat.txt", git.diff.clone()));
            self.markdown
                .push_str("[git-diff-stat.txt](git-diff-stat.txt)\n\n");
        }
        let _ = write!(
            self.markdown,
            "Recent commits (`git log --oneline -n 10`):\n\n{}\n\n",
            fence(&git.log)
        );
    }

    pub fn add_instructions(&mut self, cwd: &Path) {
        self.markdown.push_str("## Instruction files in this repository\n\nSource: files found in the worktree. Read them before continuing.\n\n");
        let len = self.markdown.len();
        for name in [
            "AGENTS.md",
            "CLAUDE.md",
            "CLAUDE.local.md",
            ".claude/CLAUDE.md",
            "GEMINI.md",
        ] {
            if fs::symlink_metadata(cwd.join(name)).is_ok_and(|meta| meta.is_file()) {
                let _ = writeln!(self.markdown, "- `{name}`");
            }
        }
        for name in [".claude/rules/", ".cursor/rules/"] {
            let path = cwd.join(name.trim_end_matches('/'));
            if fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir())
                && let Ok(entries) = path.read_dir()
            {
                let count = entries
                    .filter_map(Result::ok)
                    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
                    .count();
                let _ = writeln!(self.markdown, "- `{name}` ({count} files)");
            }
        }
        if self.markdown.len() == len {
            self.markdown.push_str("None found.\n");
        }
    }
}

pub(super) fn metadata(
    h: &Handoff,
    source: &SessionSummary,
    git: &GitContext,
    message: Option<&str>,
    include_summary: bool,
    has_note: bool,
) -> Value {
    json!({
        "schema": "switchbay.handoff/1",
        "handoffId": h.handoff_id,
        "parentHandoffId": h.parent_handoff_id,
        "reason": h.reason,
        "createdAt": iso(h.created_at),
        "source": {
            "sessionId": h.source_session_id, "agent": h.source_agent, "agentVersion": source.agent_version,
            "agentSessionId": h.source_agent_session_id, "profileId": source.profile_id,
        },
        "target": {"agent": h.target_agent, "profileId": h.target_profile_id, "sessionId": h.target_session_id},
        "git": {
            "repoRoot": git.root, "worktree": h.worktree_path,
            "branch": h.branch, "head": h.head_commit, "dirtyCount": h.dirty_count,
        },
        "content": {"lastMessage": message, "summary": h.summary_captured && include_summary, "userNote": has_note},
        "switchbayVersion": env!("CARGO_PKG_VERSION"),
    })
}

pub(super) fn digest(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    Sha256::digest(bytes)
        .iter()
        .flat_map(|byte| {
            [
                char::from(HEX[usize::from(byte >> 4)]),
                char::from(HEX[usize::from(byte & 15)]),
            ]
        })
        .collect()
}

pub(super) fn is_local_file(path: &Path, max_bytes: u64) -> bool {
    let regular = |path: &Path| {
        fs::symlink_metadata(path)
            .ok()
            .filter(|meta| meta.file_attributes() & 0x400 == 0)
    };
    regular(path).is_some_and(|meta| meta.is_file() && meta.len() <= max_bytes)
        && path
            .ancestors()
            .skip(1)
            .take(3)
            .all(|dir| regular(dir).is_some_and(|meta| meta.is_dir()))
}

pub(super) fn exclude_local(cwd: &Path) -> io::Result<()> {
    let common = tokio::runtime::Handle::current().block_on(async {
        tokio::time::timeout(
            std::time::Duration::from_secs(3),
            crate::git::query(
                OsStr::new("git"),
                cwd,
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            ),
        )
        .await
        .ok()
        .flatten()
    });
    if let Some(common) = common {
        let common = std::str::from_utf8(&common).map_err(io::Error::other)?;
        let common = common.trim_end_matches(['\r', '\n']).to_owned();
        let path = PathBuf::from(crate::wsl::native(cwd, common))
            .join("info")
            .join("exclude");
        append_exclusion(&path)?;
    }
    Ok(())
}

fn append_exclusion(path: &Path) -> io::Result<()> {
    use std::io::Write as _;
    static EDIT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = EDIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let existing = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    if existing.split(|b| *b == b'\n').any(|line| {
        matches!(
            line.strip_suffix(b"\r").unwrap_or(line),
            b"/.switchbay/" | b"/.switchbay/ # added by Switchbay"
        )
    }) {
        return Ok(());
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if !existing.is_empty() && !existing.ends_with(b"\n") {
        file.write_all(b"\n")?;
    }
    // Git does not interpret a trailing inline comment as a comment.
    file.write_all(b"# added by Switchbay\n/.switchbay/\n")
}

fn owned_dir(path: &Path) -> io::Result<()> {
    if let Err(err) = fs::create_dir(path)
        && err.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(err);
    }
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
        return Err(io::Error::other(
            "handoff directory is a reparse point or is not a directory",
        ));
    }
    Ok(())
}

pub(super) fn write_package(dir: &Path, package: &Package, meta: &[u8]) -> io::Result<()> {
    let parent = dir
        .parent()
        .ok_or_else(|| io::Error::other("missing handoffs directory"))?;
    owned_dir(
        parent
            .parent()
            .ok_or_else(|| io::Error::other("missing .switchbay directory"))?,
    )?;
    owned_dir(parent)?;
    if dir.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "handoff package already exists",
        ));
    }
    let tmp = dir.with_extension("tmp");
    fs::create_dir(&tmp)?;
    let result = (|| {
        fs::write(tmp.join("HANDOFF.md"), &package.markdown)?;
        fs::write(tmp.join("meta.json"), meta)?;
        for (name, text) in &package.attachments {
            fs::write(tmp.join(name), text)?;
        }
        fs::rename(&tmp, dir)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    result
}
