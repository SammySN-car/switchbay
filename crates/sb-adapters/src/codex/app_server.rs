//! Pinned Codex app-server launch and protocol envelopes (05 §3.3, §3.5).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::Plan;

pub const PINNED_VERSION: &str = "0.177.1";
pub const WS_TOKEN_ENV: &str = "SWITCHBAY_CODEX_WS_TOKEN";

#[must_use]
pub fn eligible(version: Option<&str>, allow_unpinned: bool) -> bool {
    version.is_some_and(|version| version == PINNED_VERSION || allow_unpinned)
}

#[must_use]
pub fn socket_path(data: &Path, leaf: &str) -> Option<PathBuf> {
    if leaf.len() != 8
        || !leaf
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    let socket = data.join("cx").join(leaf).join("s.sock");
    (socket.to_str()?.len() <= 100).then_some(socket)
}

pub struct RemotePlan {
    pub server: Vec<String>,
    pub tui: Vec<String>,
}

#[must_use]
pub fn remote_plan(plan: &Plan<'_>, address: &str, cwd: &Path, auth: bool) -> Option<RemotePlan> {
    // Profile overlays and --add-dir have documented native TUI semantics only. The
    // daemon creates new worktrees before it asks for a remote plan.
    if plan.config_profile.is_some() || plan.worktree || !cwd.is_absolute() {
        return None;
    }
    super::validate_extra(plan.extra).ok()?;
    let mut server = super::HUMAN_REVIEW.map(str::to_owned).to_vec();
    let mut tui_extra = Vec::new();
    let mut args = plan.extra.iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(flag, value)| (flag, Some(value)));
        if matches!(flag, "-p" | "--profile" | "--add-dir") {
            return None;
        }
        if matches!(flag, "--search" | "--no-alt-screen") {
            tui_extra.push(arg.clone());
            continue;
        }
        let value = inline.or_else(|| args.next().map(String::as_str))?;
        let target = match flag {
            "-c" if value
                .split_once('=')
                .is_some_and(|(key, _)| key.trim_start().starts_with("tui.")) =>
            {
                &mut tui_extra
            }
            "-c" | "--enable" | "--disable" => &mut server,
            _ => &mut tui_extra,
        };
        target.extend([flag.to_owned(), value.to_owned()]);
    }
    let local = Plan {
        extra: &tui_extra,
        ..*plan
    }
    .argv()
    .ok()?;
    let mut tui = vec!["--remote".into(), address.into()];
    if auth {
        tui.extend(["--remote-auth-token-env".into(), WS_TOKEN_ENV.into()]);
    }
    tui.extend(["-C".into(), cwd.to_str()?.into()]);
    tui.extend(local.into_iter().skip(1));
    Some(RemotePlan { server, tui })
}

#[must_use]
pub fn initialize(version: &str) -> Value {
    json!({
        "clientInfo": {"name":"switchbay","title":"Switchbay","version":version},
        "capabilities": {
            "experimentalApi": false,
            "requestAttestation": false,
            "optOutNotificationMethods": [
                "item/agentMessage/delta", "item/commandExecution/outputDelta",
                "item/fileChange/outputDelta", "item/plan/delta", "item/reasoning/summaryTextDelta",
                "item/reasoning/textDelta", "command/exec/outputDelta", "process/outputDelta",
                "thread/realtime/item/transcript/delta", "thread/realtime/outputAudio/delta",
                "thread/realtime/transcript/delta"
            ]
        }
    })
}

#[must_use]
pub fn validate_initialize(result: &Value, home: &Path) -> bool {
    fn normalize(path: &Path) -> String {
        sb_pty::winenv::normalize_path(path)
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_ascii_lowercase()
    }
    result["platformOs"] == "windows"
        && result["codexHome"].as_str().is_some_and(|actual| {
            let actual = Path::new(actual);
            actual.is_absolute() && home.is_absolute() && normalize(actual) == normalize(home)
        })
}
