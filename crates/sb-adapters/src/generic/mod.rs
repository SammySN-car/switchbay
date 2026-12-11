//! Generic CLI adapter and heuristic prompt detector (`05 §5`, `C-17`).

pub mod heuristic;

use sb_config::{GenericPreset, is_forbidden_arg};
use sb_protocol::{AgentId, NeedsYouKind, Source, StateName};
use sb_state::{ClaimInput, ParsedSignal, map_osc9, map_osc7501};
use thiserror::Error;

pub use heuristic::{HeuristicConfig, HeuristicEvaluator};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum GenericAdapterError {
    #[error("forbidden argument rejected by Switchbay policy: `{0}`")]
    ForbiddenArgument(String),
    #[error("preset `{0}` has no resume_args configured")]
    NotResumable(String),
}

/// Built-in name-only presets (`05 §5`: no hardcoded CLI flags; disabled until detected).
#[must_use]
pub fn builtin_presets() -> Vec<GenericPreset> {
    [
        ("opencode", "OpenCode"),
        ("aider", "Aider"),
        ("copilot", "GitHub Copilot CLI"),
        ("amp", "Amp"),
        ("qwen", "Qwen Code"),
    ]
    .into_iter()
    .map(|(id, display_name)| GenericPreset {
        id: id.to_string(),
        display_name: display_name.to_string(),
        command: id.to_string(),
        args: Vec::new(),
        resume_args: Vec::new(),
        initial_prompt_args: Vec::new(),
        env: std::collections::BTreeMap::new(),
        prompt_patterns: Vec::new(),
        enabled: false,
    })
    .collect()
}

/// Returns `true` when `preset` defines non-empty `resume_args`.
#[must_use]
pub fn is_resumable(preset: &GenericPreset) -> bool {
    !preset.resume_args.is_empty()
}

/// Returns `true` when `preset` defines non-empty `initial_prompt_args`.
#[must_use]
pub fn supports_initial_prompt(preset: &GenericPreset) -> bool {
    !preset.initial_prompt_args.is_empty()
}

fn validate_policy_args(args: &[String]) -> Result<(), GenericAdapterError> {
    for (index, arg) in args.iter().enumerate() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(flag, value)| (flag, Some(value)));
        let value = inline
            .or_else(|| args.get(index + 1).map(String::as_str))
            .unwrap_or_default()
            .to_ascii_lowercase();
        let prohibited = match flag {
            "-a" | "--ask-for-approval" => value == "never",
            "--approval-mode" => matches!(value.as_str(), "yolo" | "auto_edit"),
            "--permission-mode" => {
                matches!(value.as_str(), "bypasspermissions" | "auto" | "dontask")
            }
            _ => false,
        };
        if is_forbidden_arg(arg) || prohibited {
            return Err(GenericAdapterError::ForbiddenArgument(flag.to_owned()));
        }
    }
    Ok(())
}

/// Builds launch CLI arguments for `preset` (`args` + `initial_prompt_args` + validated `extra_args`).
///
/// # Errors
/// Returns [`GenericAdapterError::ForbiddenArgument`] if any preset or extra argument is on the forbidden list.
pub fn expand_launch_args(
    preset: &GenericPreset,
    initial_prompt: Option<&str>,
    extra_args: &[String],
) -> Result<Vec<String>, GenericAdapterError> {
    let mut out = Vec::new();
    for arg in &preset.args {
        if is_forbidden_arg(arg) {
            return Err(GenericAdapterError::ForbiddenArgument(arg.clone()));
        }
        out.push(arg.clone());
    }
    if let Some(prompt) = initial_prompt
        && !preset.initial_prompt_args.is_empty()
    {
        for arg in &preset.initial_prompt_args {
            if is_forbidden_arg(arg) {
                return Err(GenericAdapterError::ForbiddenArgument(arg.clone()));
            }
            out.push(arg.replace("{prompt}", prompt));
        }
    }
    for arg in extra_args {
        if is_forbidden_arg(arg) {
            return Err(GenericAdapterError::ForbiddenArgument(arg.clone()));
        }
        out.push(arg.clone());
    }
    validate_policy_args(&out)?;
    Ok(out)
}

/// Builds resume CLI arguments for `preset` (`resume_args` with `{agentSessionId}` and `{prompt}`),
/// or returns an error when the preset is not resumable (`05 §5`).
///
/// # Errors
/// Returns [`GenericAdapterError::NotResumable`] or [`GenericAdapterError::ForbiddenArgument`].
pub fn expand_resume_args(
    preset: &GenericPreset,
    agent_session_id: Option<&str>,
    initial_prompt: Option<&str>,
) -> Result<Vec<String>, GenericAdapterError> {
    if preset.resume_args.is_empty() {
        return Err(GenericAdapterError::NotResumable(preset.id.clone()));
    }
    let mut out = Vec::with_capacity(preset.resume_args.len());
    for raw in &preset.resume_args {
        if is_forbidden_arg(raw) {
            return Err(GenericAdapterError::ForbiddenArgument(raw.clone()));
        }
        if raw.contains("{agentSessionId}") {
            let Some(sid) = agent_session_id else {
                return Err(GenericAdapterError::NotResumable(preset.id.clone()));
            };
            out.push(raw.replace("{agentSessionId}", sid));
        } else {
            out.push(raw.clone());
        }
    }
    if let Some(prompt) = initial_prompt
        && !preset.initial_prompt_args.is_empty()
    {
        for raw in &preset.initial_prompt_args {
            if is_forbidden_arg(raw) {
                return Err(GenericAdapterError::ForbiddenArgument(raw.clone()));
            }
            out.push(raw.replace("{prompt}", prompt));
        }
    }
    validate_policy_args(&out)?;
    Ok(out)
}

/// Maps `OSC 7501` payload for a generic CLI (`05 §5`: root records only).
#[must_use]
pub fn map_generic_osc7501(payload: &str) -> ParsedSignal {
    match map_osc7501(AgentId::Generic, payload, true) {
        ParsedSignal::ChildRecord { .. } => ParsedSignal::Ignored,
        other => other,
    }
}

/// Maps `OSC 9` payload (`9;4;...` progress vs `NeedsYou{question}` hint at `osc9`).
#[must_use]
pub fn map_generic_osc9(payload: &str) -> ParsedSignal {
    match map_osc9(payload) {
        ParsedSignal::Claim(mut c) => {
            c.needs_you_kind = Some(NeedsYouKind::Question);
            ParsedSignal::Claim(c)
        }
        other => other,
    }
}

/// Maps `OSC 777` notify payload to `NeedsYou{question}` (`osc777`).
#[must_use]
pub fn map_generic_osc777(detail: &str) -> ClaimInput {
    ClaimInput {
        source: Source::Osc777,
        state: StateName::NeedsYou,
        needs_you_kind: Some(NeedsYouKind::Question),
        error_kind: None,
        detail: (!detail.trim().is_empty()).then(|| detail.trim().to_string()),
        lock: None,
        exit_code: None,
    }
}

/// Maps terminal `BEL` to `NeedsYou{question}` at `bell` priority (`05 §5`).
#[must_use]
pub fn map_generic_bell() -> ClaimInput {
    ClaimInput {
        source: Source::Bell,
        state: StateName::NeedsYou,
        needs_you_kind: Some(NeedsYouKind::Question),
        error_kind: None,
        detail: Some("terminal bell".to_string()),
        lock: None,
        exit_code: None,
    }
}
