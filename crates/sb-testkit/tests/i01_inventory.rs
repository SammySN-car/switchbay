#![cfg(windows)]
//! I-01/I-02 (FR-901..906): `inventory.scan` runs the agents' read-only list commands (fakes
//! answering with recorded real output) plus the file scan of a temp `USERPROFILE`, and keeps
//! health checks behind `includeHealthChecks`.

mod common;

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use common::{Client, Daemon, Host};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(30);

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    std::fs::write(path, text).expect("fixture");
}

fn lit(path: &Path) -> String {
    format!("'{}'", path.display())
}

async fn scan(ui: &mut Client, params: Value, count: usize) -> Vec<Value> {
    let op = ui.rpc("inventory.scan", params).await["operationId"].clone();
    let mut snapshots = Vec::new();
    while snapshots.len() < count {
        let note = ui
            .notification("inventory.updated", WAIT, |p| p["operationId"] == op)
            .await;
        snapshots.push(note["snapshot"].clone());
    }
    snapshots
}

fn snapshot<'a>(all: &'a [Value], agent: &str) -> &'a Value {
    all.iter()
        .find(|s| s["agent"] == agent)
        .unwrap_or_else(|| panic!("no {agent} snapshot"))
}

fn item<'a>(snapshot: &'a Value, kind: &str, name: &str) -> &'a Value {
    snapshot["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|i| i["kind"] == kind && i["name"] == name)
        .unwrap_or_else(|| panic!("no {kind} {name} in {snapshot:#}"))
}

fn invocations(log: &Path) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).expect("log line"))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::too_many_lines)] // one end-to-end scenario
async fn it_inv_01_scan_lists_commands_and_files_read_only() {
    let data = tempfile::Builder::new()
        .prefix("sb-inventory-")
        .tempdir()
        .expect("isolated data");
    let home = data.path().join("home");
    let log = data.path().join("inventory.log");
    write(
        &home
            .join(".claude")
            .join("skills")
            .join("tidy")
            .join("SKILL.md"),
        "---\nname: tidy\ndescription: Keeps it tidy\n---\n",
    );
    write(
        &home.join(".claude").join(".credentials.json"),
        "SECRET-CLAUDE",
    );
    write(&home.join(".codex").join("auth.json"), "SECRET-CODEX");
    write(
        &home.join(".gemini").join("settings.json"),
        r#"{"mcpServers":{"a":{"command":"a.exe"},"b":{"httpUrl":"https://b/mcp?k=SECRET-URL"}}}"#,
    );
    write(
        &home.join(".gemini").join("oauth_creds.json"),
        "SECRET-GEMINI",
    );
    let mut config = String::new();
    for (agent, bin) in [
        ("claude", env!("CARGO_BIN_EXE_fake-claude")),
        ("codex", env!("CARGO_BIN_EXE_fake-codex")),
        ("gemini", env!("CARGO_BIN_EXE_fake-gemini")),
        ("agy", env!("CARGO_BIN_EXE_fake-agy")),
    ] {
        let _ = write!(
            config,
            "\n[agents.{agent}]\npath = {}\n[agents.{agent}.env]\nSB_TESTKIT_INVENTORY_LOG = {}\n",
            lit(Path::new(bin)),
            lit(&log),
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
    let repo = daemon.work.clone();
    write(&repo.join("AGENTS.md"), "# repo agents");
    write(
        &repo
            .join(".agents")
            .join("skills")
            .join("shared")
            .join("SKILL.md"),
        "---\nname: shared\n---\n",
    );
    let mut ui = daemon.client().await;
    ui.rpc("daemon.subscribe", json!({"topics":["inventory"]}))
        .await;

    let repo_s = repo.to_string_lossy().into_owned();
    let all = scan(&mut ui, json!({"repoPath": repo_s}), 4).await;
    let text = serde_json::to_string(&all).expect("json");
    for secret in [
        "SECRET",
        "credentials",
        "auth.json",
        "oauth_creds",
        "a.exe --",
    ] {
        assert!(!text.contains(secret), "{secret} leaked into the inventory");
    }

    // FR-906: each item names the command or file it came from.
    let claude = snapshot(&all, "claude");
    let plugin = item(claude, "plugin", "cc-plugin-agents-md@builtin");
    assert_eq!(plugin["origin"], "claude plugin list --json");
    let tidy = item(claude, "skill", "tidy");
    assert!(
        tidy["origin"]
            .as_str()
            .is_some_and(|o| o.ends_with("SKILL.md"))
    );
    assert_eq!(tidy["details"]["visibleTo"]["codex"], "no");
    let codex = snapshot(&all, "codex");
    let demo = item(codex, "mcp_server", "demo");
    assert_eq!(demo["origin"], "codex mcp list --json");
    assert_eq!(demo["details"]["envNames"], json!(["LOG"]));
    // FR-903: repo `.agents/skills` is visible to Codex, Gemini and agy, not Claude.
    let shared = item(codex, "skill", "shared");
    assert_eq!(
        shared["details"]["visibleTo"],
        json!({"claude":"no","codex":"yes","gemini":"yes","agy":"yes"})
    );
    let gemini = snapshot(&all, "gemini");
    item(gemini, "skill", "skill-creator");
    let b = item(gemini, "mcp_server", "b");
    assert_eq!(b["details"]["url"], "https://b/mcp");
    let agy = snapshot(&all, "agy");
    assert_eq!(
        item(agy, "plugin", "review")["origin"],
        "agy plugin list --json"
    );
    assert!(
        all.iter()
            .all(|s| s["repoPath"].is_string() && s["profileId"] == "prf_default")
    );

    // FR-902: without the explicit click no command that starts or contacts servers ran.
    let ran = invocations(&log);
    let argv: Vec<String> = ran
        .iter()
        .map(|r| {
            let args: Vec<&str> = r["argv"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            format!("{} {}", r["binary"].as_str().unwrap_or(""), args.join(" "))
        })
        .collect();
    assert_eq!(
        argv,
        [
            "claude plugin list --json",
            "codex mcp list --json",
            "gemini extensions list -o json",
            "gemini skills list --all",
            "agy plugin list --json",
        ]
    );
    for record in &ran {
        let cwd = record["cwd"].as_str().expect("cwd");
        assert!(
            cwd.eq_ignore_ascii_case(&repo_s)
                || std::fs::canonicalize(cwd).ok() == std::fs::canonicalize(&repo).ok(),
            "commands run in the repo: {cwd}"
        );
        assert_eq!(record["defaultsPath"], false, "{record}");
        assert_eq!(record["switchbaySession"], false, "{record}");
    }

    // The explicit "Check MCP servers" click runs `gemini mcp list` (limit 10 s + 6 s × 2).
    let checked = scan(
        &mut ui,
        json!({"agent":"gemini","repoPath": repo_s, "includeHealthChecks": true}),
        1,
    )
    .await;
    let demo = item(&checked[0], "mcp_server", "demo");
    assert_eq!(demo["origin"], "gemini mcp list");
    assert_eq!(demo["status"], "not checked (folder untrusted)");
    assert!(
        invocations(&log)
            .iter()
            .any(|r| r["argv"] == json!(["mcp", "list"]))
    );

    let stored = ui.rpc("inventory.get", json!({"repoPath": repo_s})).await;
    let snapshots = stored["snapshots"].as_array().expect("snapshots");
    assert_eq!(snapshots.len(), 4);
    let latest_gemini = snapshot(snapshots, "gemini");
    assert_eq!(latest_gemini["snapshotId"], checked[0]["snapshotId"]);

    let err = ui
        .rpc_err("inventory.scan", json!({"agent":"generic"}))
        .await;
    assert_eq!(err.code, -32602);
    let err = ui
        .rpc_err("inventory.scan", json!({"profileId":"prf_missing"}))
        .await;
    assert_eq!(err.code, -32040);
}
