//! Sign-in status through each CLI's own status command (`11 §4.4`).
//!
//! Only the coarse state and sign-in method survive parsing. Claude's `auth status` prints an
//! email address, an organisation and ids; none of them is read into a value that leaves this
//! module, and credential files are never opened.

use std::time::Duration;

use sb_protocol::{AgentId, AuthState};
use serde_json::Value;

/// One read-only status invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthCommand {
    pub args: &'static [&'static str],
    pub timeout: Duration,
}

/// The parsed answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub state: AuthState,
    pub method: Option<String>,
}

/// The status command of `agent`, or `None` when the CLI has none (Gemini CLI, Antigravity
/// CLI, generic presets).
#[must_use]
pub fn command(agent: AgentId) -> Option<AuthCommand> {
    let args: &'static [&'static str] = match agent {
        AgentId::Claude => &["auth", "status"],
        AgentId::Codex => &["login", "status"],
        // `agy login --status` exits 0 when signed in and 1 otherwise (agy >= 1.5.2x).
        AgentId::Agy => &["login", "--status"],
        AgentId::Gemini | AgentId::Generic => return None,
    };
    Some(AuthCommand {
        args,
        timeout: Duration::from_secs(15),
    })
}

/// Why `agent` has no status, for the `note` field.
#[must_use]
pub fn no_command_note(agent: AgentId) -> &'static str {
    match agent {
        AgentId::Gemini => "Gemini CLI has no sign-in status command; open it to check.",
        _ => "This agent has no sign-in status command.",
    }
}

/// Reduces a free-form method label to a short, harmless token.
fn token(raw: &str) -> Option<String> {
    let t: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' '))
        .take(32)
        .collect();
    let t = t.trim().to_ascii_lowercase();
    (!t.is_empty()).then_some(t)
}

/// Parses one status run. `None` means the output was not understood (state `unknown`).
#[must_use]
pub fn parse(agent: AgentId, exit_code: Option<u32>, stdout: &str, stderr: &str) -> Option<Parsed> {
    match agent {
        AgentId::Agy => parse_agy(exit_code, stdout),
        AgentId::Claude => parse_claude(stdout),
        AgentId::Codex => parse_codex(stdout, stderr),
        _ => None,
    }
}

/// `agy login --status`: exit 0 and "Signed in as <email> (Google OAuth)." when signed in, exit 1
/// otherwise. The email is never read into a value; only a fixed method vocabulary survives.
fn parse_agy(exit_code: Option<u32>, stdout: &str) -> Option<Parsed> {
    match exit_code? {
        0 => {
            let text = stdout.to_ascii_lowercase();
            let method = if text.contains("api key") {
                Some("api key".to_owned())
            } else if text.contains("oauth") {
                Some("google".to_owned())
            } else {
                None
            };
            Some(Parsed {
                state: AuthState::SignedIn,
                method,
            })
        }
        1 => Some(Parsed {
            state: AuthState::SignedOut,
            method: None,
        }),
        _ => None,
    }
}

fn parse_claude(stdout: &str) -> Option<Parsed> {
    let value: Value = serde_json::from_str(stdout.trim()).ok()?;
    let logged_in = value.get("loggedIn")?.as_bool()?;
    if logged_in {
        let method = value
            .get("authMethod")
            .and_then(Value::as_str)
            .and_then(token);
        return Some(Parsed {
            state: AuthState::SignedIn,
            method,
        });
    }
    // `claude auth status` exits 1 when signed out; the JSON is authoritative either way.
    Some(Parsed {
        state: AuthState::SignedOut,
        method: None,
    })
}

fn parse_codex(stdout: &str, stderr: &str) -> Option<Parsed> {
    // Codex writes its one-line answer to stderr on some versions and stdout on others.
    let text = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    if text.contains("not logged in") {
        return Some(Parsed {
            state: AuthState::SignedOut,
            method: None,
        });
    }
    if let Some(rest) = text.split("logged in").nth(1) {
        // Only a fixed vocabulary is kept: the line can end in a masked key.
        let line = rest.lines().next().unwrap_or_default();
        let method = if line.contains("chatgpt") {
            Some("chatgpt".to_owned())
        } else if line.contains("api key") {
            Some("api key".to_owned())
        } else {
            None
        };
        return Some(Parsed {
            state: AuthState::SignedIn,
            method,
        });
    }
    None
}
