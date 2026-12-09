//! Raw agent signal mapping helpers used by adapters and vectors `V51..V62` (`06 §8.1`).

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use sb_protocol::{AgentId, ErrorKind, NeedsYouKind, Source, StateName};
use serde_json::Value;

use crate::engine::{ApprovalOutcome, ClaimInput};

/// Result of parsing a single raw adapter signal (`OSC`, title, JSON, or registry file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedSignal {
    /// Emits a state claim into [`crate::StateEngine`].
    Claim(ClaimInput),
    /// Emits an external approval resolution (`serverRequest/resolved`).
    ApprovalResolved {
        /// Approval request identifier key.
        request_id: String,
        /// Resolution outcome.
        outcome: ApprovalOutcome,
    },
    /// Emits a non-state progress bar percentage (`OSC 9;4;...`).
    Progress(u8),
    /// Updates active background task count / child record detail (`V51`).
    ChildRecord {
        /// Child identifier (`id=...`).
        id: String,
        /// Reported child state (`working`, `clear`, etc.).
        state: String,
        /// Updated count detail string, if active.
        detail: Option<String>,
    },
    /// Updates capability flag (`titleSignal=unavailable` or `sessionsFile=false`).
    CapabilityUnavailable(&'static str),
    /// Signal intentionally ignored (e.g. startup child record after root record seen).
    Ignored,
}

/// Parses an OSC 7501 payload (`state=...:kind=...:msg=...:app=...`) for `agent` (`05 §2.4`, `05 §3.4`).
#[must_use]
pub fn map_osc7501(agent: AgentId, payload: &str, seen_root: bool) -> ParsedSignal {
    let mut state: Option<String> = None;
    let mut kind: Option<String> = None;
    let mut msg_b64: Option<String> = None;
    let mut id: Option<String> = None;

    for part in payload.split(':') {
        if let Some((k, v)) = part.split_once('=') {
            match k {
                "state" => state = Some(v.to_string()),
                "kind" => kind = Some(v.to_string()),
                "msg" => msg_b64 = Some(v.to_string()),
                "id" => id = Some(v.to_string()),
                _ => {}
            }
        }
    }

    let detail = msg_b64.as_deref().and_then(decode_osc7501_msg);
    let state_str = state.as_deref().unwrap_or("");

    // Child record handling (`V51` + `V62` Codex startup dialog exception).
    if let Some(child_id) = id {
        if agent == AgentId::Codex && !seen_root {
            if child_id == "startup/trust" || child_id == "startup/hooks" {
                return ParsedSignal::Claim(ClaimInput {
                    source: Source::Osc7501,
                    state: StateName::NeedsYou,
                    needs_you_kind: Some(NeedsYouKind::Permission),
                    error_kind: None,
                    detail: Some("Codex startup dialog: trust/hooks".to_string()),
                    lock: None,
                    exit_code: None,
                });
            }
            if child_id == "startup/update" {
                return ParsedSignal::Claim(ClaimInput {
                    source: Source::Osc7501,
                    state: StateName::NeedsYou,
                    needs_you_kind: Some(NeedsYouKind::Question),
                    error_kind: None,
                    detail: Some("Codex update prompt".to_string()),
                    lock: None,
                    exit_code: None,
                });
            }
        }
        if agent == AgentId::Codex && seen_root && child_id.starts_with("startup/") {
            return ParsedSignal::Ignored;
        }
        let detail = (state_str == "working").then(|| "background tasks: 1".to_string());
        return ParsedSignal::ChildRecord {
            id: child_id,
            state: state_str.to_string(),
            detail,
        };
    }

    let mapped = match state_str {
        "idle" => (StateName::Idle, None, None),
        "working" => (StateName::Working, None, None),
        "blocked" => {
            let ny_kind = match kind.as_deref() {
                Some("permission") => NeedsYouKind::Permission,
                Some("auth") => NeedsYouKind::Auth,
                _ => NeedsYouKind::Question,
            };
            (StateName::NeedsYou, Some(ny_kind), None)
        }
        "done" => (StateName::Done, None, None),
        "error" => (StateName::Error, None, Some(ErrorKind::Unknown)),
        _ => return ParsedSignal::Ignored,
    };

    ParsedSignal::Claim(ClaimInput {
        source: Source::Osc7501,
        state: mapped.0,
        needs_you_kind: mapped.1,
        error_kind: mapped.2,
        detail,
        lock: None,
        exit_code: None,
    })
}

fn decode_osc7501_msg(b64: &str) -> Option<String> {
    let bytes = STANDARD_NO_PAD
        .decode(b64)
        .or_else(|_| STANDARD.decode(b64))
        .or_else(|_| URL_SAFE_NO_PAD.decode(b64))
        .or_else(|_| URL_SAFE.decode(b64))
        .ok()?;
    if bytes.len() > 4096 {
        return None;
    }
    let s = String::from_utf8(bytes).ok()?;
    if s.chars().any(char::is_control) {
        return None;
    }
    Some(s)
}

/// Parses an OSC 9 notification or progress bar (`V55`: `9;4;1;50` -> `Progress(50)`).
#[must_use]
pub fn map_osc9(payload: &str) -> ParsedSignal {
    if let Some(rest) = payload.strip_prefix("4;") {
        let mut parts = rest.split(';');
        let _state = parts.next();
        if let Some(pct_str) = parts.next()
            && let Ok(pct) = pct_str.parse::<u8>()
        {
            return ParsedSignal::Progress(pct.min(100));
        }
        return ParsedSignal::Progress(0);
    }

    let kind = if payload.starts_with("Approval requested")
        || payload.starts_with("Codex wants to edit")
    {
        NeedsYouKind::Permission
    } else {
        NeedsYouKind::Question
    };

    ParsedSignal::Claim(ClaimInput {
        source: Source::Osc9,
        state: StateName::NeedsYou,
        needs_you_kind: Some(kind),
        error_kind: None,
        detail: Some(payload.to_string()),
        lock: None,
        exit_code: None,
    })
}

/// Validates and maps Claude `<CONFIG>\sessions\<pid>.json` (`V53`, `V54`).
#[must_use]
pub fn claude_session_registry_claim(
    raw: &Value,
    expected_pid: u32,
    expected_session_id: &str,
) -> ParsedSignal {
    let pid = raw.get("pid").and_then(Value::as_u64);
    let sid = raw.get("sessionId").and_then(Value::as_str);
    if pid != Some(u64::from(expected_pid)) || sid != Some(expected_session_id) {
        return ParsedSignal::CapabilityUnavailable("sessionsFile");
    }
    let status = raw.get("status").and_then(Value::as_str).unwrap_or("");
    let waiting_for = raw.get("waitingFor").and_then(Value::as_str).unwrap_or("");
    match status {
        "busy" => ParsedSignal::Claim(ClaimInput {
            source: Source::AgentsJson,
            state: StateName::Working,
            needs_you_kind: None,
            error_kind: None,
            detail: None,
            lock: None,
            exit_code: None,
        }),
        "idle" => ParsedSignal::Claim(ClaimInput {
            source: Source::AgentsJson,
            state: StateName::Idle,
            needs_you_kind: None,
            error_kind: None,
            detail: None,
            lock: None,
            exit_code: None,
        }),
        "waiting" => {
            let ny_kind = if waiting_for == "permission prompt" || waiting_for == "sandbox request"
            {
                NeedsYouKind::Permission
            } else {
                NeedsYouKind::Question
            };
            ParsedSignal::Claim(ClaimInput {
                source: Source::AgentsJson,
                state: StateName::NeedsYou,
                needs_you_kind: Some(ny_kind),
                error_kind: None,
                detail: (!waiting_for.is_empty()).then(|| waiting_for.to_string()),
                lock: None,
                exit_code: None,
            })
        }
        _ => ParsedSignal::Ignored,
    }
}

/// Maps Gemini CLI dynamic window titles (`05 §4.4.1`, `V56`, `V57`, `V58`).
#[must_use]
pub fn map_gemini_title(raw_title: &str, was_working_or_waiting: bool) -> ParsedSignal {
    let t = raw_title.trim_end();
    if t.is_empty() {
        return ParsedSignal::Ignored;
    }
    if t.starts_with("Gemini CLI (") {
        return ParsedSignal::CapabilityUnavailable("titleSignal");
    }
    if t.starts_with("\u{270B}  Action Required") {
        return ParsedSignal::Claim(ClaimInput {
            source: Source::Title,
            state: StateName::NeedsYou,
            needs_you_kind: Some(NeedsYouKind::Permission),
            error_kind: None,
            detail: None,
            lock: None,
            exit_code: None,
        });
    }
    if t.starts_with("\u{25C7}  Ready") {
        let state = if was_working_or_waiting {
            StateName::Done
        } else {
            StateName::Idle
        };
        return ParsedSignal::Claim(ClaimInput {
            source: Source::Title,
            state,
            needs_you_kind: None,
            error_kind: None,
            detail: None,
            lock: None,
            exit_code: None,
        });
    }
    if t.starts_with("\u{23F2}  Working") {
        return ParsedSignal::Claim(ClaimInput {
            source: Source::Title,
            state: StateName::Working,
            needs_you_kind: None,
            error_kind: None,
            detail: Some("shell running silently".to_string()),
            lock: None,
            exit_code: None,
        });
    }
    if let Some(after) = t.strip_prefix("\u{2726}  ") {
        let sub = strip_trailing_paren_ctx(after);
        return ParsedSignal::Claim(ClaimInput {
            source: Source::Title,
            state: StateName::Working,
            needs_you_kind: None,
            error_kind: None,
            detail: (!sub.is_empty()).then(|| sub.to_string()),
            lock: None,
            exit_code: None,
        });
    }
    ParsedSignal::Ignored
}

fn strip_trailing_paren_ctx(s: &str) -> &str {
    let trimmed = s.trim_end();
    if let Some(without_close) = trimmed.strip_suffix(')')
        && let Some(idx) = without_close.rfind(" (")
    {
        return &without_close[..idx];
    }
    trimmed
}

/// Strips sensitive `email` key from agy title-relay JSON (`V60`, `12 §5.1`).
#[must_use]
pub fn strip_agy_email(mut payload: Value) -> Value {
    if let Some(obj) = payload.as_object_mut() {
        obj.remove("email");
    }
    payload
}

/// Maps agy `title` relay JSON into a `StatusCmd` claim (`05 §4A.5`, `V59`).
#[must_use]
pub fn map_agy_title_json(raw: &Value, was_working: bool) -> ParsedSignal {
    if raw
        .get("tool_confirmation_pending")
        .and_then(Value::as_bool)
        == Some(true)
    {
        return ParsedSignal::Claim(ClaimInput {
            source: Source::StatusCmd,
            state: StateName::NeedsYou,
            needs_you_kind: Some(NeedsYouKind::Permission),
            error_kind: None,
            detail: Some("Antigravity is waiting for approval".to_string()),
            lock: None,
            exit_code: None,
        });
    }

    let agent_state = raw.get("agent_state").and_then(Value::as_str).unwrap_or("");
    let running_subagents = raw
        .get("subagents")
        .and_then(Value::as_array)
        .map_or(0, |arr| {
            arr.iter()
                .filter(|s| s.get("status").and_then(Value::as_str) == Some("running"))
                .count()
        });
    let task_count = raw.get("task_count").and_then(Value::as_u64).unwrap_or(0);
    let active_bg = usize::try_from(task_count)
        .unwrap_or(0)
        .max(running_subagents);

    match agent_state {
        "authenticating" => ParsedSignal::Claim(ClaimInput {
            source: Source::StatusCmd,
            state: StateName::NeedsYou,
            needs_you_kind: Some(NeedsYouKind::Auth),
            error_kind: None,
            detail: None,
            lock: None,
            exit_code: None,
        }),
        "working" | "tool_use" => ParsedSignal::Claim(ClaimInput {
            source: Source::StatusCmd,
            state: StateName::Working,
            needs_you_kind: None,
            error_kind: None,
            detail: (agent_state == "tool_use").then(|| "tool_use".to_string()),
            lock: None,
            exit_code: None,
        }),
        "reviewing" => ParsedSignal::Claim(ClaimInput {
            source: Source::StatusCmd,
            state: StateName::NeedsYou,
            needs_you_kind: Some(NeedsYouKind::Question),
            error_kind: None,
            detail: Some("review pending".to_string()),
            lock: None,
            exit_code: None,
        }),
        "idle" if active_bg > 0 && was_working => ParsedSignal::Claim(ClaimInput {
            source: Source::StatusCmd,
            state: StateName::Working,
            needs_you_kind: None,
            error_kind: None,
            detail: Some(format!("background: {active_bg}")),
            lock: None,
            exit_code: None,
        }),
        "idle" => ParsedSignal::Claim(ClaimInput {
            source: Source::StatusCmd,
            state: if was_working {
                StateName::Done
            } else {
                StateName::Idle
            },
            needs_you_kind: None,
            error_kind: None,
            detail: None,
            lock: None,
            exit_code: None,
        }),
        "error" => ParsedSignal::Claim(ClaimInput {
            source: Source::StatusCmd,
            state: StateName::Error,
            needs_you_kind: None,
            error_kind: Some(ErrorKind::Unknown),
            detail: None,
            lock: None,
            exit_code: None,
        }),
        _ => ParsedSignal::Ignored,
    }
}

/// Maps Codex `serverRequest/resolved` when not answered by Switchbay (`V61`).
#[must_use]
pub fn codex_app_server_resolved(request_id: &str) -> ParsedSignal {
    ParsedSignal::ApprovalResolved {
        request_id: request_id.to_string(),
        outcome: ApprovalOutcome::AnsweredInPane,
    }
}
