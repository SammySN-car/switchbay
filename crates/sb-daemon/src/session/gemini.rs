//! Gemini daemon launch policy and the worktree fallback.

use std::ffi::OsString;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sb_adapters::gemini::{WorktreeMode, defaults, valid_worktree_name};
use sb_protocol::{JsonRpcError, RpcErrorKind, WorktreeCreatedBy, WorktreeInfo};
use serde_json::{Value, json};

use super::env::SessionEnv;
use super::launch::{invalid_params, rpc_err};

pub(super) const DEFAULTS: &str = "gemini-system-defaults.json";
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
        }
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
        if !valid_worktree_name(name) {
            return Err(invalid_params(
                "worktree.name",
                "invalid Gemini worktree name",
            ));
        }
        let branch = format!("worktree-{name}");
        run_git(git, cwd, &["check-ref-format", "--branch", &branch])?;
        let common = run_git(
            git,
            cwd,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        let root = Path::new(common.trim())
            .parent()
            .filter(|p| p.is_absolute())
            .ok_or_else(|| {
                invalid_params("cwd", "Git did not report an absolute common directory")
            })?
            .to_owned();
        let target = root.join(".gemini/worktrees").join(name);
        if target.exists() || target.symlink_metadata().is_ok() {
            return Err(invalid_params(
                "worktree.name",
                "the Gemini worktree path already exists",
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
    let mut argv = vec!["--no-optional-locks", "-C"];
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
                "Git could not prepare the Gemini worktree",
                json!({"step":"worktree","win32Error":null}),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::launch::{resolve_command, search_env};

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
}
