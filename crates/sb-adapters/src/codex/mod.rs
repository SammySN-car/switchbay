//! Codex interactive TUI adapter (05 §3.3–3.4).

pub mod app_server;
pub mod approvals;
pub mod inventory;
pub mod lifecycle;
pub mod quota;
pub mod ws;

use std::sync::OnceLock;

use regex::Regex;
use sb_protocol::{AgentId, NeedsYouKind};
use sb_state::ParsedSignal;

const NOTIFICATIONS: [&str; 6] = [
    "-c",
    "tui.notification_method=osc9",
    "-c",
    "tui.notification_condition=always",
    "-c",
    "tui.notifications=['approval-requested','plan-mode-prompt','async-question']",
];
/// A human reviews every approval. Codex 0.177 may default eligible sessions to
/// `auto_review` (a Codex subagent decides); Switchbay never lets anything but a person approve.
pub const HUMAN_REVIEW: [&str; 2] = ["-c", "approvals_reviewer=user"];
pub const ENV_REMOVE: &[&str] = &[
    "TMUX",
    "TMUX_PANE",
    "STY",
    "VTE_VERSION",
    "TERM_PROGRAM",
    "WT_SESSION",
    "ZELLIJ*",
];

#[derive(Clone, Copy)]
pub struct Plan<'a> {
    pub resume: bool,
    pub thread: Option<&'a str>,
    pub worktree: bool,
    pub model: Option<&'a str>,
    pub config_profile: Option<&'a str>,
    pub extra: &'a [String],
    pub prompt: Option<&'a str>,
}

impl Plan<'_> {
    /// Render the Codex TUI's interactive launch or resume command.
    ///
    /// # Errors
    /// Returns the name of an invalid argument.
    pub fn argv(&self) -> Result<Vec<String>, String> {
        validate_extra(self.extra)?;
        let mut args = vec!["--no-daemon".to_string()];
        if self.worktree && !self.resume {
            args.push("--worktree".into());
        }
        args.extend(NOTIFICATIONS.map(str::to_owned));
        args.extend(HUMAN_REVIEW.map(str::to_owned));
        if self.resume {
            args.push("resume".into());
            if let Some(id) = self.thread.filter(|id| crate::claude::is_session_id(id)) {
                args.push(id.to_owned());
            }
        } else {
            for (flag, value) in [("-m", self.model), ("-p", self.config_profile)] {
                if let Some(value) = value {
                    if value.starts_with('-') || value.contains('\0') {
                        return Err(flag.into());
                    }
                    args.extend([flag.into(), value.into()]);
                }
            }
        }
        args.extend_from_slice(self.extra);
        if let Some(prompt) = self.prompt.filter(|prompt| !prompt.is_empty()) {
            if prompt.starts_with('-') {
                args.push("--".into());
            }
            args.push(prompt.into());
        }
        Ok(args)
    }
}

/// Validate the TUI-only extra argument allowlist.
///
/// # Errors
/// Returns the first disallowed flag or the name of a flag with an invalid value.
pub fn validate_extra(extra: &[String]) -> Result<(), String> {
    let mut argv = extra.iter();
    while let Some(argument) = argv.next() {
        let (flag, inline) = argument
            .split_once('=')
            .map_or((argument.as_str(), None), |(k, v)| (k, Some(v)));
        if matches!(flag, "--search" | "--no-alt-screen") && inline.is_none() {
            continue;
        }
        if !matches!(
            flag,
            "-m" | "--model"
                | "-p"
                | "--profile"
                | "-s"
                | "--sandbox"
                | "-a"
                | "--ask-for-approval"
                | "--add-dir"
                | "--enable"
                | "--disable"
                | "-c"
        ) {
            return Err(flag.to_owned());
        }
        let value = inline
            .or_else(|| argv.next().map(String::as_str))
            .ok_or_else(|| flag.to_owned())?;
        if value.is_empty() || value.starts_with('-') || value.contains('\0') {
            return Err(flag.to_owned());
        }
        let accepted = match flag {
            "-a" | "--ask-for-approval" => value == "on-request",
            "-s" | "--sandbox" => matches!(value, "read-only" | "workspace-write"),
            "-c" => {
                let clean: String = value
                    .chars()
                    .filter(|c| !c.is_whitespace() && !matches!(c, '\'' | '"'))
                    .flat_map(char::to_lowercase)
                    .collect();
                clean.split_once('=').is_some_and(|(key, _)| {
                    !key.is_empty()
                        && !matches!(
                            key,
                            "tui.notification_condition"
                                | "tui.notification_method"
                                | "tui.notifications"
                        )
                }) && !clean.contains("approval")
                    && !clean.contains("trust_level")
                    && !clean.contains("sandbox_mode=danger")
            }
            _ => true,
        };
        if !accepted {
            return Err(flag.to_owned());
        }
    }
    Ok(())
}

#[must_use]
pub fn osc7501(payload: &str, seen_root: bool) -> ParsedSignal {
    sb_state::map_osc7501(AgentId::Codex, payload, seen_root)
}

#[must_use]
pub fn osc9(payload: &str) -> ParsedSignal {
    let ParsedSignal::Claim(mut claim) = sb_state::map_osc9(payload) else {
        return sb_state::map_osc9(payload);
    };
    claim.needs_you_kind = Some(
        if payload.starts_with("Question:") || payload.starts_with("Plan mode prompt:") {
            NeedsYouKind::Question
        } else {
            NeedsYouKind::Permission
        },
    );
    claim.detail = None;
    ParsedSignal::Claim(claim)
}

/// Extracts the native UUID from the final 8 KiB of terminal output.
#[must_use]
pub fn exit_id(raw: &[u8]) -> Option<String> {
    static TERMINAL_CONTROLS: OnceLock<Option<Regex>> = OnceLock::new();
    static BANNER: OnceLock<Option<Regex>> = OnceLock::new();
    let text = String::from_utf8_lossy(&raw[raw.len().saturating_sub(8192)..]);
    let controls = TERMINAL_CONTROLS
        .get_or_init(|| {
            Regex::new(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\))").ok()
        })
        .as_ref()?;
    let text = controls.replace_all(&text, "");
    let banner = BANNER.get_or_init(|| {
        Regex::new(r"(?m)^(?:[\t ]*codex(?:[\t ]+--remote[\t ]+\S+)?[\t ]+resume[\t ]+|Session ID: )([0-9a-f-]{36})[\t \r]*$").ok()
    }).as_ref()?;
    banner
        .captures_iter(&text)
        .filter_map(|c| c.get(1))
        .map(|c| c.as_str())
        .filter(|id| crate::claude::is_session_id(id))
        .last()
        .map(str::to_owned)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Newline {
    #[default]
    EscapeCr,
    Win32,
    Disabled,
}

impl Newline {
    #[must_use]
    pub const fn bytes(self) -> &'static [u8] {
        match self {
            Self::EscapeCr => b"\x1b\r",
            Self::Win32 => b"\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_",
            Self::Disabled => b"",
        }
    }

    #[must_use]
    pub const fn on_submission(self) -> Self {
        match self {
            Self::EscapeCr => Self::Win32,
            Self::Win32 | Self::Disabled => Self::Disabled,
        }
    }
}
