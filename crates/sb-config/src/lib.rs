#![forbid(unsafe_code)]

//! Configuration schema, defaults, validation, RFC 7396 merge patch, and atomic persistence for `config.toml`.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const CONFIG_SCHEMA_VERSION: u32 = 1;

const RESERVED_AGENT_ENV_VARS: &[&str] = &[
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GEMINI_CLI_HOME",
    "GEMINI_CLI_SYSTEM_DEFAULTS_PATH",
    "GEMINI_CLI_SYSTEM_SETTINGS_PATH",
    "GEMINI_CLI_WORKTREE_HANDLED",
    "GEMINI_CLI_TRUSTED_FOLDERS_PATH",
    "GEMINI_FORCE_FILE_STORAGE",
    "SWITCHBAY_CODEX_WS_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY",
    "CODEX_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
];

/// Claude credential variables stripped for non-default profiles (`04 §4` step 6).
pub const CLAUDE_CREDENTIAL_VARS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_PROFILE",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "ANTHROPIC_BASE_URL",
];

/// Gemini auth variables stripped for non-default profiles (`05 §4.3`).
pub const GEMINI_CREDENTIAL_VARS: &[&str] = &[
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_CLOUD_PROJECT",
    "GOOGLE_CLOUD_PROJECT_ID",
    "GOOGLE_CLOUD_LOCATION",
    "GOOGLE_GENAI_USE_VERTEXAI",
    "GOOGLE_GENAI_USE_GCA",
];

/// Further credential names Switchbay never sets or stores (`12 §7.1` rule 3).
const OTHER_CREDENTIAL_VARS: &[&str] = &["OPENAI_API_KEY", "CODEX_API_KEY"];

/// Credential variables stripped for `agent_id` under a non-default profile (`04 §4` step 6).
#[must_use]
pub fn profile_stripped_vars(agent_id: &str) -> &'static [&'static str] {
    match agent_id {
        "claude" => CLAUDE_CREDENTIAL_VARS,
        "gemini" => GEMINI_CREDENTIAL_VARS,
        _ => &[],
    }
}

/// True for any credential variable name (`04 §4` step 6, `12 §7.1` rules 2–3): the listed
/// Claude, Gemini, `OpenAI` and Codex names and any `*_API_KEY` / `*_OAUTH_TOKEN`. Such names may
/// appear in a profile's `keep_env`, never in an env map.
#[must_use]
pub fn is_credential_var(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    CLAUDE_CREDENTIAL_VARS
        .iter()
        .chain(GEMINI_CREDENTIAL_VARS)
        .chain(OTHER_CREDENTIAL_VARS)
        .any(|c| *c == upper)
        || upper.ends_with("_API_KEY")
        || upper.ends_with("_OAUTH_TOKEN")
}

/// True for keys that profiles and adapters own and `agents.<id>.env` may not set (`10 §7`).
#[must_use]
pub fn is_reserved_env_key(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.starts_with("SWITCHBAY_") || RESERVED_AGENT_ENV_VARS.contains(&upper.as_str())
}

const FORBIDDEN_ARG_PREFIXES: &[&str] = &[
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
    "--dangerously-bypass-approvals-and-sandbox",
    "--dangerously-bypass-hook-trust",
    "--approve-for-me",
    "--yolo",
    "--full-auto",
    "--bare",
    "--safe-mode",
    "--acp",
    "--experimental-acp",
    "--auto",
];

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ConfigError {
    #[error("invalid config key `{key}`: {reason}")]
    Invalid { key: String, reason: String },
    #[error("I/O error on config: {0}")]
    Io(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigWarning {
    pub key: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SwitchbayConfig {
    pub schema: u32,
    pub general: GeneralConfig,
    pub terminal: TerminalConfig,
    pub launcher: LauncherConfig,
    pub state: StateConfig,
    pub approvals: ApprovalsConfig,
    pub quota: QuotaConfig,
    pub handoff: HandoffConfig,
    pub notifications: NotificationsConfig,
    pub privacy: PrivacyConfig,
    pub footprint: FootprintConfig,
    pub updates: UpdatesConfig,
    pub logging: LoggingConfig,
    pub retention: RetentionConfig,
    pub agents: AgentsConfig,
    pub generic: GenericConfig,
}

impl Default for SwitchbayConfig {
    fn default() -> Self {
        Self {
            schema: CONFIG_SCHEMA_VERSION,
            general: GeneralConfig::default(),
            terminal: TerminalConfig::default(),
            launcher: LauncherConfig::default(),
            state: StateConfig::default(),
            approvals: ApprovalsConfig::default(),
            quota: QuotaConfig::default(),
            handoff: HandoffConfig::default(),
            notifications: NotificationsConfig::default(),
            privacy: PrivacyConfig::default(),
            footprint: FootprintConfig::default(),
            updates: UpdatesConfig::default(),
            logging: LoggingConfig::default(),
            retention: RetentionConfig::default(),
            agents: AgentsConfig::default(),
            generic: GenericConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GeneralConfig {
    pub start_daemon_at_login: bool,
    pub daemon_idle_exit_s: u64,
    pub language: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            start_daemon_at_login: false,
            daemon_idle_exit_s: 300,
            language: "en".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TerminalConfig {
    pub scrollback_lines: u32,
    pub raw_ring_bytes: usize,
    pub persist_scrollback: bool,
    pub font_family: String,
    pub font_size: u16,
    pub theme: String,
    pub shift_enter: BTreeMap<String, String>,
    pub confirm_paste_chars: usize,
    pub passthrough_chords: Vec<String>,
    pub max_live_terminals: u16,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        let mut shift_enter = BTreeMap::new();
        shift_enter.insert("claude".to_string(), "lf".to_string());
        shift_enter.insert("codex".to_string(), "esc_cr".to_string());
        shift_enter.insert("gemini".to_string(), "cr".to_string());
        shift_enter.insert("agy".to_string(), "cr".to_string());
        shift_enter.insert("generic".to_string(), "cr".to_string());
        Self {
            scrollback_lines: 10_000,
            raw_ring_bytes: 4_194_304,
            persist_scrollback: false,
            font_family: "\"Cascadia Mono\", Consolas, monospace".to_string(),
            font_size: 13,
            theme: "follow-app".to_string(),
            shift_enter,
            confirm_paste_chars: 5_000,
            passthrough_chords: Vec::new(),
            max_live_terminals: 8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LauncherConfig {
    pub npm_shim_mode: String,
    pub extra_search_dirs: Vec<String>,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            npm_shim_mode: "auto".to_string(),
            extra_search_dirs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StateConfig {
    pub starting_timeout_s: u64,
    pub override_grace_ms: u64,
    pub hint_ttl_s: u64,
    pub heuristic_working_ttl_ms: u64,
    pub heuristic_quiet_ms: u64,
    pub working_unknown_after_s: u64,
    pub stale_badge_after_s: u64,
}

impl Default for StateConfig {
    fn default() -> Self {
        Self {
            starting_timeout_s: 20,
            override_grace_ms: 2_000,
            hint_ttl_s: 30,
            heuristic_working_ttl_ms: 1_500,
            heuristic_quiet_ms: 3_000,
            working_unknown_after_s: 600,
            stale_badge_after_s: 120,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ApprovalsConfig {
    pub timeout_s: u64,
    pub sequential_hold_s: u64,
    pub hold_without_ui: bool,
}

impl Default for ApprovalsConfig {
    fn default() -> Self {
        Self {
            timeout_s: 120,
            sequential_hold_s: 20,
            hold_without_ui: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QuotaConfig {
    pub warn_percent: u8,
    pub handoff_percent: u8,
}

impl Default for QuotaConfig {
    fn default() -> Self {
        Self {
            warn_percent: 80,
            handoff_percent: 95,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HandoffConfig {
    pub offer_on_done: bool,
    pub auto_exclude: bool,
    pub auto_complete_on_done: bool,
    pub launch_prompt: String,
    pub summary_prompt: String,
}

impl Default for HandoffConfig {
    fn default() -> Self {
        Self {
            offer_on_done: false,
            auto_exclude: false,
            auto_complete_on_done: true,
            launch_prompt: "Read .switchbay/handoffs/{handoffId}/HANDOFF.md and continue the task it describes. First restate the task and the next step.".to_string(),
            summary_prompt: "Please write a handoff summary for another coding agent who will continue this task: the goal, what is done, what is left, the next concrete step, and any decisions or pitfalls. Reply with the summary only.".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NotificationsConfig {
    pub enabled: bool,
    pub on_done: bool,
    pub global_jump_hotkey: String,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            on_done: true,
            global_jump_hotkey: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrivacyConfig {
    pub store_prompts: bool,
    pub store_raw_payloads: bool,
    pub redact_patterns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FootprintConfig {
    pub auto_check: bool,
    pub extra_watch_paths: Vec<String>,
}

impl Default for FootprintConfig {
    fn default() -> Self {
        Self {
            auto_check: true,
            extra_watch_paths: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UpdatesConfig {
    pub check: bool,
    pub channel: String,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self {
            check: true,
            channel: "stable".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoggingConfig {
    pub level: String,
    pub max_files: u32,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: "info".to_string(),
            max_files: 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RetentionConfig {
    pub timeline_days: u32,
    pub claims_days: u32,
    pub transitions_days: u32,
    pub approvals_days: u32,
    pub quota_days: u32,
    pub inventory_keep: u32,
    pub footprint_days: u32,
    pub removed_sessions_days: u32,
    pub scrollback_days: u32,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        Self {
            timeline_days: 30,
            claims_days: 7,
            transitions_days: 30,
            approvals_days: 90,
            quota_days: 14,
            inventory_keep: 10,
            footprint_days: 90,
            removed_sessions_days: 7,
            scrollback_days: 7,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentsConfig {
    pub claude: ClaudeAgentConfig,
    pub codex: CodexAgentConfig,
    pub agy: AgyAgentConfig,
    pub gemini: GeminiAgentConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClaudeAgentConfig {
    pub enabled: bool,
    pub path: String,
    pub env: BTreeMap<String, String>,
    pub hooks_transport: String,
    pub agents_json: bool,
    pub agents_json_interval_s: u64,
    pub keep_node_options: bool,
}

impl Default for ClaudeAgentConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            path: String::new(),
            env: BTreeMap::new(),
            hooks_transport: "auto".to_string(),
            agents_json: true,
            agents_json_interval_s: 15,
            keep_node_options: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CodexAgentConfig {
    pub enabled: bool,
    pub path: String,
    pub env: BTreeMap<String, String>,
    pub integration: String,
    pub allow_unpinned_app_server: bool,
    pub keep_node_options: bool,
}

impl Default for CodexAgentConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            path: String::new(),
            env: BTreeMap::new(),
            integration: "app_server".to_string(),
            allow_unpinned_app_server: false,
            keep_node_options: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgyAgentConfig {
    pub enabled: bool,
    pub path: String,
    pub env: BTreeMap<String, String>,
    pub integration: String,
    pub osc7501: String,
}

impl Default for AgyAgentConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            path: String::new(),
            env: BTreeMap::new(),
            integration: "tui".to_string(),
            osc7501: "auto".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GeminiAgentConfig {
    pub enabled: bool,
    pub path: String,
    pub env: BTreeMap<String, String>,
    pub tool_hooks: bool,
    pub keep_node_options: bool,
}

impl Default for GeminiAgentConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            path: String::new(),
            env: BTreeMap::new(),
            tool_hooks: false,
            keep_node_options: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GenericConfig {
    pub presets: Vec<GenericPreset>,
}

impl Default for GenericConfig {
    fn default() -> Self {
        Self {
            presets: vec![GenericPreset::default_aider()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GenericPreset {
    pub id: String,
    pub display_name: String,
    pub command: String,
    pub args: Vec<String>,
    pub resume_args: Vec<String>,
    pub initial_prompt_args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub prompt_patterns: Vec<String>,
    pub enabled: bool,
}

impl GenericPreset {
    fn default_aider() -> Self {
        Self {
            id: "aider".to_string(),
            display_name: "Aider".to_string(),
            command: "aider".to_string(),
            args: Vec::new(),
            resume_args: Vec::new(),
            initial_prompt_args: Vec::new(),
            env: BTreeMap::new(),
            prompt_patterns: Vec::new(),
            enabled: true,
        }
    }
}

impl SwitchbayConfig {
    /// Validates every field range, enum, regex, reserved env key, and forbidden preset argument.
    ///
    /// # Errors
    /// Returns [`ConfigError::Invalid`] naming the offending dotted key on the first violation.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.schema != CONFIG_SCHEMA_VERSION {
            return Err(invalid("schema", "must equal 1"));
        }
        self.validate_terminal()?;
        self.validate_misc()?;
        self.validate_agents()?;
        self.validate_presets()?;
        Ok(())
    }

    fn validate_terminal(&self) -> Result<(), ConfigError> {
        if !(1_000..=100_000).contains(&self.terminal.scrollback_lines) {
            return Err(invalid(
                "terminal.scrollback_lines",
                "must be between 1000 and 100000",
            ));
        }
        if !(1_048_576..=67_108_864).contains(&self.terminal.raw_ring_bytes) {
            return Err(invalid(
                "terminal.raw_ring_bytes",
                "must be between 1 MiB and 64 MiB",
            ));
        }
        if !(6..=72).contains(&self.terminal.font_size) {
            return Err(invalid("terminal.font_size", "must be between 6 and 72"));
        }
        if !(1..=32).contains(&self.terminal.max_live_terminals) {
            return Err(invalid(
                "terminal.max_live_terminals",
                "must be between 1 and 32",
            ));
        }
        for (agent, mode) in &self.terminal.shift_enter {
            if !matches!(mode.as_str(), "lf" | "esc_cr" | "cr" | "backslash_cr") {
                return Err(invalid(
                    &format!("terminal.shift_enter.{agent}"),
                    "must be one of: lf, esc_cr, cr, backslash_cr",
                ));
            }
        }
        Ok(())
    }

    fn validate_misc(&self) -> Result<(), ConfigError> {
        if !matches!(self.launcher.npm_shim_mode.as_str(), "auto" | "cmd") {
            return Err(invalid(
                "launcher.npm_shim_mode",
                "must be one of: auto, cmd",
            ));
        }
        if !(15..=600).contains(&self.approvals.timeout_s) {
            return Err(invalid("approvals.timeout_s", "must be between 15 and 600"));
        }
        if !(5..=60).contains(&self.approvals.sequential_hold_s) {
            return Err(invalid(
                "approvals.sequential_hold_s",
                "must be between 5 and 60",
            ));
        }
        if self.quota.warn_percent > 100 {
            return Err(invalid("quota.warn_percent", "must be between 0 and 100"));
        }
        if self.quota.handoff_percent > 100 {
            return Err(invalid(
                "quota.handoff_percent",
                "must be between 0 and 100",
            ));
        }
        for pat in &self.privacy.redact_patterns {
            if Regex::new(pat).is_err() {
                return Err(invalid(
                    "privacy.redact_patterns",
                    "contains an invalid regex pattern",
                ));
            }
        }
        if !matches!(self.updates.channel.as_str(), "stable" | "beta") {
            return Err(invalid("updates.channel", "must be one of: stable, beta"));
        }
        if !matches!(
            self.logging.level.as_str(),
            "error" | "warn" | "info" | "debug" | "trace"
        ) {
            return Err(invalid(
                "logging.level",
                "must be one of: error, warn, info, debug, trace",
            ));
        }
        if !(1..=100).contains(&self.logging.max_files) {
            return Err(invalid("logging.max_files", "must be between 1 and 100"));
        }
        Ok(())
    }

    fn validate_agents(&self) -> Result<(), ConfigError> {
        if !matches!(
            self.agents.claude.hooks_transport.as_str(),
            "auto" | "http" | "command"
        ) {
            return Err(invalid(
                "agents.claude.hooks_transport",
                "must be one of: auto, http, command",
            ));
        }
        if !(1..=3600).contains(&self.agents.claude.agents_json_interval_s) {
            return Err(invalid(
                "agents.claude.agents_json_interval_s",
                "must be between 1 and 3600",
            ));
        }
        if !matches!(self.agents.codex.integration.as_str(), "app_server" | "tui") {
            return Err(invalid(
                "agents.codex.integration",
                "must be one of: app_server, tui",
            ));
        }
        if !matches!(self.agents.agy.integration.as_str(), "tui" | "tui+hooks") {
            return Err(invalid(
                "agents.agy.integration",
                "must be one of: tui, tui+hooks",
            ));
        }
        if !matches!(self.agents.agy.osc7501.as_str(), "auto" | "force") {
            return Err(invalid("agents.agy.osc7501", "must be one of: auto, force"));
        }

        validate_env_map("agents.claude.env", &self.agents.claude.env)?;
        validate_env_map("agents.codex.env", &self.agents.codex.env)?;
        validate_env_map("agents.agy.env", &self.agents.agy.env)?;
        validate_env_map("agents.gemini.env", &self.agents.gemini.env)?;
        Ok(())
    }

    fn validate_presets(&self) -> Result<(), ConfigError> {
        for (idx, preset) in self.generic.presets.iter().enumerate() {
            if preset.id.trim().is_empty() {
                return Err(invalid(
                    &format!("generic.presets[{idx}].id"),
                    "must not be empty",
                ));
            }
            // The id names the agent (`generic:<id>`) in the UI and the database.
            if !preset
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                return Err(invalid(
                    &format!("generic.presets[{idx}].id"),
                    "may contain only letters, digits, '-', '_' and '.'",
                ));
            }
            if self.generic.presets[..idx]
                .iter()
                .any(|other| other.id.eq_ignore_ascii_case(&preset.id))
            {
                return Err(invalid(
                    &format!("generic.presets[{idx}].id"),
                    "is already used by another preset",
                ));
            }
            if preset.command.trim().is_empty() {
                return Err(invalid(
                    &format!("generic.presets[{idx}].command"),
                    "must not be empty",
                ));
            }
            validate_env_map(&format!("generic.presets[{idx}].env"), &preset.env)?;
            for (field, args) in [
                ("args", &preset.args),
                ("resume_args", &preset.resume_args),
                ("initial_prompt_args", &preset.initial_prompt_args),
            ] {
                if let Some(arg) = args.iter().find(|arg| is_forbidden_arg(arg)) {
                    return Err(invalid(
                        &format!("generic.presets[{idx}].{field}"),
                        &format!("forbidden argument `{arg}`"),
                    ));
                }
            }
            for pat in &preset.prompt_patterns {
                if Regex::new(pat).is_err() {
                    return Err(invalid(
                        &format!("generic.presets[{idx}].prompt_patterns"),
                        "contains an invalid regex pattern",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn validate_env_map(prefix: &str, env: &BTreeMap<String, String>) -> Result<(), ConfigError> {
    for key in env.keys() {
        if is_reserved_env_key(key) {
            return Err(invalid(
                &format!("{prefix}.{key}"),
                "reserved environment variable cannot be set in config",
            ));
        }
    }
    Ok(())
}

#[must_use]
pub fn is_forbidden_arg(arg: &str) -> bool {
    let lower = arg.to_ascii_lowercase();
    FORBIDDEN_ARG_PREFIXES
        .iter()
        .any(|p| lower == *p || lower.starts_with(&format!("{p}=")))
        || lower == "-y"
}

fn invalid(key: &str, reason: &str) -> ConfigError {
    ConfigError::Invalid {
        key: key.to_string(),
        reason: reason.to_string(),
    }
}

/// Returns the default `config.toml` rendered as TOML.
#[must_use]
pub fn default_config_toml() -> String {
    toml::to_string_pretty(&SwitchbayConfig::default()).unwrap_or_default()
}

/// Applies an RFC 7396 JSON merge patch to `current`, deserializes, and validates.
///
/// # Errors
/// Returns [`ConfigError::Invalid`] naming the invalid key if deserialization or validation fails.
pub fn apply_merge_patch(
    current: &SwitchbayConfig,
    patch: &serde_json::Value,
) -> Result<SwitchbayConfig, ConfigError> {
    let mut base_val =
        serde_json::to_value(current).map_err(|e| invalid("config", &e.to_string()))?;
    merge_patch_value(&mut base_val, patch);
    let merged: SwitchbayConfig = serde_json::from_value(base_val).map_err(|e| {
        let msg = e.to_string();
        let key = extract_unknown_field(&msg).unwrap_or_else(|| "config".to_string());
        invalid(&key, &msg)
    })?;
    merged.validate()?;
    Ok(merged)
}

fn merge_patch_value(target: &mut serde_json::Value, patch: &serde_json::Value) {
    if let serde_json::Value::Object(patch_map) = patch {
        if !target.is_object() {
            *target = serde_json::Value::Object(serde_json::Map::new());
        }
        if let serde_json::Value::Object(target_map) = target {
            for (k, v) in patch_map {
                if v.is_null() {
                    target_map.remove(k);
                } else if let Some(existing) = target_map.get_mut(k) {
                    merge_patch_value(existing, v);
                } else {
                    let mut fresh = serde_json::Value::Null;
                    merge_patch_value(&mut fresh, v);
                    target_map.insert(k.clone(), fresh);
                }
            }
        }
    } else {
        *target = patch.clone();
    }
}

fn extract_unknown_field(msg: &str) -> Option<String> {
    let marker = "unknown field `";
    let start = msg.find(marker)? + marker.len();
    let rest = &msg[start..];
    let end = rest.find('`')?;
    Some(rest[..end].to_string())
}

/// Loads `config.toml` text with per-table fallback recovery per [`10 §7`](../../../docs/10-data-model.md#7-configtoml-schema).
#[must_use]
pub fn load_with_recovery(toml_text: &str) -> (SwitchbayConfig, Vec<ConfigWarning>) {
    let mut cfg = SwitchbayConfig::default();
    let mut warnings = Vec::new();

    let table: toml::Table = match toml::from_str(toml_text) {
        Ok(t) => t,
        Err(e) => {
            warnings.push(ConfigWarning {
                key: "config.toml".to_string(),
                reason: e.to_string(),
            });
            return (cfg, warnings);
        }
    };

    for (key, val) in &table {
        match key.as_str() {
            "schema" => parse_section("schema", val, &mut cfg.schema, &mut warnings),
            "general" => parse_section("general", val, &mut cfg.general, &mut warnings),
            "terminal" => parse_section("terminal", val, &mut cfg.terminal, &mut warnings),
            "launcher" => parse_section("launcher", val, &mut cfg.launcher, &mut warnings),
            "state" => parse_section("state", val, &mut cfg.state, &mut warnings),
            "approvals" => parse_section("approvals", val, &mut cfg.approvals, &mut warnings),
            "quota" => parse_section("quota", val, &mut cfg.quota, &mut warnings),
            "handoff" => parse_section("handoff", val, &mut cfg.handoff, &mut warnings),
            "notifications" => {
                parse_section("notifications", val, &mut cfg.notifications, &mut warnings);
            }
            "privacy" => parse_section("privacy", val, &mut cfg.privacy, &mut warnings),
            "footprint" => parse_section("footprint", val, &mut cfg.footprint, &mut warnings),
            "updates" => parse_section("updates", val, &mut cfg.updates, &mut warnings),
            "logging" => parse_section("logging", val, &mut cfg.logging, &mut warnings),
            "retention" => parse_section("retention", val, &mut cfg.retention, &mut warnings),
            "agents" => parse_section("agents", val, &mut cfg.agents, &mut warnings),
            "generic" => parse_section("generic", val, &mut cfg.generic, &mut warnings),
            other => warnings.push(ConfigWarning {
                key: other.to_string(),
                reason: format!("unknown top-level key `{other}`"),
            }),
        }
    }

    if let Err(ConfigError::Invalid { key, reason }) = cfg.validate() {
        warnings.push(ConfigWarning { key, reason });
        cfg = SwitchbayConfig::default();
    }

    (cfg, warnings)
}

fn parse_section<T: serde::de::DeserializeOwned>(
    name: &str,
    val: &toml::Value,
    target: &mut T,
    warnings: &mut Vec<ConfigWarning>,
) {
    match val.clone().try_into::<T>() {
        Ok(parsed) => *target = parsed,
        Err(e) => warnings.push(ConfigWarning {
            key: name.to_string(),
            reason: e.to_string(),
        }),
    }
}

/// Atomically writes `cfg` to `path` via a sibling temporary file + replace.
///
/// # Errors
/// Returns [`ConfigError::Io`] or [`ConfigError::Invalid`] if validation or writing fails.
pub fn save_atomic(cfg: &SwitchbayConfig, path: &Path) -> Result<(), ConfigError> {
    cfg.validate()?;
    let serialized = toml::to_string_pretty(cfg).map_err(|e| ConfigError::Io(e.to_string()))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| ConfigError::Io(e.to_string()))?;
    }
    let tmp_name = format!(
        "{}.tmp-{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.toml"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    {
        let mut file =
            std::fs::File::create(&tmp_path).map_err(|e| ConfigError::Io(e.to_string()))?;
        file.write_all(serialized.as_bytes())
            .map_err(|e| ConfigError::Io(e.to_string()))?;
        file.sync_all()
            .map_err(|e| ConfigError::Io(e.to_string()))?;
    }
    std::fs::rename(&tmp_path, path).map_err(|e| ConfigError::Io(e.to_string()))?;
    Ok(())
}
