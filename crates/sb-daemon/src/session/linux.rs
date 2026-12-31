//! A run inside a WSL distribution: what `start_run` does differently there (04 §15).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use sb_config::profile_stripped_vars;
use sb_protocol::{JsonRpcError, RpcErrorKind};
use serde_json::json;

use super::env::{ProfileEnv, SessionEnv};
use super::launch::rpc_err;
use crate::wsl::{self, Found, Place, Probe};

/// Variables an agent in the distribution is given when they are set. Folders and files are
/// listed in [`profile_paths`], because WSL has to translate them.
const SHARED: &[&str] = &[
    "COLORTERM",
    "COLORFGBG",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "SWITCHBAY_SESSION_ID",
    "SWITCHBAY_RUN_ID",
    "SWITCHBAY_AGENT",
    "AGY_CLI_OSC7501",
];

/// The distribution of a run, with the agent as its own shell finds it.
pub(super) struct Guest {
    pub place: Place,
    probe: Probe,
}

impl Guest {
    /// `None` when `cwd` is a Windows folder.
    ///
    /// # Errors
    /// `-32099 Unavailable` when the distribution cannot be used, `-32012 AgentNotFound` when
    /// `command` is not installed in it.
    pub fn find(
        cwd: &Path,
        data_dir: &Path,
        command: &str,
        help: bool,
    ) -> Result<Option<Self>, JsonRpcError> {
        let Some(place) = Place::of(cwd) else {
            return Ok(None);
        };
        let probe = wsl::probe(&place.distro, data_dir, &[command], help)
            .map_err(|why| rpc_err(RpcErrorKind::Unavailable, why, json!({})))?;
        let guest = Self { place, probe };
        if guest.agent().path.is_empty() {
            return Err(rpc_err(
                RpcErrorKind::AgentNotFound,
                format!(
                    "`{command}` was not found in the WSL distribution \"{}\"",
                    guest.place.distro
                ),
                json!({ "agent": command, "searched": [guest.place.distro] }),
            ));
        }
        Ok(Some(guest))
    }

    pub fn agent(&self) -> &Found {
        &self.probe.found[0]
    }

    /// Hooks run a Windows program on a Windows drive.
    pub fn can_hook(&self) -> bool {
        self.probe.interop && !self.probe.data.is_empty()
    }

    /// The Linux path of a file in Switchbay's data folder.
    pub fn data_path(&self, path: &Path, data_dir: &Path) -> PathBuf {
        let path = path.to_string_lossy().into_owned();
        wsl::linux_arg(path, data_dir, &self.probe.data).into()
    }

    /// Lets the agent see the variables this run was built with, and points `env`, from which the
    /// daemon finds the agent's own files, at the home folder in the distribution.
    pub fn share(
        &self,
        env: &mut SessionEnv,
        vars: &mut BTreeMap<OsString, OsString>,
        profile: &ProfileEnv,
        user_env: &BTreeMap<String, String>,
    ) {
        let mut names: BTreeSet<&str> = SHARED.iter().copied().collect();
        names.extend(profile.env.keys().map(String::as_str));
        names.extend(user_env.keys().map(String::as_str));
        let mut paths = vec!["SWITCHBAY_HOOK_CFG"];
        env.set("USERPROFILE", &self.place.windows(&self.probe.home));
        for (name, path) in profile_paths(profile) {
            if path.is_some() && !profile.is_default() {
                paths.push(name);
            } else {
                // Inherited from Windows, where it names a Windows folder.
                env.remove(name);
            }
        }
        if !profile.is_default() {
            names.extend(["AGY_ADC_AUTH", "GEMINI_FORCE_FILE_STORAGE"]);
            names.extend(env.kept.iter().map(String::as_str));
        }
        names.retain(|name| !paths.contains(name));
        wsl::share(vars, &names.into_iter().collect::<Vec<_>>(), &paths);
    }

    /// Arguments of `wsl.exe` that start the agent with `args`. `removed` are the variables the
    /// adapter takes away; a profile also takes away credentials the user's own shell sets.
    pub fn command(
        &self,
        args: &[String],
        data_dir: &Path,
        agent_id: &str,
        removed: &[String],
        profile: &ProfileEnv,
    ) -> Vec<String> {
        let mut unset: Vec<&str> = removed
            .iter()
            .map(String::as_str)
            .filter(|name| !name.ends_with('*'))
            .collect();
        if !profile.is_default() {
            let kept = |name: &str| {
                profile
                    .keep_env
                    .iter()
                    .any(|k| k.eq_ignore_ascii_case(name))
            };
            let stripped = profile_stripped_vars(agent_id).iter().copied();
            unset.extend(stripped.filter(|name| !kept(name)));
        }
        let mut command = vec![self.agent().path.clone()];
        command.extend(
            args.iter()
                .map(|arg| wsl::linux_arg(arg.clone(), data_dir, &self.probe.data)),
        );
        self.place.launch(&unset, &command)
    }
}

/// The folders and files a profile gives its agents.
fn profile_paths(profile: &ProfileEnv) -> [(&'static str, Option<&PathBuf>); 4] {
    [
        ("CLAUDE_CONFIG_DIR", profile.claude_config_dir.as_ref()),
        ("CODEX_HOME", profile.codex_home.as_ref()),
        ("GEMINI_CLI_HOME", profile.gemini_cli_home.as_ref()),
        (
            "GOOGLE_APPLICATION_CREDENTIALS",
            profile.agy_adc_file.as_ref(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::env::{AdapterEnv, EnvRequest, TerminalTheme, build_session_env};

    const DATA: &str = r"C:\data";

    fn guest() -> Guest {
        Guest {
            place: Place::of(Path::new(r"\\wsl.localhost\Ubuntu\srv\app")).expect("place"),
            probe: Probe {
                home: "/home/ada".into(),
                data: "/mnt/c/data".into(),
                interop: true,
                found: vec![Found {
                    path: "/usr/bin/claude".into(),
                    ..Found::default()
                }],
            },
        }
    }

    fn shared(profile: &ProfileEnv) -> (SessionEnv, String) {
        let base = [("CLAUDE_CONFIG_DIR", r"C:\mine"), ("PATH", r"C:\Windows")]
            .map(|(k, v)| (k.into(), v.into()))
            .into();
        let user_env = [("MY_FLAG".to_owned(), "1".to_owned())].into();
        let mut env = build_session_env(
            base,
            &EnvRequest {
                agent: sb_protocol::AgentId::Claude,
                version: "1",
                session_id: "s1",
                run_id: "r1",
                hook_cfg: Path::new(r"C:\data\hook.json"),
                theme: TerminalTheme::Dark,
                keep_node_options: false,
                profile,
                adapter: &AdapterEnv::default(),
                user_env: &user_env,
            },
        )
        .expect("environment");
        let mut vars = env.clone().into_block();
        guest().share(&mut env, &mut vars, profile, &user_env);
        let list = vars[&OsString::from("WSLENV")]
            .to_string_lossy()
            .into_owned();
        (env, list)
    }

    #[test]
    fn default_profile_uses_the_home_folder_in_the_distribution() {
        let (env, list) = shared(&ProfileEnv::default_profile());
        assert_eq!(
            env.get("USERPROFILE"),
            Some(r"\\wsl.localhost\Ubuntu\home\ada".as_ref())
        );
        assert_eq!(env.get("CLAUDE_CONFIG_DIR"), None);
        let names: Vec<_> = list.split(':').collect();
        assert!(names.contains(&"SWITCHBAY_HOOK_CFG/p"), "{list}");
        assert!(names.contains(&"SWITCHBAY_SESSION_ID"), "{list}");
        assert!(names.contains(&"MY_FLAG"), "{list}");
        assert!(!list.contains("CLAUDE_CONFIG_DIR"), "{list}");
        assert!(!names.contains(&"PATH"), "{list}");
    }

    #[test]
    fn another_profile_keeps_its_folder_and_loses_credentials() {
        let profile = ProfileEnv {
            profile_id: "prf_work".into(),
            claude_config_dir: Some(r"C:\work".into()),
            keep_env: vec!["ANTHROPIC_API_KEY".into()],
            ..ProfileEnv::default()
        };
        let (env, list) = shared(&profile);
        assert_eq!(env.get("CLAUDE_CONFIG_DIR"), Some(r"C:\work".as_ref()));
        assert!(
            list.split(':').any(|n| n == "CLAUDE_CONFIG_DIR/p"),
            "{list}"
        );

        let plugin = format!(r"{DATA}\run\claude-plugin");
        let args = guest().command(
            &["--plugin-dir".into(), plugin],
            Path::new(DATA),
            "claude",
            &["TMUX".into(), "ZELLIJ*".into()],
            &profile,
        );
        assert!(args.ends_with(&[
            "/usr/bin/claude".into(),
            "--plugin-dir".into(),
            "/mnt/c/data/run/claude-plugin".into(),
        ]));
        assert!(args.contains(&"TMUX".into()));
        assert!(!args.contains(&"ZELLIJ*".into()));
        assert!(args.contains(&"ANTHROPIC_AUTH_TOKEN".into()));
        assert!(!args.contains(&"ANTHROPIC_API_KEY".into()));
    }
}
