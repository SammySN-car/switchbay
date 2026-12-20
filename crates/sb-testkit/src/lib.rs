#![forbid(unsafe_code)]
//! Test kit: fake agent CLIs, YAML/JSON script runner, argv/env recorder, hook/title relay payloads, and fake Codex app-server.

pub mod app_server;
pub mod record;
pub mod relay;
pub mod script;

use thiserror::Error;

/// Errors raised by `sb-testkit` script parsing, recording, or server harnesses.
#[derive(Debug, Error)]
pub enum TestkitError {
    /// Underlying filesystem or process I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Invalid JSON or script payload.
    #[error("parse error: {0}")]
    Parse(String),
    /// HTTP relay POST failed or timed out.
    #[error("HTTP relay error: {0}")]
    Http(String),
    /// Expected terminal input did not match before EOF or timeout.
    #[error("input expectation failed: {0}")]
    Expect(String),
    /// Regular expression compilation failure.
    #[error("invalid regex: {0}")]
    Regex(#[from] regex::Error),
    /// WebSocket or app-server error.
    #[error("app-server error: {0}")]
    AppServer(String),
}

/// Recorded output for read-only inventory commands (`11 §3`), served by the fake CLIs.
/// The texts are the real outputs in `sb-adapters/fixtures/inventory`.
#[must_use]
pub fn inventory_reply(binary: &str, args: &[String]) -> Option<&'static str> {
    let reply = inventory_text(binary, args)?;
    #[cfg(debug_assertions)]
    if let Some(log) = std::env::var_os("SB_TESTKIT_INVENTORY_LOG") {
        use std::io::Write as _;
        let line = serde_json::json!({
            "binary": binary,
            "argv": args,
            "cwd": std::env::current_dir().ok(),
            "defaultsPath": std::env::var_os("GEMINI_CLI_SYSTEM_DEFAULTS_PATH").is_some(),
            "codexHome": std::env::var_os("CODEX_HOME"),
            "switchbaySession": std::env::var_os("SWITCHBAY_SESSION_ID").is_some(),
        });
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
        {
            let _ = writeln!(file, "{line}");
        }
    }
    Some(reply)
}

fn inventory_text(binary: &str, args: &[String]) -> Option<&'static str> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match (binary, args.as_slice()) {
        ("claude", ["plugin", "list", "--json"]) => {
            include_str!("../../sb-adapters/fixtures/inventory/claude_plugin_list.json")
        }
        // The real `claude auth status` also prints an email and ids; the fake keeps a marker
        // so tests can prove none of it is forwarded.
        ("claude", ["auth", "status"]) => {
            r#"{"loggedIn":true,"authMethod":"claude.ai","email":"SECRET-EMAIL@example.test","orgId":"SECRET-ORG"}"#
        }
        ("codex", ["login", "status"]) => "Logged in using ChatGPT\n",
        ("claude", ["mcp", "list"]) => {
            include_str!("../../sb-adapters/fixtures/inventory/claude_mcp_list_untrusted.txt")
        }
        ("codex", ["mcp", "list", "--json"]) => {
            include_str!("../../sb-adapters/fixtures/inventory/codex_mcp_list.json")
        }
        ("codex", ["plugin", "list", "--json"]) => "[]",
        ("gemini", ["extensions", "list", "-o", "json"]) => {
            include_str!("../../sb-adapters/fixtures/inventory/gemini_extensions_list.json")
        }
        ("gemini", ["skills", "list", "--all"]) => {
            include_str!("../../sb-adapters/fixtures/inventory/gemini_skills_list_all.txt")
        }
        ("gemini", ["mcp", "list"]) => {
            include_str!("../../sb-adapters/fixtures/inventory/gemini_mcp_list_untrusted.txt")
        }
        ("agy", ["plugin", "list", "--json"]) => {
            r#"[{"name":"review","enabled":true,"version":"1.0.0"}]"#
        }
        ("agy", ["login", "--status"]) => {
            "Signed in as SECRET-EMAIL@example.test (Google OAuth).\n"
        }
        ("agy", ["mcp", "list"]) => "docs: npx - Connected\n",
        _ => return None,
    })
}
