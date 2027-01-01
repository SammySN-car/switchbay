//! Session environment construction (`04 §4` steps 1–10, task C-06).
//!
//! The block is built explicitly; credential variables are only ever handled by **name**
//! (`keep_env`); their values come from the user's own environment at launch and are never
//! stored, logged or shown (`12 §7.1` rule 3).

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use sb_config::{is_credential_var, is_reserved_env_key, profile_stripped_vars};
use sb_protocol::AgentId;
use serde::Serialize;
use thiserror::Error;

/// The default profile id: sets and removes nothing (`04 §4` step 6).
pub const DEFAULT_PROFILE_ID: &str = "prf_default";

/// Exact `-32060` reason for a credential variable in a profile env map (`04 §4` step 6).
pub const CREDENTIAL_IN_ENV_MAP_REASON: &str =
    "credential vars cannot be stored; add the name to keep_env";

/// Terminal theme at launch, for `COLORFGBG` (`04 §4` step 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalTheme {
    Dark,
    Light,
}

impl TerminalTheme {
    /// `COLORFGBG` value: `15;0` dark, `0;15` light.
    #[must_use]
    pub fn colorfgbg(self) -> &'static str {
        match self {
            Self::Dark => "15;0",
            Self::Light => "0;15",
        }
    }
}

/// Profile data used by step 6 (`11 §4`, `05 §4.3`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileEnv {
    pub profile_id: String,
    pub claude_config_dir: Option<PathBuf>,
    pub codex_home: Option<PathBuf>,
    /// Parent of `.gemini`.
    pub gemini_cli_home: Option<PathBuf>,
    /// Antigravity CLI account through ADC: the credentials file path (11 §4.5). Set, it makes
    /// `agy` run with `AGY_ADC_AUTH=true` and `GOOGLE_APPLICATION_CREDENTIALS` pointing at it.
    pub agy_adc_file: Option<PathBuf>,
    /// "Share folder trust with Default" (default on).
    pub gemini_share_trust: bool,
    /// The profile env map (no credential or reserved names).
    pub env: BTreeMap<String, String>,
    /// Credential variable **names** to keep from the user's environment.
    pub keep_env: Vec<String>,
}

impl ProfileEnv {
    /// The default profile.
    #[must_use]
    pub fn default_profile() -> Self {
        Self {
            profile_id: DEFAULT_PROFILE_ID.to_string(),
            gemini_share_trust: true,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn is_default(&self) -> bool {
        self.profile_id == DEFAULT_PROFILE_ID
    }

    /// Validates the env map: credential names → `-32060` with
    /// [`CREDENTIAL_IN_ENV_MAP_REASON`]; names profiles/adapters own → `-32060`.
    ///
    /// # Errors
    /// [`EnvError::ConfigInvalid`] naming the key.
    pub fn validate(&self) -> Result<(), EnvError> {
        for key in self.env.keys() {
            if is_credential_var(key) {
                return Err(EnvError::ConfigInvalid {
                    key: key.clone(),
                    reason: CREDENTIAL_IN_ENV_MAP_REASON.to_string(),
                });
            }
            if is_reserved_env_key(key) {
                return Err(EnvError::ConfigInvalid {
                    key: key.clone(),
                    reason: "reserved environment variable cannot be set in a profile".to_string(),
                });
            }
        }
        Ok(())
    }
}

/// Adapter variables and removals from the `LaunchPlan` (step 7). A removal ending in `*` is a
/// case-insensitive prefix (`ZELLIJ*`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdapterEnv {
    pub set: Vec<(String, String)>,
    pub remove: Vec<String>,
}

/// Inputs of [`build_session_env`].
#[derive(Debug, Clone)]
pub struct EnvRequest<'a> {
    pub agent: AgentId,
    /// Switchbay version for `TERM_PROGRAM_VERSION`.
    pub version: &'a str,
    pub session_id: &'a str,
    pub run_id: &'a str,
    /// `<ses>\hook.json`.
    pub hook_cfg: &'a Path,
    pub theme: TerminalTheme,
    /// `agents.<id>.keep_node_options`.
    pub keep_node_options: bool,
    pub profile: &'a ProfileEnv,
    pub adapter: &'a AdapterEnv,
    /// `agents.<id>.env` from `config.toml` (step 9).
    pub user_env: &'a BTreeMap<String, String>,
}

/// Errors of environment construction.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EnvError {
    /// `-32060 ConfigInvalid {key, reason}`.
    #[error("invalid environment key `{key}`: {reason}")]
    ConfigInvalid { key: String, reason: String },
}

impl EnvError {
    /// JSON-RPC error code (`03 §4.1`).
    #[must_use]
    pub fn rpc_code(&self) -> i32 {
        -32060
    }
}

/// Case-insensitive environment map that keeps the first-seen spelling of each name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct EnvMap(BTreeMap<String, (OsString, OsString)>);

fn fold(name: &OsStr) -> String {
    name.to_string_lossy().to_uppercase()
}

impl EnvMap {
    fn get(&self, name: &str) -> Option<&OsStr> {
        self.0.get(&name.to_uppercase()).map(|(_, v)| v.as_os_str())
    }
    fn contains(&self, name: &str) -> bool {
        self.0.contains_key(&name.to_uppercase())
    }
    fn set(&mut self, name: &str, value: impl Into<OsString>) {
        let key = name.to_uppercase();
        let spelled = self
            .0
            .get(&key)
            .map_or_else(|| OsString::from(name), |(n, _)| n.clone());
        self.0.insert(key, (spelled, value.into()));
    }
    fn remove(&mut self, name: &str) -> bool {
        self.0.remove(&name.to_uppercase()).is_some()
    }
    fn remove_prefix(&mut self, prefix: &str) {
        let p = prefix.to_uppercase();
        self.0.retain(|k, _| !k.starts_with(&p));
    }
}

/// The constructed environment plus name-only bookkeeping for diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionEnv {
    vars: EnvMap,
    /// Credential variable names removed by step 6.
    pub stripped: Vec<String>,
    /// Credential variable names kept because they are in `keep_env` (and present).
    pub kept: Vec<String>,
    /// Warnings for the user (e.g. `CLAUDE_CODE_DISABLE_TERMINAL_TITLE`).
    pub warnings: Vec<String>,
}

impl SessionEnv {
    /// Value of `name` (case-insensitive).
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&OsStr> {
        self.vars.get(name)
    }

    /// Points the readers of agent settings at another home than the one the agent is given.
    pub(super) fn set(&mut self, name: &str, value: &Path) {
        self.vars.set(name, value.as_os_str());
    }

    pub(super) fn remove(&mut self, name: &str) {
        self.vars.remove(name);
    }

    /// Variable names, sorted case-insensitively (step 10).
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        self.vars
            .0
            .values()
            .map(|(n, _)| n.to_string_lossy().into_owned())
            .collect()
    }

    /// The block for `SpawnRequest.env` (`04 §1.1`); the backend sorts it case-insensitively
    /// into the UTF-16 block (`CREATE_UNICODE_ENVIRONMENT`).
    #[must_use]
    pub fn into_block(self) -> BTreeMap<OsString, OsString> {
        self.vars.0.into_values().collect()
    }

    /// Name-only record for `launch.json` and `sessions.launch_options` (`04 §9`).
    #[must_use]
    pub fn launch_record(&self) -> LaunchEnvRecord {
        LaunchEnvRecord {
            env_names: self.names(),
            credential_env_stripped: self.stripped.clone(),
            credential_env_kept: self.kept.clone(),
        }
    }
}

/// Env **names** used for a launch (never values).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchEnvRecord {
    pub env_names: Vec<String>,
    pub credential_env_stripped: Vec<String>,
    pub credential_env_kept: Vec<String>,
}

/// Step 1 for the daemon's own user (`CreateEnvironmentBlock(token, FALSE)`).
///
/// # Errors
/// Returns the Win32 error text if the block cannot be created.
pub fn user_base_environment() -> Result<BTreeMap<OsString, OsString>, String> {
    sb_pty::winenv::user_environment_block().map_err(|e| e.to_string())
}

fn agent_str(agent: AgentId) -> &'static str {
    match agent {
        AgentId::Claude => "claude",
        AgentId::Codex => "codex",
        AgentId::Gemini => "gemini",
        AgentId::Agy => "agy",
        AgentId::Generic => "generic",
    }
}

/// Builds the session environment from `base` (step 1) following `04 §4` steps 2–10.
///
/// # Errors
/// [`EnvError::ConfigInvalid`] when the profile env map holds a credential or reserved name, or
/// `agents.<id>.env` sets a reserved name (step 9).
pub fn build_session_env(
    base: BTreeMap<OsString, OsString>,
    req: &EnvRequest<'_>,
) -> Result<SessionEnv, EnvError> {
    req.profile.validate()?;
    for key in req.user_env.keys() {
        if is_reserved_env_key(key) {
            return Err(EnvError::ConfigInvalid {
                key: format!("agents.{}.env.{key}", agent_str(req.agent)),
                reason: "reserved environment variable cannot be set in config".to_string(),
            });
        }
    }

    let mut env = EnvMap::default();
    for (k, v) in base {
        if k.is_empty() || k.to_string_lossy().starts_with('=') {
            continue;
        }
        let key = fold(&k);
        env.0.entry(key).or_insert((k, v));
    }

    // Step 2: invisible behaviour changes and leaked Switchbay internals.
    env.remove("ELECTRON_RUN_AS_NODE");
    if !req.keep_node_options {
        env.remove("NODE_OPTIONS");
    }
    env.remove_prefix("SWITCHBAY_");

    // Step 3: HOME is never synthesised (kept if the user set it): nothing to do.

    // Step 4: terminal variables. WT_SESSION is never set.
    env.set("TERM", "xterm-256color");
    env.set("COLORTERM", "truecolor");
    env.set("TERM_PROGRAM", "Switchbay");
    env.set("TERM_PROGRAM_VERSION", req.version);
    env.set("COLORFGBG", req.theme.colorfgbg());

    // Step 5: Switchbay variables (no TOKEN/SECRET/KEY/AUTH/… substrings; no nonce).
    env.set("SWITCHBAY_SESSION_ID", req.session_id);
    env.set("SWITCHBAY_RUN_ID", req.run_id);
    env.set("SWITCHBAY_AGENT", agent_str(req.agent));
    env.set("SWITCHBAY_HOOK_CFG", req.hook_cfg.as_os_str());

    // Step 6: profile variables and credential stripping (non-default profiles only).
    let mut stripped = Vec::new();
    let mut kept = Vec::new();
    if !req.profile.is_default() {
        apply_profile(&mut env, req, &mut stripped, &mut kept);
    }

    // Step 7: adapter variables and removals.
    for name in &req.adapter.remove {
        if let Some(prefix) = name.strip_suffix('*') {
            env.remove_prefix(prefix);
        } else {
            env.remove(name);
        }
    }
    for (k, v) in &req.adapter.set {
        env.set(k, v.as_str());
    }

    // Step 8: loopback proxy bypass.
    apply_proxy_bypass(&mut env);

    // Step 9: user extras from config.toml (reserved names rejected above).
    let mut warnings = Vec::new();
    for (k, v) in req.user_env {
        if k.eq_ignore_ascii_case("CLAUDE_CODE_DISABLE_TERMINAL_TITLE") {
            warnings.push(
                "CLAUDE_CODE_DISABLE_TERMINAL_TITLE is set: it also disables OSC 7501 status"
                    .to_string(),
            );
        }
        env.set(k, v.as_str());
    }

    // Step 10: the map is ordered case-insensitively (upper-case fold).
    Ok(SessionEnv {
        vars: env,
        stripped,
        kept,
        warnings,
    })
}

fn apply_profile(
    env: &mut EnvMap,
    req: &EnvRequest<'_>,
    stripped: &mut Vec<String>,
    kept: &mut Vec<String>,
) {
    let p = req.profile;
    match req.agent {
        AgentId::Claude => {
            if let Some(dir) = &p.claude_config_dir {
                env.set("CLAUDE_CONFIG_DIR", dir.as_os_str());
            }
        }
        AgentId::Codex => {
            if let Some(dir) = &p.codex_home {
                env.set("CODEX_HOME", dir.as_os_str());
            }
        }
        AgentId::Gemini => {
            if let Some(dir) = &p.gemini_cli_home {
                env.set("GEMINI_CLI_HOME", dir.as_os_str());
            }
            env.set("GEMINI_FORCE_FILE_STORAGE", "true");
            env.remove("GEMINI_FORCE_ENCRYPTED_FILE_STORAGE");
            if p.gemini_share_trust
                && let Some(profile_dir) = env.get("USERPROFILE").map(PathBuf::from)
            {
                let trust = profile_dir.join(".gemini").join("trustedFolders.json");
                env.set("GEMINI_CLI_TRUSTED_FOLDERS_PATH", trust.as_os_str());
            }
        }
        AgentId::Agy => {
            if let Some(file) = &p.agy_adc_file {
                // Documented per-process sign-in (antigravity.google/docs/install): the account
                // comes from this file, not from the shared keyring login.
                env.set("AGY_ADC_AUTH", "true");
                env.set("GOOGLE_APPLICATION_CREDENTIALS", file.as_os_str());
            }
        }
        AgentId::Generic => {}
    }
    for name in profile_stripped_vars(agent_str(req.agent)) {
        if !env.contains(name) {
            continue;
        }
        if p.keep_env.iter().any(|k| k.eq_ignore_ascii_case(name)) {
            kept.push((*name).to_string());
        } else {
            env.remove(name);
            stripped.push((*name).to_string());
        }
    }
    for (k, v) in &p.env {
        env.set(k, v.as_str());
    }
}

fn apply_proxy_bypass(env: &mut EnvMap) {
    let proxied = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"]
        .iter()
        .any(|k| env.get(k).is_some_and(|v| !v.is_empty()));
    if !proxied {
        return;
    }
    // Windows variable names are case-insensitive: NO_PROXY and no_proxy are one variable.
    let current = env
        .get("NO_PROXY")
        .map_or_else(String::new, |v| v.to_string_lossy().into_owned());
    let has_loopback = current
        .split(',')
        .any(|e| e.trim().eq_ignore_ascii_case("127.0.0.1"));
    if has_loopback {
        return;
    }
    let value = if current.trim().is_empty() {
        "127.0.0.1".to_string()
    } else {
        format!("{current},127.0.0.1")
    };
    env.set("NO_PROXY", value);
}

/// Writes a name-only log line about the launch environment (field allowlist, `13 §4`).
pub fn log_launch_env(session_id: &str, run_id: &str, env: &SessionEnv) {
    let record = env.launch_record();
    tracing::info!(
        event = "launch_env",
        session_id = session_id,
        run_id = run_id,
        count = record.env_names.len(),
        msg = %format!(
            "credential env stripped: [{}]; kept from user environment: [{}]",
            record.credential_env_stripped.join(","),
            record.credential_env_kept.join(",")
        ),
    );
}
