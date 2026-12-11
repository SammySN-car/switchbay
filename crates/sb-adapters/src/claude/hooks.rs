use sb_protocol::{ErrorKind, NeedsYouKind, Source, StateName};
use sb_state::ClaimInput;
use sb_store::redact::Redactor;
use serde_json::Value;

use super::is_session_id;

#[derive(Debug, PartialEq, Eq)]
pub struct ApprovalPreview {
    pub tool: String,
    pub summary: String,
    pub input: String,
    pub session_option: Option<String>,
    pub options: Vec<String>,
}

#[derive(Default)]
pub struct HookOutcome {
    pub claim: Option<ClaimInput>,
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    pub last_message: Option<String>,
    pub approval: Option<ApprovalPreview>,
    pub hold: bool,
    pub note: Option<&'static str>,
}

impl HookOutcome {
    fn state(&mut self, state: StateName, attention: Option<NeedsYouKind>, detail: Option<String>) {
        self.claim = Some(ClaimInput {
            source: Source::Hook,
            state,
            needs_you_kind: attention,
            error_kind: None,
            detail,
            lock: None,
            exit_code: None,
        });
    }

    fn attention(&mut self, kind: NeedsYouKind) {
        self.state(StateName::NeedsYou, Some(kind), None);
    }

    fn error(&mut self, kind: ErrorKind) {
        self.state(StateName::Error, None, None);
        if let Some(claim) = &mut self.claim {
            claim.error_kind = Some(kind);
        }
    }
}

fn string<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key).and_then(Value::as_str)
}

fn redactor() -> &'static Redactor {
    static REDACTOR: std::sync::OnceLock<Redactor> = std::sync::OnceLock::new();
    REDACTOR.get_or_init(Redactor::default)
}

fn preview(body: &Value, tool: &str) -> ApprovalPreview {
    let input = body.get("tool_input").unwrap_or(&Value::Null);
    let field = |key| string(input, key).unwrap_or_default();
    let mut options = vec!["Allow once".into()];
    let suggested = body
        .get("permission_suggestions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|s| string(s, "type") == Some("addRules") && string(s, "behavior") == Some("allow"))
        .and_then(|s| s.get("rules")?.as_array())
        .map(|rules| {
            rules
                .iter()
                .filter_map(|r| {
                    let name = string(r, "toolName")?;
                    Some(
                        match (tool.starts_with("mcp__"), string(r, "ruleContent")) {
                            (false, Some(content)) => format!("`{name}({content})`"),
                            _ => format!("`{name}`"),
                        },
                    )
                })
                .collect::<Vec<_>>()
        })
        .filter(|rules| !rules.is_empty())
        .map(|rules| format!("Allow {} for this session", rules.join(", ")));
    let session_option = suggested
        .or_else(|| {
            matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit")
                .then(|| "Accept edits for this session".into())
        })
        .map(|text| redactor().redact_truncated(&text, 1000));
    options.extend(session_option.iter().cloned());
    options.extend(
        [
            "Deny",
            "Deny with message…",
            "Cancel turn",
            "Answer in pane",
        ]
        .map(str::to_owned),
    );
    let summary = match tool {
        "Bash" => format!("{} {}", field("description"), field("command")),
        "Edit" | "MultiEdit" | "NotebookEdit" => format!(
            "{} ({} → {} bytes)",
            field("file_path"),
            field("old_string").len(),
            field("new_string").len()
        ),
        "Write" => format!("{} ({} bytes)", field("file_path"), field("content").len()),
        "WebFetch" => field("url").to_owned(),
        _ if tool.starts_with("mcp__") => {
            let safe = redactor().redact_truncated(&input.to_string(), 200);
            format!("{tool}: {safe}")
        }
        _ => tool.to_owned(),
    };
    ApprovalPreview {
        tool: redactor().redact_truncated(tool, 120),
        summary: redactor().redact_truncated(summary.trim(), 1000),
        input: redactor().redact_truncated(&input.to_string(), 65_536),
        session_option,
        options,
    }
}

#[must_use]
pub fn on_hook(event: &str, body: &Value) -> HookOutcome {
    let mut outcome = HookOutcome::default();
    let tool = string(body, "tool_name").unwrap_or("Tool");
    match event {
        "SessionStart" => {
            outcome.session_id = string(body, "session_id")
                .filter(|id| is_session_id(id))
                .map(str::to_owned);
            outcome.cwd = string(body, "cwd").map(str::to_owned);
            if matches!(
                string(body, "source"),
                Some("startup" | "resume" | "clear" | "fork")
            ) {
                outcome.state(StateName::Idle, None, None);
            }
        }
        "CwdChanged" => outcome.cwd = string(body, "cwd").map(str::to_owned),
        "UserPromptSubmit" => outcome.state(StateName::Working, None, None),
        "PreToolUse" | "PostToolUse" | "PostToolUseFailure" => {
            outcome.state(
                StateName::Working,
                None,
                Some(redactor().redact_truncated(tool, 120)),
            );
        }
        "PermissionRequest" => {
            if matches!(tool, "AskUserQuestion" | "ExitPlanMode") {
                outcome.attention(NeedsYouKind::Question);
            } else {
                outcome.attention(NeedsYouKind::Permission);
                outcome.approval = Some(preview(body, tool));
                outcome.hold = true;
            }
        }
        "PermissionDenied" => outcome.note = Some("Permission answered in pane"),
        "Notification" => match string(body, "notification_type") {
            Some("permission_prompt") => outcome.attention(NeedsYouKind::Permission),
            Some(
                "elicitation_dialog"
                | "elicitation_url_dialog"
                | "agent_needs_input"
                | "quota_auto_resume_stale",
            ) => outcome.attention(NeedsYouKind::Question),
            Some("auth_success") => outcome.state(StateName::Idle, None, None),
            Some("auth_storage_failure") => outcome.note = Some("Claude could not store the login"),
            Some("quota_auto_resume_fired") => {
                outcome.state(StateName::Working, None, None);
                outcome.note = Some("Claude resumed after usage limit");
            }
            Some("quota_auto_resume_disabled") => {
                outcome.note = Some("Claude quota auto-resume disabled");
            }
            _ => (),
        },
        "Stop" => {
            let count = ["background_tasks", "session_crons"]
                .into_iter()
                .filter_map(|key| body.get(key).and_then(Value::as_array))
                .map(Vec::len)
                .sum::<usize>();
            if count == 0 {
                outcome.state(StateName::Done, None, None);
            } else {
                outcome.state(
                    StateName::Working,
                    None,
                    Some(format!("background tasks: {count}")),
                );
            }
        }
        "StopFailure" => match string(body, "error") {
            Some("rate_limit") => outcome.error(ErrorKind::RateLimit),
            Some("authentication_failed" | "oauth_org_not_allowed") => {
                outcome.attention(NeedsYouKind::Auth);
            }
            Some("billing_error" | "account_on_hold") => outcome.error(ErrorKind::Billing),
            Some("max_output_tokens") => outcome.error(ErrorKind::MaxOutputTokens),
            _ => outcome.error(ErrorKind::Api),
        },
        "SessionEnd" => outcome.note = Some("Claude session ended"),
        _ => (),
    }
    if matches!(event, "Stop" | "StopFailure") {
        outcome.last_message = string(body, "last_assistant_message")
            .map(|text| redactor().redact_truncated(text, 32_768));
    }
    outcome
}
