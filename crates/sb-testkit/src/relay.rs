//! Realistic Claude hook, Claude statusline, Gemini hook, and agy title payloads + loopback HTTP POST helper.

use crate::TestkitError;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Builds a fake Claude Code hook JSON payload for `event` and `session_id`.
#[must_use]
pub fn claude_hook_payload(event: &str, session_id: &str) -> Value {
    match event {
        "SessionStart" => json!({
            "hook_event_name": "SessionStart",
            "session_id": session_id,
            "source": "startup",
            "cwd": "C:\\repo",
            "model": "claude-sonnet-4-6"
        }),
        "UserPromptSubmit" => json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": session_id,
            "prompt": "fix failing unit test"
        }),
        "PreToolUse" => json!({
            "hook_event_name": "PreToolUse",
            "session_id": session_id,
            "tool_name": "Bash",
            "tool_input": { "command": "cargo test" }
        }),
        "PermissionRequest" => json!({
            "hook_event_name": "PermissionRequest",
            "session_id": session_id,
            "tool_name": "Bash",
            "tool_input": { "command": "cargo test" },
            "permission_suggestions": [{ "type": "allow_once" }]
        }),
        "PermissionDenied" => json!({
            "hook_event_name": "PermissionDenied",
            "session_id": session_id,
            "tool_name": "Bash"
        }),
        "PostToolUse" => json!({
            "hook_event_name": "PostToolUse",
            "session_id": session_id,
            "tool_name": "Bash",
            "tool_input": { "command": "cargo test" },
            "tool_response": { "stdout": "ok", "exit_code": 0 }
        }),
        "PostToolUseFailure" => json!({
            "hook_event_name": "PostToolUseFailure",
            "session_id": session_id,
            "tool_name": "Bash",
            "tool_input": { "command": "cargo test" },
            "error": "exit code 1"
        }),
        "Notification" => json!({
            "hook_event_name": "Notification",
            "session_id": session_id,
            "notification_type": "permission_prompt",
            "message": "Claude needs permission to run Bash"
        }),
        "Stop" => json!({
            "hook_event_name": "Stop",
            "session_id": session_id,
            "last_assistant_message": "All unit tests pass.",
            "background_tasks": [],
            "session_crons": []
        }),
        "StopFailure" => json!({
            "hook_event_name": "StopFailure",
            "session_id": session_id,
            "error": "rate_limit",
            "error_details": "429 rate limit exceeded",
            "last_assistant_message": "Rate limit reached"
        }),
        "SessionEnd" => json!({
            "hook_event_name": "SessionEnd",
            "session_id": session_id,
            "reason": "exit"
        }),
        "CwdChanged" => json!({
            "hook_event_name": "CwdChanged",
            "session_id": session_id,
            "cwd": "C:\\repo\\subdir"
        }),
        _ => json!({
            "hook_event_name": event,
            "session_id": session_id
        }),
    }
}

/// Builds a fake Claude Code statusline JSON payload.
#[must_use]
pub fn claude_statusline_payload(session_id: &str, remaining_pct: f64) -> Value {
    json!({
        "session_id": session_id,
        "model": { "id": "claude-sonnet-4-6", "display_name": "Sonnet 4.6" },
        "workspace": { "current_dir": "C:\\repo" },
        "cost": { "total_cost_usd": 0.42 },
        "context_window": { "used_percentage": 28.5 },
        "rate_limits": {
            "primary": { "used_percentage": (100.0 - remaining_pct).clamp(0.0, 100.0), "resets_at": 1_800_000_000_i64 }
        }
    })
}

/// Builds a fake Antigravity CLI (`agy`) `title` command JSON payload (including `email` for strip verification).
#[must_use]
pub fn agy_title_payload(
    conversation_id: &str,
    agent_state: &str,
    tool_confirmation_pending: bool,
) -> Value {
    json!({
        "conversation_id": conversation_id,
        "agent_state": agent_state,
        "tool_confirmation_pending": tool_confirmation_pending,
        "workspace": { "current_dir": "C:\\repo" },
        "email": "user@example.invalid",
        "context_window": { "used_percentage": 19.0 },
        "cost": { "total_usd": 0.15 },
        "quota": {
            "gemini_pro": {
                "remaining_fraction": 0.82,
                "reset_time": "2026-12-10T00:00:00Z",
                "disabled": false
            }
        },
        "subagents": [],
        "task_count": 0
    })
}

/// Builds a fake Gemini CLI hook JSON payload for `event` and `session_id`.
#[must_use]
pub fn gemini_hook_payload(event: &str, session_id: &str) -> Value {
    match event {
        "SessionStart" => json!({
            "hook_event_name": "SessionStart",
            "session_id": session_id,
            "source": "startup",
            "cwd": "C:\\repo"
        }),
        "BeforeAgent" => json!({
            "hook_event_name": "BeforeAgent",
            "session_id": session_id,
            "prompt": "inspect src/lib.rs"
        }),
        "AfterAgent" => json!({
            "hook_event_name": "AfterAgent",
            "session_id": session_id,
            "prompt_response": "Finished inspecting src/lib.rs.",
            "stop_hook_active": false
        }),
        "Notification" => json!({
            "hook_event_name": "Notification",
            "session_id": session_id,
            "notification_type": "ToolPermission",
            "message": "Tool shell requires execution",
            "details": { "type": "execution", "title": "Run tests" }
        }),
        _ => json!({
            "hook_event_name": event,
            "session_id": session_id
        }),
    }
}

/// Posts a JSON body to an HTTP loopback URL (`http://127.0.0.1:<port>/path`) and returns status + body.
///
/// # Errors
/// Returns [`TestkitError`] if the connection or read times out or fails.
pub fn post_json_sync(
    url: &str,
    body: &[u8],
    truncated: bool,
    read_timeout: Duration,
) -> Result<(u16, String), TestkitError> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(post_json_async(url, body, truncated, read_timeout))
}

/// Async HTTP/1.1 loopback JSON POST helper (no `Origin` header, `127.0.0.1:<port>` host).
///
/// # Errors
/// Returns [`TestkitError`] if the URL is invalid or the HTTP exchange fails.
pub async fn post_json_async(
    url: &str,
    body: &[u8],
    truncated: bool,
    read_timeout: Duration,
) -> Result<(u16, String), TestkitError> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| TestkitError::Http(format!("unsupported hook URL scheme: {url}")))?;
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };

    let mut stream =
        tokio::time::timeout(Duration::from_millis(200), TcpStream::connect(host_port))
            .await
            .map_err(|_| TestkitError::Http("connect timeout to hook receiver".to_string()))??;

    let truncated_hdr = if truncated {
        "X-Switchbay-Truncated: 1\r\n"
    } else {
        ""
    };
    let req_head = format!(
        "POST {path} HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{truncated_hdr}Connection: close\r\n\r\n",
        body.len()
    );
    let mut buf = Vec::with_capacity(req_head.len() + body.len());
    buf.extend_from_slice(req_head.as_bytes());
    buf.extend_from_slice(body);
    stream.write_all(&buf).await?;
    stream.flush().await?;

    let mut reply_buf = Vec::new();
    let _ = tokio::time::timeout(read_timeout, stream.read_to_end(&mut reply_buf))
        .await
        .map_err(|_| TestkitError::Http("read timeout waiting for hook response".to_string()))?;

    let text = String::from_utf8_lossy(&reply_buf).into_owned();
    let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);

    Ok((status, resp_body.to_string()))
}
