#![cfg(windows)]
//! `profile.authStatus` (11 §4.4): each agent's own status command through fake CLIs. Claude
//! and Codex answer; Gemini and Antigravity have no such command and report `unknown`. The
//! fake Claude prints an email and ids like the real one, and none of it may reach the client.

mod common;

use std::fmt::Write as _;
use std::path::Path;

use common::{Daemon, Host};
use serde_json::{Value, json};

fn lit(path: &Path) -> String {
    format!("'{}'", path.display())
}

fn status<'a>(result: &'a Value, agent: &str) -> &'a Value {
    result["statuses"]
        .as_array()
        .expect("statuses")
        .iter()
        .find(|s| s["agent"] == agent)
        .unwrap_or_else(|| panic!("no {agent} status in {result:#}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_prof_01_auth_status_uses_the_cli_status_command_and_leaks_nothing() {
    let data = tempfile::Builder::new()
        .prefix("sb-auth-")
        .tempdir()
        .expect("isolated data");
    let home = data.path().join("home");
    std::fs::create_dir_all(&home).expect("home");
    let mut config = String::new();
    for (agent, bin) in [
        ("claude", env!("CARGO_BIN_EXE_fake-claude")),
        ("codex", env!("CARGO_BIN_EXE_fake-codex")),
        ("gemini", env!("CARGO_BIN_EXE_fake-gemini")),
        ("agy", env!("CARGO_BIN_EXE_fake-agy")),
    ] {
        let _ = write!(
            config,
            "\n[agents.{agent}]\npath = {}\n",
            lit(Path::new(bin))
        );
    }
    let daemon = Daemon::start_configured_with_env(
        data,
        Host::Inbox,
        &[],
        &config,
        &[
            ("USERPROFILE", &home),
            ("ProgramData", &home.join("programdata")),
        ],
    );
    let mut ui = daemon.client().await;

    let result = ui.rpc("profile.authStatus", json!({})).await;
    assert_eq!(result["profileId"], "prf_default");
    let claude = status(&result, "claude");
    assert_eq!(claude["state"], "signed_in");
    assert_eq!(claude["method"], "claude.ai");
    let codex = status(&result, "codex");
    assert_eq!(codex["state"], "signed_in");
    assert_eq!(codex["method"], "chatgpt");
    let agy = status(&result, "agy");
    assert_eq!(agy["state"], "signed_in");
    assert_eq!(agy["method"], "google");
    let gemini = status(&result, "gemini");
    assert_eq!(gemini["state"], "unknown");
    assert!(
        gemini["note"]
            .as_str()
            .is_some_and(|n| n.contains("status command"))
    );
    let text = result.to_string();
    for secret in ["SECRET", "example.test", "@"] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
}
