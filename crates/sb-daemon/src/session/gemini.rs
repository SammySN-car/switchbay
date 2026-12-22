//! Gemini daemon launch policy and the worktree fallback.

use std::ffi::OsString;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sb_adapters::gemini::{WorktreeMode, defaults, valid_worktree_name};
use sb_protocol::{
    JsonRpcError, NeedsYouKind, RpcErrorKind, Source, StateName, TitleSignalCapability,
    WorktreeCreatedBy, WorktreeInfo,
};
use sb_state::ClaimInput;
use serde_json::{Value, json};

use super::env::SessionEnv;
use super::launch::{invalid_params, rpc_err};

pub(super) const DEFAULTS: &str = "gemini-system-defaults.json";
/// SC-G02 reason when Gemini printed that it skipped the injected defaults file (Gemini 0.73+
/// loads system settings only from folders an administrator owns).
pub(super) const HOOKS_SETTINGS_SKIPPED: &str = "Gemini status: title + OSC 9 (hooks inactive: this Gemini version ignores Switchbay's settings file; scripts\\gemini-hooks.ps1 installs an administrator-owned copy it accepts)";

/// An administrator-installed copy of the hooks (11 §4.6), which Gemini 0.73+ accepts because
/// `Program Files` passes its owner and write-permission check where the user's folders do not.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Machine {
    pub defaults: PathBuf,
}

/// Finds the machine-wide install under `Program Files\Switchbay` and checks that it is the one
/// this build would write: the defaults file must be byte-identical to the rendered one for the
/// installed relay, and the relay must match the relay shipped with this daemon. A stale or
/// partial install is ignored (and logged), so launches fall back to the per-session file.
pub(super) fn machine_install(
    base: &std::collections::BTreeMap<OsString, OsString>,
    shipped_relay: &Path,
) -> Option<Machine> {
    machine_install_with(base, shipped_relay, relay_protocol)
}

fn machine_install_with(
    base: &std::collections::BTreeMap<OsString, OsString>,
    shipped_relay: &Path,
    protocol: impl Fn(&Path) -> Option<String>,
) -> Option<Machine> {
    // Debug builds let tests point this at an empty folder, so a machine-wide install on the
    // developer's own machine cannot change their results. Compiled out of release builds.
    #[cfg(debug_assertions)]
    let program_files = std::env::var_os("SWITCHBAY_PROGRAM_FILES").map(PathBuf::from);
    #[cfg(not(debug_assertions))]
    let program_files: Option<PathBuf> = None;
    let root = program_files
        .or_else(|| from_base(base, "ProgramFiles"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join("Switchbay");
    let relay = root.join("bin").join("switchbay-hook.exe");
    let defaults = root.join("gemini").join("system-defaults.json");
    if !relay.is_file() && !defaults.is_file() {
        return None;
    }
    let expected = defaults::machine_defaults(&relay)?;
    let current = std::fs::read(&defaults)
        .ok()
        .and_then(|bytes| defaults::parse_settings(&bytes))
        .is_some_and(|installed| {
            serde_json::from_str::<Value>(&expected).is_ok_and(|rendered| installed == rendered)
        });
    // The installed relay must speak the protocol of the shipped one. Comparing the answers, not
    // the bytes, keeps the install valid across rebuilds. When no shipped relay exists (a
    // development daemon may not stage one) any installed relay that answers is accepted.
    let relay_current = match (protocol(&relay), protocol(shipped_relay)) {
        (Some(installed), Some(shipped)) => installed == shipped,
        (Some(_), None) => !shipped_relay.is_file(),
        (None, _) => false,
    };
    if current && relay_current {
        Some(Machine { defaults })
    } else {
        tracing::warn!(
            event = "gemini.machine_hooks.stale",
            defaults_current = current,
            relay_current,
            "run scripts\\gemini-hooks.ps1 install again"
        );
        None
    }
}
/// What `switchbay-hook --protocol` prints, or `None` if the file is missing, too old to answer,
/// or does not finish within a few seconds.
fn relay_protocol(relay: &Path) -> Option<String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut child = Command::new(relay)
        .arg("--protocol")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait().ok()? {
            Some(status) if status.success() => break,
            Some(_) => return None,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut text).ok()?;
    let text = text.trim();
    text.starts_with("switchbay-hook-protocol ")
        .then(|| text.to_owned())
}

pub(super) const ENV_REMOVE: &[&str] = &[
    "GEMINI_CLI_SYSTEM_SETTINGS_PATH",
    "GEMINI_CLI_WORKTREE_HANDLED",
];

// These are independent Gemini preferences and checks.
#[allow(clippy::struct_excessive_bools)]
pub(super) struct Policy {
    pub trusted: bool,
    pub enabled: bool,
    pub consumer: bool,
    pub notified: bool,
    pub worktree_a: bool,
    admin: Option<Value>,
}

fn settings(path: &Path) -> Option<Value> {
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > 1_048_576 {
        return None;
    }
    let mut data = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(1_048_577)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() <= 1_048_576)
        .then(|| defaults::parse_settings(&data))
        .flatten()
}

fn from_base(base: &std::collections::BTreeMap<OsString, OsString>, name: &str) -> Option<PathBuf> {
    base.iter()
        .find(|(key, _)| key.to_string_lossy().eq_ignore_ascii_case(name))
        .map(|(_, val)| PathBuf::from(val))
}

impl Policy {
    pub fn read(
        env: &SessionEnv,
        base: &std::collections::BTreeMap<OsString, OsString>,
        cwd: &Path,
    ) -> Self {
        let home = env
            .get("GEMINI_CLI_HOME")
            .or_else(|| env.get("USERPROFILE"))
            .map(|p| PathBuf::from(p).join(".gemini"));
        let admin_dir = from_base(base, "ProgramData")
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
            .join("gemini-cli");
        let system_path = from_base(base, "GEMINI_CLI_SYSTEM_SETTINGS_PATH")
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| admin_dir.join("settings.json"));
        let admin_path = system_path.with_file_name("system-defaults.json");
        let admin = settings(&admin_path);
        let system = settings(&system_path);
        let user = home
            .as_ref()
            .and_then(|p| settings(&p.join("settings.json")));
        let initial = [system.as_ref(), user.as_ref(), admin.as_ref()];
        let trust_file = env
            .get("GEMINI_CLI_TRUSTED_FOLDERS_PATH")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|p| p.join("trustedFolders.json")));
        let trusted = env
            .get("GEMINI_CLI_TRUST_WORKSPACE")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            || lookup(&initial, "/security/folderTrust/enabled").and_then(Value::as_bool)
                == Some(false)
            || trust_file
                .as_ref()
                .and_then(|p| settings(p))
                .is_some_and(|entries| trust_matches(&entries, cwd));
        let workspace = trusted
            .then(|| settings(&cwd.join(".gemini/settings.json")))
            .flatten();
        let sources = [
            system.as_ref(),
            workspace.as_ref(),
            user.as_ref(),
            admin.as_ref(),
        ];
        let enabled = lookup(&sources, "/hooksConfig/enabled").and_then(Value::as_bool)
            != Some(false)
            && !lookup(&sources, "/hooksConfig/disabled")
                .and_then(Value::as_array)
                .is_some_and(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .any(|entry| entry.starts_with("switchbay-"))
                });
        let notified = lookup(&sources, "/general/enableNotifications").and_then(Value::as_bool)
            != Some(false)
            && lookup(&sources, "/general/notificationMethod")
                .and_then(Value::as_str)
                .is_none_or(|m| matches!(m, "auto" | "osc9"));
        let selected = user
            .as_ref()
            .and_then(|u| u.pointer("/security/auth/selectedType"))
            .and_then(Value::as_str);
        let consumer = selected == Some("oauth-personal")
            || selected.is_none()
                && home
                    .as_ref()
                    .is_some_and(|p| p.join("oauth_creds.json").is_file());
        let worktree_a =
            lookup(&sources, "/experimental/worktrees").and_then(Value::as_bool) != Some(false);
        Self {
            trusted,
            enabled,
            consumer,
            notified,
            worktree_a,
            admin,
        }
    }

    pub fn write(
        &self,
        dir: &Path,
        relay: &Path,
        tools: bool,
        supported: bool,
    ) -> Result<bool, sb_ipc::security::SecurityError> {
        let cfg = dir.join("hook.json");
        let relay = safe_path(relay);
        let cfg = safe_path(&cfg);
        let generated = defaults::render(&relay, &cfg, self.admin.clone(), tools, supported);
        if supported && !generated.hooks_injected {
            tracing::info!(check_id = "SC-G01", "gemini.hooks.path_unsafe");
        }
        sb_ipc::security::write_file_user_only(&dir.join(DEFAULTS), generated.text.as_bytes())?;
        Ok(generated.hooks_injected)
    }
}

fn lookup<'a>(sources: &[Option<&'a Value>], pointer: &str) -> Option<&'a Value> {
    sources
        .iter()
        .flatten()
        .find_map(|source| source.pointer(pointer))
}

fn safe_path(path: &Path) -> PathBuf {
    if defaults::safe_path(path) {
        path.to_path_buf()
    } else {
        sb_pty::winenv::short_path(path).unwrap_or_else(|| path.to_path_buf())
    }
}

fn normalized(path: &Path) -> PathBuf {
    PathBuf::from(
        path.to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase(),
    )
}

fn trust_matches(trust: &Value, cwd: &Path) -> bool {
    let cwd = normalized(cwd);
    trust
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(path, kind)| {
            let path = normalized(Path::new(path));
            if !path.is_absolute() {
                return None;
            }
            let kind = kind.as_str()?;
            let scope = if kind == "TRUST_PARENT" {
                path.parent()?
            } else {
                path.as_path()
            };
            cwd.starts_with(scope).then_some((
                scope.components().count(),
                kind != "DO_NOT_TRUST" && matches!(kind, "TRUST_FOLDER" | "TRUST_PARENT"),
            ))
        })
        .max_by_key(|(length, allow)| (*length, !allow))
        .is_some_and(|(_, allow)| allow)
}

pub(super) struct Run {
    pub active: bool,
    pub first_title: Option<Instant>,
    pub hooks_inactive_reason: &'static str,
    pub consumer: bool,
    pub osc_notifications: bool,
    pub tree: Option<Worktree>,
    pub notices: Vec<(&'static str, &'static str)>,
    pub title: TitleTracker,
    /// A Gemini dialog visible on screen (folder trust, auth choice, usage limit).
    pub dialog: Option<sb_adapters::gemini::screen::Dialog>,
    /// `last_output_at` when the screen was last scanned for dialogs.
    pub scanned_output_at: Option<i64>,
}

impl Run {
    pub fn new(policy: &Policy, injected: bool, tree: Option<Worktree>) -> Self {
        let mut notices = Vec::new();
        if !policy.trusted && injected {
            notices.push(("gemini_untrusted_folder", "Gemini will ask to trust this folder; Switchbay status hooks start after you trust it."));
        }
        if policy.consumer {
            notices.push((
                "gemini_consumer_login",
                sb_adapters::gemini::CONSUMER_BANNER,
            ));
        }
        let hooks_inactive_reason = if !policy.trusted {
            "Gemini status: title + OSC 9 (hooks inactive: folder untrusted)"
        } else if !policy.enabled {
            "Gemini status: title + OSC 9 (hooks inactive: hooks disabled in Gemini settings)"
        } else {
            "Gemini status: title + OSC 9 (hooks inactive: hook relay failed)"
        };
        Self {
            active: false,
            first_title: None,
            hooks_inactive_reason,
            consumer: policy.consumer,
            osc_notifications: policy.notified,
            tree,
            notices,
            title: TitleTracker::new(),
            dialog: None,
            scanned_output_at: None,
        }
    }
}

pub(super) struct TitleTracker {
    pub signal: TitleSignalCapability,
    started: Instant,
    ready_at: Option<Instant>,
    last: Option<String>,
}

pub(super) enum TitleUpdate {
    Cleared,
    Claim(ClaimInput),
    None,
}

impl TitleTracker {
    fn new() -> Self {
        Self {
            signal: TitleSignalCapability::Pending,
            started: Instant::now(),
            ready_at: None,
            last: None,
        }
    }

    pub fn observe(&mut self, title: &str, previous: StateName, now: Instant) -> TitleUpdate {
        use sb_adapters::gemini::title::{Title, parse};
        if self.signal == TitleSignalCapability::Unavailable {
            return TitleUpdate::None;
        }
        self.last = Some(title.to_owned());
        let title = parse(title);
        match title {
            Title::Static => {
                self.signal = TitleSignalCapability::Unavailable;
                self.ready_at = None;
                return TitleUpdate::None;
            }
            Title::Unknown => return TitleUpdate::None,
            Title::Cleared => {
                self.ready_at = None;
                return TitleUpdate::Cleared;
            }
            _ => self.signal = TitleSignalCapability::Active,
        }
        match title {
            Title::Permission => {
                self.ready_at = None;
                TitleUpdate::Claim(title_claim(
                    StateName::NeedsYou,
                    Some(NeedsYouKind::Permission),
                    None,
                ))
            }
            Title::Working(detail) => {
                self.ready_at = None;
                TitleUpdate::Claim(title_claim(
                    StateName::Working,
                    None,
                    (!detail.is_empty()).then_some(detail),
                ))
            }
            Title::Ready if matches!(previous, StateName::Working | StateName::NeedsYou) => {
                self.ready_at
                    .get_or_insert(now + Duration::from_millis(1500));
                TitleUpdate::None
            }
            Title::Ready => TitleUpdate::Claim(title_claim(StateName::Idle, None, None)),
            _ => TitleUpdate::None,
        }
    }

    pub fn after_agent(&mut self) {
        self.ready_at = None;
    }

    /// Drops a pending `Ready` → `Done` while a dialog is on screen.
    pub fn hold(&mut self) {
        self.ready_at = None;
    }

    /// The claim the last title stands for, restated after a dialog closes.
    pub fn restate(&self) -> Option<ClaimInput> {
        use sb_adapters::gemini::title::{Title, parse};
        if self.signal != TitleSignalCapability::Active {
            return None;
        }
        match parse(self.last.as_deref()?) {
            Title::Ready => Some(title_claim(StateName::Idle, None, None)),
            Title::Working(detail) => Some(title_claim(
                StateName::Working,
                None,
                (!detail.is_empty()).then_some(detail),
            )),
            Title::Permission => Some(title_claim(
                StateName::NeedsYou,
                Some(NeedsYouKind::Permission),
                None,
            )),
            _ => None,
        }
    }
}

/// The title-channel claim for a Gemini dialog read from the screen (the title itself
/// still says Ready or Working while these dialogs are open).
pub(super) fn dialog_claim(
    dialog: &sb_adapters::gemini::screen::Dialog,
    reset: Option<&str>,
) -> ClaimInput {
    use sb_adapters::gemini::screen::Dialog;
    match dialog {
        Dialog::FolderTrust => title_claim(
            StateName::NeedsYou,
            Some(NeedsYouKind::Permission),
            Some("On screen: Gemini asks to trust this folder → Jump to pane"),
        ),
        Dialog::AuthChoice => title_claim(
            StateName::NeedsYou,
            Some(NeedsYouKind::Auth),
            Some("On screen: Gemini asks how to sign in → choose Use Gemini API Key"),
        ),
        Dialog::UsageLimit { model, .. } => {
            let text = match reset {
                Some(at) => {
                    format!("On screen: daily usage limit reached for {model}; resets {at}")
                }
                None => format!("On screen: daily usage limit reached for {model}"),
            };
            let mut claim = title_claim(StateName::Error, None, Some(&text));
            claim.error_kind = Some(sb_protocol::ErrorKind::RateLimit);
            claim
        }
    }
}

impl TitleTracker {
    pub fn tick(&mut self, now: Instant) -> Option<ClaimInput> {
        if self.signal == TitleSignalCapability::Pending
            && now - self.started >= Duration::from_secs(20)
        {
            self.signal = TitleSignalCapability::Unavailable;
        }
        if self.ready_at.is_some_and(|at| at <= now) {
            self.ready_at = None;
            Some(title_claim(StateName::Done, None, None))
        } else {
            None
        }
    }
}

fn title_claim(
    state: StateName,
    needs_you_kind: Option<NeedsYouKind>,
    detail: Option<&str>,
) -> ClaimInput {
    static REDACTOR: std::sync::OnceLock<sb_store::redact::Redactor> = std::sync::OnceLock::new();
    ClaimInput {
        source: Source::Title,
        state,
        needs_you_kind,
        error_kind: None,
        detail: detail.map(|text| {
            REDACTOR
                .get_or_init(sb_store::redact::Redactor::default)
                .redact_truncated(text, 256)
        }),
        lock: None,
        exit_code: None,
    }
}

#[derive(Clone)]
pub(super) struct Worktree {
    pub target: PathBuf,
    pub root: PathBuf,
    pub name: String,
    pub mode: WorktreeMode,
}

impl Worktree {
    pub fn prepare(
        git: &Path,
        cwd: &Path,
        name: &str,
        mode: WorktreeMode,
    ) -> Result<Self, JsonRpcError> {
        Self::prepare_at(git, cwd, name, mode, r".gemini\worktrees")
    }

    pub fn prepare_codex(git: &Path, cwd: &Path, name: &str) -> Result<Self, JsonRpcError> {
        Self::prepare_at(git, cwd, name, WorktreeMode::B, r".switchbay\worktrees")
    }

    fn prepare_at(
        git: &Path,
        cwd: &Path,
        name: &str,
        mode: WorktreeMode,
        relative: &str,
    ) -> Result<Self, JsonRpcError> {
        if !valid_worktree_name(name) {
            return Err(invalid_params("worktree.name", "invalid worktree name"));
        }
        let branch = format!("worktree-{name}");
        run_git(git, cwd, &["check-ref-format", "--branch", &branch])?;
        let common = run_git(
            git,
            cwd,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        let common = common.trim().replace('/', "\\");
        let root = Path::new(&common)
            .parent()
            .filter(|p| p.is_absolute())
            .ok_or_else(|| {
                invalid_params("cwd", "Git did not report an absolute common directory")
            })?
            .to_owned();
        let target = root.join(relative).join(name);
        if target.exists() || target.symlink_metadata().is_ok() {
            return Err(invalid_params(
                "worktree.name",
                "the worktree path already exists",
            ));
        }
        if mode == WorktreeMode::B {
            run_git(
                git,
                &root,
                &["worktree", "add", &target.to_string_lossy(), "-b", &branch],
            )?;
        }
        Ok(Self {
            target,
            root,
            name: name.into(),
            mode,
        })
    }

    pub fn info(&self) -> WorktreeInfo {
        WorktreeInfo {
            path: self.target.to_string_lossy().into_owned(),
            name: Some(self.name.clone()),
            created_by: if self.mode == WorktreeMode::A {
                WorktreeCreatedBy::AgentFlag
            } else {
                WorktreeCreatedBy::Existing
            },
            is_main: false,
        }
    }

    pub fn confirms(&self, cwd: &str) -> bool {
        normalized(&self.target) == normalized(Path::new(cwd))
    }
}

fn run_git(git: &Path, root: &Path, command: &[&str]) -> Result<String, JsonRpcError> {
    let mut argv = vec!["--no-optional-locks", "-c", "core.fsmonitor=false", "-C"];
    let root = root.to_string_lossy();
    argv.push(&root);
    argv.extend_from_slice(command);
    let tail = argv
        .into_iter()
        .map(sb_pty::quote::quote_msvcrt)
        .collect::<Vec<_>>()
        .join(" ");
    let out = sb_pty::winenv::run_captured(git, &tail, None, Duration::from_secs(5))
        .ok()
        .filter(|out| out.exit_code == Some(0) && !out.timed_out);
    out.map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .ok_or_else(|| {
            rpc_err(
                RpcErrorKind::LaunchFailed,
                "Git could not prepare the worktree",
                json!({"step":"worktree","win32Error":null}),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::launch::{resolve_command, search_env};

    #[test]
    fn gemini_vt10_title_check_and_pending_done_use_runtime_deadlines() {
        let mut tracker = TitleTracker::new();
        let now = tracker.started;
        assert!(
            matches!(tracker.observe("◇  Ready", StateName::Starting, now), TitleUpdate::Claim(claim) if claim.state == StateName::Idle)
        );
        assert_eq!(tracker.signal, TitleSignalCapability::Active);
        assert!(matches!(
            tracker.observe("◇  Ready (repo)", StateName::Working, now),
            TitleUpdate::None
        ));
        assert!(tracker.tick(now + Duration::from_millis(1499)).is_none());
        assert_eq!(
            tracker
                .tick(now + Duration::from_millis(1500))
                .expect("Done after title grace")
                .state,
            StateName::Done
        );
        tracker.observe("◇  Ready", StateName::NeedsYou, now);
        tracker.after_agent();
        assert!(tracker.tick(now + Duration::from_millis(1500)).is_none());

        tracker.observe("Gemini CLI (repo)", StateName::Idle, now);
        assert_eq!(tracker.signal, TitleSignalCapability::Unavailable);
        assert!(matches!(
            tracker.observe("✋  Action Required", StateName::Idle, now),
            TitleUpdate::None
        ));
        let mut silent = TitleTracker::new();
        assert!(
            silent
                .tick(silent.started + Duration::from_secs(20))
                .is_none()
        );
        assert_eq!(silent.signal, TitleSignalCapability::Unavailable);
    }

    #[test]
    fn gemini_vt10_creates_mode_b_from_the_main_worktree() {
        let repo = tempfile::tempdir().expect("isolated Git repo");
        let git = resolve_command("git", &search_env(&sb_config::SwitchbayConfig::default()))
            .expect("installed git")
            .path;
        let command = |args: &[&str]| {
            let out = std::process::Command::new(&git)
                .current_dir(repo.path())
                .args(args)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", repo.path().join("empty.gitconfig"))
                .output()
                .expect("run Git fixture command");
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        command(&["init"]);
        command(&[
            "-c",
            "user.name=Switchbay",
            "-c",
            "user.email=fixture@example.test",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-m",
            "fixture",
        ]);
        let mode_a =
            Worktree::prepare(&git, repo.path(), "agent", WorktreeMode::A).expect("Mode A plan");
        assert!(!mode_a.target.exists());
        let mode_b = Worktree::prepare(&git, repo.path(), "fallback", WorktreeMode::B)
            .expect("Mode B worktree");
        assert!(mode_b.target.join(".git").is_file());
        assert_eq!(mode_b.root, mode_a.root);
        let branch = run_git(&git, &mode_b.target, &["branch", "--show-current"]).expect("branch");
        assert_eq!(branch.trim(), "worktree-fallback");
    }

    fn machine_fixture(program_files: &Path) -> (PathBuf, PathBuf) {
        let root = program_files.join("Switchbay");
        std::fs::create_dir_all(root.join("bin")).expect("bin");
        std::fs::create_dir_all(root.join("gemini")).expect("gemini");
        let relay = root.join("bin").join("switchbay-hook.exe");
        std::fs::write(&relay, b"switchbay-hook-protocol 1").expect("relay");
        let defaults = root.join("gemini").join("system-defaults.json");
        std::fs::write(
            &defaults,
            defaults::machine_defaults(&relay).expect("rendered"),
        )
        .expect("defaults");
        (relay, defaults)
    }

    /// Stands in for running the relay: the fake relay file's text is its answer.
    fn fake_protocol(path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn base_with(program_files: &Path) -> std::collections::BTreeMap<OsString, OsString> {
        std::collections::BTreeMap::from([(
            OsString::from("ProgramFiles"),
            program_files.as_os_str().to_owned(),
        )])
    }

    #[test]
    fn gemini_machine_hooks_are_used_only_when_they_match_this_build() {
        let temp = tempfile::tempdir().expect("temp");
        let program_files = temp.path().join("Program Files");
        let base = base_with(&program_files);
        let shipped = temp.path().join("shipped-hook.exe");
        std::fs::write(&shipped, b"switchbay-hook-protocol 1").expect("shipped relay");

        assert_eq!(
            machine_install_with(&base, &shipped, fake_protocol),
            None,
            "nothing installed"
        );

        let (relay, defaults) = machine_fixture(&program_files);
        assert_eq!(
            machine_install_with(&base, &shipped, fake_protocol),
            Some(Machine {
                defaults: defaults.clone()
            })
        );

        // The same settings with a BOM and CRLF line endings are still the same settings.
        let mut edited = vec![0xEF, 0xBB, 0xBF];
        edited.extend(
            std::fs::read_to_string(&defaults)
                .expect("read")
                .replace('\n', "\r\n")
                .into_bytes(),
        );
        std::fs::write(&defaults, edited).expect("rewrite");
        assert!(machine_install_with(&base, &shipped, fake_protocol).is_some());

        // A relay from another version, or hand-edited settings, are ignored.
        std::fs::write(&shipped, b"switchbay-hook-protocol 2").expect("new relay");
        assert_eq!(
            machine_install_with(&base, &shipped, fake_protocol),
            None,
            "relay with another protocol"
        );
        std::fs::write(&shipped, b"switchbay-hook-protocol 1").expect("same relay");
        std::fs::write(&defaults, "{\"hooks\": {}}").expect("tamper");
        assert_eq!(
            machine_install_with(&base, &shipped, fake_protocol),
            None,
            "edited settings"
        );

        // Settings without their relay are ignored too.
        let (relay2, _) = machine_fixture(&program_files);
        std::fs::remove_file(&relay2).expect("remove relay");
        assert_eq!(
            machine_install_with(&base, &shipped, fake_protocol),
            None,
            "missing relay"
        );
        drop(relay);
    }

    #[test]
    fn a_rebuilt_relay_with_the_same_protocol_keeps_the_install_valid() {
        let temp = tempfile::tempdir().expect("temp");
        let program_files = temp.path().join("Program Files");
        let base = base_with(&program_files);
        let (_relay, _defaults) = machine_fixture(&program_files);
        let shipped = temp.path().join("shipped-hook.exe");
        // Different bytes (a rebuild), same protocol answer.
        std::fs::write(&shipped, b"switchbay-hook-protocol 1\n").expect("rebuilt relay");
        assert!(
            machine_install_with(&base, &shipped, |p| {
                std::fs::read_to_string(p).ok().map(|t| t.trim().to_owned())
            })
            .is_some()
        );
    }
}
