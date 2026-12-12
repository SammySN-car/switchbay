//! Antigravity CLI TUI and its per-run title relay (05 §4A).

use std::path::Path;

use sb_protocol::QuotaWindow;
use sb_state::{ClaimInput, ParsedSignal};
use serde_json::{Value, json};

pub mod inventory;
pub mod quota;

pub const SETTINGS: &str = "agy-settings.json";

#[derive(Clone, Copy, Default)]
pub struct Flags {
    pub settings: bool,
    pub conversation: bool,
    pub prompt: bool,
}

impl Flags {
    #[must_use]
    pub fn from_help(help: &str) -> Self {
        let flags: Vec<_> = help
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | '[' | ']'))
            .collect();
        Self {
            settings: flags.contains(&"--settings"),
            conversation: flags.contains(&"--conversation"),
            prompt: flags.contains(&"--prompt-interactive"),
        }
    }
}

pub struct Plan<'a> {
    pub flags: Flags,
    pub settings: Option<&'a Path>,
    pub hooks_dir: Option<&'a Path>,
    pub resume: Option<Option<&'a str>>,
    pub model: Option<&'a str>,
    pub prompt: Option<&'a str>,
    pub extra: &'a [String],
}

impl Plan<'_> {
    #[must_use]
    pub fn argv(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(id) = self.resume {
            if let Some(id) = id.filter(|id| self.flags.conversation && claude_uuid(id)) {
                args.extend(["--conversation".into(), id.into()]);
            } else {
                args.push("--continue".into());
            }
        }
        if let Some(path) = self.settings.filter(|_| self.flags.settings) {
            args.extend(["--settings".into(), path.to_string_lossy().into_owned()]);
        }
        if let Some(dir) = self.hooks_dir {
            args.extend(["--add-dir".into(), dir.to_string_lossy().into_owned()]);
        }
        if self.resume.is_none()
            && let Some(model) = self.model
        {
            args.extend(["--model".into(), model.into()]);
        }
        if let Some(prompt) = self.prompt.filter(|_| self.flags.prompt) {
            args.extend(["-i".into(), prompt.into()]);
        }
        args.extend_from_slice(self.extra);
        args
    }
}

fn claude_uuid(id: &str) -> bool {
    crate::claude::is_session_id(id)
}

/// Rejects every unlisted flag, including flags which select a permission bypass.
///
/// # Errors
/// Returns the first argument outside the documented list.
pub fn validate_extra(extra: &[String]) -> Result<(), String> {
    let mut args = extra.iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(key, value)| (key, Some(value)));
        match flag {
            "--sandbox" if inline.is_none() => {}
            "--model" | "--effort" | "--agent" | "--add-dir" | "--mode" | "--project"
            | "--new-project" | "--log-file" => {
                let value = inline.or_else(|| args.next().map(String::as_str));
                if value.is_none_or(|v| {
                    v.is_empty()
                        || v.starts_with('-')
                        || (flag == "--mode" && !matches!(v, "plan" | "accept-edits"))
                }) {
                    return Err(arg.clone());
                }
            }
            _ => return Err(arg.clone()),
        }
    }
    Ok(())
}

#[must_use]
pub fn settings(command: &str) -> String {
    format!(
        "{{\n  \"title\": {{\n    \"type\": \"command\",\n    \"command\": {},\n    \"enabled\": true\n  }}\n}}\n",
        json!(command),
    )
}

#[must_use]
pub fn hooks(relay: &str, cfg: &str) -> String {
    let command = |event| json!({"type":"command","command": format!("{relay} agy {event} --cfg {cfg}"),"timeout":5});
    format!(
        "{}\n",
        serde_json::to_string_pretty(&json!({
            "switchbay-bridge": {
                "enabled": true,
                "SessionStart": [command("SessionStart")],
                "PreInvocation": [command("PreInvocation")],
                "PostToolUse": [{"matcher":"*","hooks":[command("PostToolUse")]}],
                "Stop": [command("Stop")],
            }
        }))
        .unwrap_or_default()
    )
}

pub struct Title {
    pub claim: Option<ClaimInput>,
    pub conversation: Option<String>,
    pub cwd: Option<String>,
    pub windows: Vec<QuotaWindow>,
    pub context_percent: Option<f64>,
    pub list_price_usd: Option<f64>,
}

impl Title {
    #[must_use]
    pub fn parse(payload: &Value, was_working: bool, at: i64) -> Self {
        let quota = quota::Report::parse(payload, at);
        Self {
            claim: match sb_state::map_agy_title_json(payload, was_working) {
                ParsedSignal::Claim(claim) => Some(claim),
                _ => None,
            },
            conversation: payload["conversation_id"]
                .as_str()
                .filter(|id| claude_uuid(id))
                .map(str::to_owned),
            cwd: payload["workspace"]["current_dir"]
                .as_str()
                .map(str::to_owned),
            windows: quota.windows,
            context_percent: quota.context_percent,
            list_price_usd: quota.estimated_cost_usd,
        }
    }
}
