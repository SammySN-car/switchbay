//! Per-run Antigravity CLI checks and setup.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read as _;
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_adapters::{agy, detect};
use sb_protocol::{ErrorKind, Source, StateName};
use sb_state::ClaimInput;
use serde_json::Value;

use crate::selfcheck::{SelfCheckCache, SelfCheckScope as Scope};

pub(super) const TITLE_WAIT: Duration = Duration::from_secs(15);
pub(super) const OSC_WAIT: Duration = Duration::from_secs(10);
pub(super) const HOOKS_CHECK: &str = "tuiHooks";
pub(super) const FOOTPRINT_CHECK: &str = "injection";
pub(super) const PROMPT_CHECK: &str = "resumePrompt";

pub(super) struct Usage {
    pub request: sb_pty::SpawnRequest,
    pub gate: Mutex<()>,
}

impl Usage {
    pub fn read(&self) -> Result<agy::quota::Report, &'static str> {
        let _refresh = self
            .gate
            .try_lock()
            .map_err(|_| "Antigravity quota refresh already running")?;
        let job =
            sb_pty::JobHandle::background().map_err(|_| "Could not start Antigravity usage")?;
        let mut child = job
            .spawn_background(&self.request, true)
            .map_err(|_| "Could not start Antigravity usage")?;
        drop(child.stdin.take());
        let stdout = child
            .stdout
            .take()
            .ok_or("Antigravity usage output is unavailable")?;
        let deadline = Duration::from_secs(20);
        let (status, output) = std::thread::scope(|scope| {
            let reader = scope.spawn(move || {
                let mut data = Vec::new();
                stdout.take(1024 * 1024 + 1).read_to_end(&mut data).ok()?;
                (data.len() <= 1024 * 1024).then_some(data)
            });
            let status = child
                .process
                .wait(deadline)
                .ok()
                .filter(|finished| *finished)
                .and_then(|_| child.process.process_exit_code().ok());
            drop(job);
            let _ = child.process.wait(Duration::from_secs(1));
            (status, reader.join().ok().flatten())
        });
        if status.is_none() {
            return Err("Antigravity usage timed out");
        }
        let payload: Value = output
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or("Antigravity returned no quota JSON")?;
        let report = agy::quota::Report::parse(&payload, super::manager::now_ms());
        if status == Some(0) || report.api_key {
            Ok(report)
        } else {
            Err("Antigravity usage was unavailable")
        }
    }
}

#[allow(clippy::struct_excessive_bools)]
pub(super) struct Run {
    pub usage: Option<Arc<Usage>>,
    pub settings: Option<PathBuf>,
    pub hooks_dir: Option<PathBuf>,
    pub user_settings: Option<PathBuf>,
    pub first_title: Option<Instant>,
    pub hooks_seen: bool,
    pub osc_seen: bool,
    pub osc_checked: bool,
    pub prompt_probe: bool,
    pub prompt_working: bool,
    pub pending_prompt: Option<String>,
    pub last_working: bool,
    pub list_price_usd: Option<f64>,
    pub context_percent: Option<f64>,
    pub osc_message: Option<(Instant, String)>,
    pub started: Instant,
}

impl Run {
    pub fn prepare(
        dir: &Path,
        relay: &Path,
        cfg: &Path,
        user_settings: Option<PathBuf>,
        inject: bool,
        hooks: bool,
    ) -> std::io::Result<Self> {
        let mut run = Self {
            usage: None,
            settings: None,
            hooks_dir: None,
            user_settings,
            first_title: None,
            hooks_seen: false,
            osc_seen: false,
            osc_checked: false,
            prompt_probe: false,
            prompt_working: false,
            pending_prompt: None,
            last_working: false,
            list_price_usd: None,
            context_percent: None,
            osc_message: None,
            started: Instant::now(),
        };
        if !inject {
            return Ok(run);
        }
        let (Some(relay), Some(cfg)) = (cmd_path(relay), cmd_path(cfg)) else {
            return Ok(run);
        };
        let settings = dir.join(agy::SETTINGS);
        let command = format!("{relay} agy title --cfg {cfg}");
        sb_ipc::security::write_file_user_only(&settings, agy::settings(&command).as_bytes())
            .map_err(std::io::Error::other)?;
        run.settings = Some(settings);
        if hooks {
            let hooks_dir = dir.join("agyws");
            let settings_dir = hooks_dir.join(".agents");
            std::fs::create_dir_all(&settings_dir)?;
            sb_ipc::security::write_file_user_only(
                &settings_dir.join("hooks.json"),
                agy::hooks(&relay, &cfg).as_bytes(),
            )
            .map_err(std::io::Error::other)?;
            run.hooks_dir = Some(hooks_dir);
        }
        Ok(run)
    }

    pub fn footprint_ok(&self) -> bool {
        !self
            .user_settings
            .as_deref()
            .and_then(read_title)
            .is_some_and(|command| {
                command
                    .to_ascii_lowercase()
                    .contains("switchbay-hook.exe agy title --cfg ")
            })
    }
}

fn cmd_path(path: &Path) -> Option<String> {
    fn safe(path: &Path) -> Option<String> {
        let text = path.to_str()?.trim_start_matches(r"\\?\");
        (path.is_absolute()
            && !text
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || "&|<>^%\"!".contains(c)))
        .then(|| text.to_owned())
    }
    safe(path).or_else(|| {
        let short = sb_pty::winenv::short_path(path).or_else(|| {
            // hook.json is written after chaining is resolved and already has an 8.3 name.
            Some(sb_pty::winenv::short_path(path.parent()?)?.join(path.file_name()?))
        })?;
        safe(&short)
    })
}

pub(super) fn settings_path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("USERPROFILE")?)
            .join(".gemini")
            .join("antigravity-cli")
            .join("settings.json"),
    )
}

pub(super) fn read_title(path: &Path) -> Option<String> {
    // Reparse points could redirect this one permitted read to a credential or database.
    for ancestor in path.ancestors().take(3) {
        if std::fs::symlink_metadata(ancestor).ok()?.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    if std::fs::metadata(path).ok()?.len() > 1024 * 1024 {
        return None;
    }
    let input = std::fs::read(path).ok()?;
    let settings: Value = serde_json::from_slice(&input).ok()?;
    let title = &settings["title"];
    (title["enabled"] != false)
        .then(|| title["command"].as_str())
        .flatten()
        .filter(|cmd| !cmd.is_empty())
        .map(str::to_owned)
}

pub(super) fn flags(
    exe: &detect::DetectedExe,
    env: &BTreeMap<OsString, OsString>,
    cache: &mut SelfCheckCache,
    version: &str,
    at: i64,
) -> agy::Flags {
    let read = |key| cache.flag(Scope::Agy, version, key);
    if let (Some(settings), Some(conversation), Some(prompt)) = (
        read("settingsFlag"),
        read("conversationFlag"),
        read("interactivePromptFlag"),
    ) {
        return agy::Flags {
            settings,
            conversation,
            prompt,
        };
    }
    let Some(result) = detect::launch_command(exe, &["--help".into()])
        .ok()
        .and_then(|(program, tail)| {
            sb_pty::winenv::run_captured(&program, &tail, Some(env), Duration::from_secs(3)).ok()
        })
        .filter(|run| !run.timed_out && run.exit_code == Some(0))
    else {
        return agy::Flags::default();
    };
    let flags = agy::Flags::from_help(&String::from_utf8_lossy(&result.stdout));
    for (key, value) in [
        ("settingsFlag", flags.settings),
        ("conversationFlag", flags.conversation),
        ("interactivePromptFlag", flags.prompt),
    ] {
        let _ = cache.record_flag(
            Scope::Agy,
            version,
            "SC-A01",
            key,
            Some(value),
            at,
            None,
            None,
            None,
        );
    }
    flags
}

pub(super) fn hook_claim(event: &str, payload: &Value) -> Option<ClaimInput> {
    let (state, detail, error_kind) = match event {
        "PreInvocation" | "PostToolUse" => (StateName::Working, None, None),
        "Stop"
            if payload["error"]
                .as_str()
                .is_some_and(|text| !text.is_empty()) =>
        {
            (StateName::Error, None, Some(ErrorKind::Api))
        }
        "Stop" if payload["fullyIdle"] == true => (StateName::Done, None, None),
        "Stop" if payload["fullyIdle"] == false => {
            (StateName::Working, Some("background".into()), None)
        }
        _ => return None,
    };
    Some(ClaimInput {
        source: Source::Hook,
        state,
        needs_you_kind: None,
        error_kind,
        detail,
        lock: None,
        exit_code: None,
    })
}

pub(super) fn conversation_from_screen(rows: &[String]) -> Option<String> {
    rows.iter().rev().find_map(|line| {
        let (_, args) = line.rsplit_once("--conversation")?;
        let id = args.strip_prefix([' ', '='])?.split_whitespace().next()?;
        sb_adapters::claude::is_session_id(id).then(|| id.into())
    })
}

pub(super) fn forbidden_home(name: &str) -> bool {
    ["USERPROFILE", "HOME", "GEMINI_CLI_HOME"]
        .iter()
        .any(|key| name.eq_ignore_ascii_case(key))
}
