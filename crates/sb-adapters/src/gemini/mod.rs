//! Gemini CLI launch planning and hook events (05 §4).

use std::sync::OnceLock;

use sb_protocol::{NeedsYouKind, Source, StateName};
use sb_state::ClaimInput;
use sb_store::redact::Redactor;
use serde_json::Value;

pub mod defaults;
pub mod inventory;
pub mod osc9;
pub mod screen;
pub mod title;

pub const CONSUMER_BANNER: &str = "Google stopped serving Gemini CLI for personal Google accounts on 18 June 2026. Use Antigravity CLI, or sign Gemini CLI in with a Gemini API key (pick Use Gemini API Key in the pane) or a Code Assist Standard/Enterprise licence. Free API keys have a daily limit that resets at midnight Pacific time.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeMode {
    A,
    B,
}

pub struct Plan<'a> {
    pub id: Option<&'a str>,
    pub resume: bool,
    pub worktree: Option<(&'a str, WorktreeMode)>,
    pub model: Option<&'a str>,
    pub prompt: Option<&'a str>,
    pub extra: &'a [String],
}

impl Plan<'_> {
    /// Render the documented Gemini interactive launch or resume argv.
    ///
    /// # Errors
    /// Returns the name of an invalid argument.
    pub fn argv(&self) -> Result<Vec<String>, String> {
        validate_extra(self.extra)?;
        let mut args = Vec::new();
        if let Some(id) = self.id {
            if !crate::claude::is_session_id(id) {
                return Err("invalid Gemini session id".into());
            }
            let flag = if self.resume {
                "--resume"
            } else {
                "--session-id"
            };
            args.extend([flag.into(), id.into()]);
        }
        if let Some((name, mode)) = self.worktree {
            if !valid_worktree_name(name) {
                return Err("invalid Gemini worktree name".into());
            }
            if mode == WorktreeMode::A && !self.resume {
                args.extend(["--worktree".into(), name.into()]);
            }
        }
        if !self.resume
            && let Some(model) = self.model
        {
            if model.starts_with('-') || model.contains('\0') {
                return Err("-m".into());
            }
            args.extend(["-m".into(), model.into()]);
        }
        args.extend_from_slice(self.extra);
        if let Some(prompt) = self.prompt.filter(|p| !p.is_empty()) {
            // Inline form prevents a prompt beginning with '-' from being parsed as a switch.
            if prompt.starts_with('-') {
                args.push(format!("-i={prompt}"));
            } else {
                args.extend(["-i".into(), prompt.into()]);
            }
        }
        Ok(args)
    }
}

#[must_use]
pub fn valid_worktree_name(name: &str) -> bool {
    (1..=63).contains(&name.len())
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

/// Validate Gemini interactive extra args against the documented allowlist.
///
/// # Errors
/// Returns the name of the first invalid flag.
pub fn validate_extra(extra: &[String]) -> Result<(), String> {
    let mut args = extra.iter().peekable();
    while let Some(arg) = args.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
        match flag {
            "-s" | "--sandbox" | "--screen-reader" | "-d" | "--debug" | "--skip-trust"
                if inline.is_none() => {}
            "-m" | "--approval-mode" => {
                let value = inline
                    .or_else(|| args.next().map(String::as_str))
                    .ok_or_else(|| flag.to_owned())?;
                if value.is_empty()
                    || value.starts_with('-')
                    || value.contains('\0')
                    || flag == "--approval-mode" && !matches!(value, "default" | "plan")
                {
                    return Err(flag.into());
                }
            }
            "--include-directories" | "-e" | "--extensions" | "--policy" => {
                if inline.is_none() {
                    while args.peek().is_some_and(|v| !v.starts_with('-')) {
                        if args.next().is_some_and(|v| v.contains('\0')) {
                            return Err(flag.into());
                        }
                    }
                } else if inline.is_some_and(|v| v.contains('\0')) {
                    return Err(flag.into());
                }
            }
            _ => return Err(flag.into()),
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct HookOutcome {
    pub claim: Option<ClaimInput>,
    pub cwd: Option<String>,
    pub last_message: Option<String>,
    pub note: Option<&'static str>,
}

fn redactor() -> &'static Redactor {
    static REDACTOR: OnceLock<Redactor> = OnceLock::new();
    REDACTOR.get_or_init(Redactor::default)
}

#[must_use]
pub fn on_hook(event: &str, body: &Value) -> HookOutcome {
    let mut out = HookOutcome::default();
    let (state, kind, detail) = match event {
        "SessionStart" => {
            out.cwd = body["cwd"].as_str().map(str::to_owned);
            (StateName::Idle, None, None)
        }
        "BeforeAgent" | "BeforeTool" | "AfterTool" => (StateName::Working, None, None),
        "AfterAgent" => {
            out.last_message = body["prompt_response"]
                .as_str()
                .map(|s| redactor().redact_truncated(s, 32_768));
            (StateName::Done, None, None)
        }
        "Notification" if body["notification_type"] == "ToolPermission" => (
            StateName::NeedsYou,
            Some(NeedsYouKind::Permission),
            body["message"]
                .as_str()
                .map(|s| redactor().redact_truncated(s, 300)),
        ),
        _ => {
            out.note = match event {
                "PreCompress" => Some("Gemini compressed its context"),
                "SessionEnd" => Some("Gemini session ended"),
                _ => None,
            };
            return out;
        }
    };
    out.claim = Some(ClaimInput {
        source: Source::Hook,
        state,
        needs_you_kind: kind,
        error_kind: None,
        detail,
        lock: None,
        exit_code: None,
    });
    out
}
