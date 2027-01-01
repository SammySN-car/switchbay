//! Claude's per-run launch files and policy inputs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sb_adapters::claude::{HookTransport, Injection, files, transport};
use sb_ipc::security::{create_dir_user_only, write_file_user_only};
use serde_json::{Value, json};

use super::env::SessionEnv;
use crate::wsl::Place;

pub(super) fn config_dir(env: &SessionEnv) -> Option<PathBuf> {
    env.get("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| {
        env.get("USERPROFILE")
            .map(|home| PathBuf::from(home).join(".claude"))
    })
}

pub(super) struct RegistryWatch {
    pub directory: PathBuf,
    pub program: PathBuf,
    pub env: Arc<std::collections::BTreeMap<std::ffi::OsString, std::ffi::OsString>>,
    pub fallback: bool,
    pub file_present: bool,
    pub last_hook: Option<std::time::Instant>,
}

pub(super) fn watch(
    directory: &Path,
    process: &sb_pty::OwnedHandle,
    mut observe: impl FnMut() -> bool,
) {
    let interval = Duration::from_millis(500);
    while !process.wait(Duration::ZERO).unwrap_or(true) {
        if !observe() {
            break;
        }
        if sb_pty::winenv::wait_directory_write(directory, interval) {
            std::thread::sleep(Duration::from_millis(250));
        } else if process.wait(interval).unwrap_or(true) {
            break;
        }
    }
}

pub(super) fn http_cache_key(profile: &str) -> String {
    if profile == super::env::DEFAULT_PROFILE_ID {
        "httpHooksBroken".to_string()
    } else {
        format!("httpHooksBroken:{profile}")
    }
}

pub(super) fn agents_cache_key(profile: &str) -> String {
    if profile == super::env::DEFAULT_PROFILE_ID {
        "agents_json".to_string()
    } else {
        format!("agents_json:{profile}")
    }
}

/// SC-C02 waits for an observed submission after `SessionStart` before timing HTTP delivery.
#[derive(Default)]
pub(super) struct HttpArrival {
    started: bool,
    arrived: bool,
    deadline: Option<std::time::Instant>,
}

impl HttpArrival {
    pub fn hook(&mut self, event: &str) {
        match event {
            "SessionStart" => self.started = true,
            "statusline" => (),
            _ => {
                self.arrived = true;
                self.deadline = None;
            }
        }
    }

    pub fn submitted(&mut self, now: std::time::Instant) {
        if self.started && !self.arrived && self.deadline.is_none() {
            self.deadline = Some(now + std::time::Duration::from_secs(20));
        }
    }

    pub fn expired(&mut self, now: std::time::Instant) -> bool {
        if self.deadline.is_some_and(|deadline| deadline <= now) {
            self.deadline = None;
            self.arrived = true;
            true
        } else {
            false
        }
    }
}

pub(super) struct Policy {
    sources: Vec<Value>,
    effective: Value,
    pub trusted: bool,
    pub injection: Injection,
    shell: PathBuf,
    bash: bool,
}

#[derive(Clone, Copy)]
pub(super) struct FileOptions<'a> {
    pub dir: &'a Path,
    pub relay: &'a Path,
    pub endpoint: &'a str,
    pub version: Option<(u64, u64, u64)>,
    pub transport: &'a str,
    pub timeout: u64,
    pub http_broken: bool,
}

fn read(path: &Path) -> Option<Value> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn merge(base: &mut Value, new: &Value) {
    if let (Some(base), Some(new)) = (base.as_object_mut(), new.as_object()) {
        for (key, value) in new {
            merge(base.entry(key.clone()).or_insert(Value::Null), value);
        }
    } else {
        *base = new.clone();
    }
}

/// Whether the user has told Claude to trust the folder. Claude keeps that inside a configured
/// folder, but beside the default one.
fn trusted(home: Option<&Path>, own: Option<&Path>, cwd: &Path, linux: Option<&Place>) -> bool {
    if home.is_some_and(|p| same_path(p, cwd)) {
        return false;
    }
    let trust = own.or(home).and_then(|p| read(&p.join(".claude.json")));
    let projects = trust.as_ref().and_then(|t| t["projects"].as_object());
    projects.is_some_and(|projects| {
        projects.iter().any(|(key, value)| {
            let folder = linux.map_or_else(|| PathBuf::from(key), |place| place.windows(key));
            value["hasTrustDialogAccepted"] == true
                && cwd.ancestors().any(|p| same_path(p, &folder))
        })
    })
}

impl Policy {
    /// `linux` is the folder's distribution when the agent runs in one; `env` then names the home
    /// folder there.
    pub fn read(
        env: &SessionEnv,
        cwd: &Path,
        version: Option<(u64, u64, u64)>,
        linux: Option<&Place>,
    ) -> Self {
        let config = config_dir(env);
        let managed_dir = linux.map_or_else(
            || PathBuf::from(r"C:\Program Files\ClaudeCode"),
            |place| place.windows("/etc/claude-code"),
        );
        let mut managed =
            read(&managed_dir.join("managed-settings.json")).unwrap_or_else(|| json!({}));
        let mut fragments = std::fs::read_dir(managed_dir.join("managed-settings.d"))
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            })
            .collect::<Vec<_>>();
        fragments.sort();
        let mut managed_sources = vec![managed.clone()];
        for path in fragments {
            if let Some(fragment) = read(&path) {
                merge(&mut managed, &fragment);
                managed_sources.push(fragment);
            }
        }
        let project = cwd
            .ancestors()
            .find(|p| p.join(".git").exists())
            .unwrap_or(cwd);
        let mut sources = config
            .as_ref()
            .and_then(|p| read(&p.join("settings.json")))
            .into_iter()
            .chain(read(&project.join(".claude/settings.json")))
            .chain(read(&project.join(".claude/settings.local.json")))
            .collect::<Vec<_>>();
        let mut effective = json!({});
        for source in &sources {
            merge(&mut effective, source);
        }
        let statusline_blocked =
            managed.get("statusLine").is_some() || managed["allowManagedHooksOnly"] == true;
        merge(&mut effective, &managed);
        if statusline_blocked {
            effective["disableStatuslineInjection"] = Value::Bool(true);
        }
        sources.extend(managed_sources);
        // The relay is a Windows program and cannot run the user's Linux status line for them.
        if linux.is_some() && sources.iter().any(|s| s["statusLine"].is_object()) {
            effective["disableStatuslineInjection"] = Value::Bool(true);
        }
        let folder = |name| env.get(name).map(Path::new);
        let (home, own) = (folder("USERPROFILE"), folder("CLAUDE_CONFIG_DIR"));
        let trusted = trusted(home, own, cwd, linux);
        let injection = if version.is_none_or(|v| v < (2, 1, 257)) {
            Injection::None
        } else if managed["disableSideloadFlags"] == true {
            Injection::Settings
        } else {
            Injection::Plugin
        };
        let bash = env
            .get("CLAUDE_CODE_GIT_BASH_PATH")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_file())
            .or_else(|| {
                [
                    env.get("ProgramFiles"),
                    env.get("ProgramFiles(x86)"),
                    env.get("LOCALAPPDATA"),
                ]
                .into_iter()
                .flatten()
                .flat_map(|root| {
                    let root = PathBuf::from(root);
                    [
                        root.join("Git/bin/bash.exe"),
                        root.join("Programs/Git/bin/bash.exe"),
                    ]
                })
                .find(|p| p.is_file())
            });
        let shell = bash
            .clone()
            .or_else(|| sb_pty::shim::find_exe_on_path("pwsh.exe", env.get("PATH")?.to_str()?))
            .unwrap_or_else(|| {
                env.get("SystemRoot")
                    .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
                    .join("System32/WindowsPowerShell/v1.0/powershell.exe")
            });
        Self {
            sources,
            effective,
            trusted,
            injection,
            shell,
            bash: linux.is_some() || bash.is_some(),
        }
    }

    pub fn statusline_chain(&self) -> Option<Value> {
        if !self.statusline_enabled() {
            return None;
        }
        sb_adapters::claude::statusline::chain(self.statusline(), &self.shell)
    }

    fn statusline(&self) -> &Value {
        self.sources
            .iter()
            .rev()
            .find_map(|settings| settings.get("statusLine").filter(|value| value.is_object()))
            .unwrap_or(&Value::Null)
    }

    fn statusline_enabled(&self) -> bool {
        self.effective["disableStatuslineInjection"] != true
            && self.effective["disableAllHooks"] != true
    }

    pub fn write(
        &self,
        options: FileOptions<'_>,
    ) -> Result<HookTransport, sb_ipc::security::SecurityError> {
        let FileOptions {
            dir,
            relay,
            endpoint,
            version,
            transport: configured,
            timeout,
            http_broken,
        } = options;
        let base = format!("{endpoint}/claude");
        let chosen = transport(
            configured,
            version,
            &self.sources.iter().collect::<Vec<_>>(),
            &self.effective,
            &base,
            http_broken,
        );
        if self.injection == Injection::None {
            return Ok(chosen);
        }
        let cfg = dir.join("hook.json");
        let hooks = files::hooks(
            &relay.to_string_lossy(),
            &cfg.to_string_lossy(),
            &base,
            timeout,
            chosen,
            version.is_some_and(|v| v >= (2, 1, 295)),
        );
        if self.injection == Injection::Plugin {
            let manifest = dir.join("claude-plugin/.claude-plugin");
            let hooks_dir = dir.join("claude-plugin/hooks");
            create_dir_user_only(&manifest)?;
            create_dir_user_only(&hooks_dir)?;
            write_file_user_only(&manifest.join("plugin.json"), files::MANIFEST.as_bytes())?;
            write_file_user_only(&hooks_dir.join("hooks.json"), hooks.as_bytes())?;
        }
        let statusline = self.statusline();
        let command = self
            .statusline_enabled()
            .then(|| sb_adapters::claude::statusline::relay_command(relay, &cfg, self.bash));
        let bell = self.effective["preferredNotifChannel"]
            .as_str()
            .is_none_or(|s| s == "auto");
        let settings = files::settings(
            command.as_deref(),
            statusline["padding"].as_u64().unwrap_or(0),
            statusline["refreshInterval"].as_u64(),
            bell,
            (self.injection == Injection::Settings).then_some(hooks.as_str()),
        );
        write_file_user_only(&dir.join("claude-settings.json"), settings.as_bytes())?;
        Ok(chosen)
    }
}

fn same_path(left: &Path, right: &Path) -> bool {
    let normalize = |path: &Path| {
        path.to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_ascii_lowercase()
    };
    normalize(left) == normalize(right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_is_read_beside_the_default_folder_and_inside_a_configured_one() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (home, own) = (temp.path().join("home"), temp.path().join("own"));
        let project = home.join("project");
        let trust = |folder: &Path| {
            let key = project.to_string_lossy();
            let file =
                json!({ "projects": { (key.as_ref()): { "hasTrustDialogAccepted": true } } });
            std::fs::create_dir_all(folder).expect("folder");
            std::fs::write(folder.join(".claude.json"), file.to_string()).expect("file");
        };
        trust(&home.join(".claude"));
        assert!(!trusted(Some(&home), None, &project, None));
        trust(&home);
        assert!(trusted(Some(&home), None, &project.join("src"), None));
        assert!(!trusted(Some(&home), None, &home, None));
        assert!(!trusted(Some(&home), Some(&own), &project, None));
        trust(&own);
        assert!(trusted(Some(&home), Some(&own), &project, None));
    }
}
