//! Launch planning for the session manager: generic presets (`05 §5`), executable resolution
//! (`04 §2`), program and command line (`04 §3`), and the `03 §4.1` error mapping.

use std::path::{Path, PathBuf};

use sb_adapters::detect::{DetectOutcome, SearchEnv, ShimLaunch, detect};
use sb_config::{GenericPreset, SwitchbayConfig};
use sb_protocol::{JsonRpcError, LaunchMode, RpcErrorKind};
use sb_pty::PtyError;
use sb_pty::quote::{ShimArgError, quote_msvcrt};
use sb_pty::shim::{
    BuiltLaunch, BuiltLaunchKind, NpmShimMode, build_direct_launch, build_shim_launch,
};
use serde_json::{Value, json};

/// Largest `initialPrompt` accepted by `session.launch` / `session.resume` (`03 §6.6`).
pub const MAX_INITIAL_PROMPT_CHARS: usize = 2000;

/// A JSON-RPC error whose `data` carries `kind` plus `extra`'s fields (`03 §4`).
#[must_use]
pub fn rpc_err(kind: RpcErrorKind, message: impl Into<String>, extra: Value) -> JsonRpcError {
    let mut data = match extra {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    data.insert("kind".to_string(), json!(kind));
    JsonRpcError {
        code: kind.code(),
        message: message.into(),
        data: Some(Value::Object(data)),
    }
}

/// `-32602 InvalidParams` naming `field`.
#[must_use]
pub fn invalid_params(field: &str, message: impl Into<String>) -> JsonRpcError {
    rpc_err(
        RpcErrorKind::InvalidParams,
        message,
        json!({ "field": field }),
    )
}

/// Finds the enabled generic preset `id` in `config.toml` (`[[generic.presets]]`).
///
/// # Errors
/// `-32012 AgentNotFound` when the preset does not exist or is disabled.
pub fn find_preset(cfg: &SwitchbayConfig, id: &str) -> Result<GenericPreset, JsonRpcError> {
    cfg.generic
        .presets
        .iter()
        .find(|p| p.id == id && p.enabled)
        .cloned()
        .ok_or_else(|| {
            rpc_err(
                RpcErrorKind::AgentNotFound,
                format!("generic preset `{id}` is not configured or not enabled"),
                json!({ "agent": "generic", "presetId": id, "searched": [] }),
            )
        })
}

/// The search environment of `04 §2` step 3 plus `launcher.extra_search_dirs` (after `PATH`).
#[must_use]
pub fn search_env(cfg: &SwitchbayConfig) -> SearchEnv {
    let mut env = SearchEnv::from_system();
    for dir in &cfg.launcher.extra_search_dirs {
        let expanded = sb_pty::winenv::expand_env_strings(std::ffi::OsStr::new(dir));
        if !expanded.is_empty() {
            env.path_dirs.push(PathBuf::from(expanded));
        }
    }
    env
}

/// A resolved agent executable.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub path: PathBuf,
    pub launch: ShimLaunch,
}

/// Resolves the preset `command` (`04 §2`). An absolute command is treated like
/// `agents.<id>.path` (step 2: must exist and end in `.exe`, `.cmd` or `.bat`).
///
/// # Errors
/// `-32012 AgentNotFound` with `data.agent` and `data.searched`.
pub fn resolve_command(command: &str, env: &SearchEnv) -> Result<Resolved, JsonRpcError> {
    let path = Path::new(command);
    resolve_agent(
        "generic",
        &[command],
        path.is_absolute().then_some(path),
        env,
    )
    .map(|exe| Resolved {
        path: exe.path,
        launch: exe.launch,
    })
}

/// Resolves a vendor command and retains executable metadata for the version probe.
///
/// # Errors
/// Returns `-32012 AgentNotFound` if no usable executable can be resolved.
pub fn resolve_agent(
    id: &str,
    names: &[&str],
    configured: Option<&Path>,
    env: &SearchEnv,
) -> Result<sb_adapters::detect::DetectedExe, JsonRpcError> {
    let searched = || -> Vec<String> {
        if let Some(c) = configured {
            return vec![c.display().to_string()];
        }
        env.search_dirs(id)
            .into_iter()
            .map(|d| d.dir.display().to_string())
            .collect()
    };
    match detect(id, names, configured, env) {
        DetectOutcome::Found(det) => Ok(det),
        DetectOutcome::ExcludedCopilotShim { .. } => Err(rpc_err(
            RpcErrorKind::AgentNotFound,
            sb_adapters::detect::COPILOT_SHIM_TEXT,
            json!({ "agent": id, "searched": searched() }),
        )),
        DetectOutcome::ConfiguredPathInvalid { path, reason } => Err(rpc_err(
            RpcErrorKind::AgentNotFound,
            format!("{}: {reason}", path.display()),
            json!({ "agent": id, "searched": searched() }),
        )),
        DetectOutcome::NotInstalled => Err(rpc_err(
            RpcErrorKind::AgentNotFound,
            format!("`{}` was not found", names.join(" / ")),
            json!({ "agent": id, "searched": searched() }),
        )),
    }
}

/// Maps a shim/quoting error to `-32017` or `-32013 {step:"cmdline_too_long"}`.
#[must_use]
pub fn shim_error(err: &ShimArgError) -> JsonRpcError {
    match err {
        ShimArgError::UnsafeChar {
            arg,
            ch,
            description,
        } => rpc_err(
            RpcErrorKind::UnsafeArgumentForShim,
            format!("argument cannot be passed safely through cmd.exe: it contains {description}"),
            json!({ "arg": arg, "char": ch.to_string() }),
        ),
        ShimArgError::TooLong { len, limit } => rpc_err(
            RpcErrorKind::LaunchFailed,
            format!("command line is {len} characters; the limit is {limit}"),
            json!({ "step": "cmdline_too_long", "win32Error": null }),
        ),
    }
}

/// Builds the program and complete command line (`04 §3.1`, `§3.3`).
///
/// # Errors
/// See [`shim_error`].
pub fn build_launch(
    resolved: &Resolved,
    args: &[String],
    shim_mode: NpmShimMode,
    path_env: &str,
) -> Result<BuiltLaunch, JsonRpcError> {
    let built = match &resolved.launch {
        ShimLaunch::Direct => build_direct_launch(&resolved.path, args),
        ShimLaunch::NpmExe { exe } if shim_mode == NpmShimMode::Auto => {
            build_direct_launch(exe, args)
        }
        _ => build_shim_launch(&resolved.path, args, shim_mode, path_env),
    };
    built.map_err(|e| shim_error(&e))
}

/// `SessionCapabilities.launchMode` for a built launch.
#[must_use]
pub fn launch_mode(kind: &BuiltLaunchKind) -> LaunchMode {
    match kind {
        BuiltLaunchKind::Direct => LaunchMode::Direct,
        BuiltLaunchKind::NodeDirect { .. } => LaunchMode::NodeDirect,
        BuiltLaunchKind::Cmd => LaunchMode::Cmd,
    }
}

/// Maps a spawn failure to `-32013 LaunchFailed {win32Error, step}`.
#[must_use]
pub fn spawn_error(err: &PtyError) -> JsonRpcError {
    let (step, win32) = match err {
        PtyError::Launch { step, source } => {
            // HRESULT_FROM_WIN32 → the Win32 code; other HRESULTs as they are.
            let hr = u32::from_ne_bytes(source.code().0.to_ne_bytes());
            let code = if hr & 0xFFFF_0000 == 0x8007_0000 {
                hr & 0xFFFF
            } else {
                hr
            };
            (*step, json!(code))
        }
        PtyError::Message { step, .. } => (*step, Value::Null),
    };
    rpc_err(
        RpcErrorKind::LaunchFailed,
        format!("launch failed: {err}"),
        json!({ "step": step, "win32Error": win32 }),
    )
}

/// Replaces the prompt in `text` with `<prompt:N chars>` (`10 §3` `runs.args_json`, `04 §9`).
#[must_use]
pub fn redact_prompt(text: &str, prompt: Option<&str>) -> String {
    let Some(prompt) = prompt.filter(|p| !p.is_empty()) else {
        return text.to_string();
    };
    let marker = format!("<prompt:{} chars>", prompt.chars().count());
    text.replace(&quote_msvcrt(prompt), &marker)
        .replace(prompt, &marker)
}

#[cfg(test)]
mod tests {
    use super::redact_prompt;

    #[test]
    fn prompt_is_redacted_quoted_and_bare() {
        assert_eq!(
            redact_prompt(r#""C:\a.exe" --p "fix the bug""#, Some("fix the bug")),
            r#""C:\a.exe" --p <prompt:11 chars>"#
        );
        assert_eq!(
            redact_prompt("x --p=hi", Some("hi")),
            "x --p=<prompt:2 chars>"
        );
        assert_eq!(redact_prompt("x y", None), "x y");
    }
}
