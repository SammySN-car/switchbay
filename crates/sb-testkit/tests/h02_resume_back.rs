#![cfg(windows)]
//! H-01/H-02: handoff chain, resume source with a return package, and package deletion
//! (08 §3, §8, §9; FR-606..608), with fake agents only.

mod common;

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use common::{Client, Daemon, Host, Preset, launch_params, toml_lit, workspace_bin, write_script};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(8);
fn size() -> Value {
    json!({"cols":100,"rows":25})
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", dir.join(".no-global-gitconfig"))
        .status()
        .expect("run git");
    assert!(status.success(), "git {args:?} failed");
}

async fn wait_status(ui: &mut Client, id: &str, status: &str) -> Value {
    let started = Instant::now();
    loop {
        let got = ui.rpc("handoff.get", json!({"handoffId":id})).await;
        if got["handoff"]["status"] == status {
            return got;
        }
        assert!(
            started.elapsed() < WAIT,
            "handoff {id} never reached {status}: {got}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn stop(ui: &mut Client, id: &str) {
    ui.rpc("session.kill", json!({"sessionId":id})).await;
    ui.wait_session(id, WAIT, |v| v["session"]["live"] == false)
        .await;
}

fn command_line(daemon: &Daemon, id: &str) -> String {
    let record = daemon
        .data_dir()
        .join("run/sessions")
        .join(id)
        .join("launch.json");
    let launch: Value =
        serde_json::from_slice(&std::fs::read(record).expect("launch record")).expect("JSON");
    launch["commandLine"]
        .as_str()
        .expect("command line")
        .to_owned()
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn h02_resume_source_with_return_package_extends_the_chain() {
    let data = tempfile::Builder::new()
        .prefix("sb-resume-back-")
        .tempdir()
        .expect("isolated data");
    let home = data.path().join("claude-home");
    std::fs::create_dir(&home).expect("isolated Claude config");
    let script = write_script(
        data.path(),
        "hold.json",
        &json!([{"print":"CLAUDE_READY"}, {"sleep":30000}]),
    );
    let config = format!(
        "\n[agents.claude]\npath = {}\n[agents.claude.env]\nSB_TESTKIT_CLAUDE_SCRIPT = {}\n",
        toml_lit(env!("CARGO_BIN_EXE_fake-claude")),
        toml_lit(&script.to_string_lossy())
    );
    let presets = [Preset {
        id: "target",
        command: "fake-agent",
        args: &["same"],
        resume_args: &["same"],
        initial_prompt_args: &[],
    }];
    let daemon = Daemon::start_configured_with_env(
        data,
        Host::Inbox,
        &presets,
        &config,
        &[("CLAUDE_CONFIG_DIR", &home), ("USERPROFILE", &home)],
    );
    std::fs::copy(
        workspace_bin("sb-hook", "switchbay-hook"),
        daemon.bin.join("switchbay-hook.exe"),
    )
    .expect("stage relay");
    let work = daemon.work.clone();
    git(&work, &["init", "-q"]);
    let mut ui = daemon.client().await;

    // A (Claude) → B (generic): a normal manual handoff.
    let a = ui
        .rpc(
            "session.launch",
            json!({"agent":"claude","cwd":work,"size":size()}),
        )
        .await["session"]["sessionId"]
        .as_str()
        .expect("source id")
        .to_owned();
    ui.wait_screen(&a, "CLAUDE_READY", WAIT).await;
    let prepared = ui
        .rpc(
            "handoff.prepare",
            json!({"sourceSessionId":a,"targetAgent":"generic","targetPresetId":"target","reason":"manual"}),
        )
        .await;
    let first = prepared["handoff"]["handoffId"]
        .as_str()
        .expect("handoff id")
        .to_owned();
    let launched = ui
        .rpc(
            "handoff.launch",
            json!({"handoffId":first,"confirmDirty":true,"size":size()}),
        )
        .await;
    let b = launched["targetSession"]["sessionId"]
        .as_str()
        .expect("target id")
        .to_owned();
    wait_status(&mut ui, &first, "launched").await;

    // An unrelated session has a one-node chain.
    let lone = ui
        .rpc("session.launch", launch_params("target", &work))
        .await["session"]["sessionId"]
        .as_str()
        .expect("lone id")
        .to_owned();
    let chain = ui.rpc("handoff.chain", json!({"sessionId":lone})).await;
    assert_eq!(chain["nodes"].as_array().map(Vec::len), Some(1));
    assert_eq!(chain["edges"], json!([]));
    stop(&mut ui, &lone).await;

    // Resume source is refused while the source is still running.
    let err = ui
        .rpc_err(
            "handoff.resumeSource",
            json!({"handoffId":first,"createReturnPackage":true,"size":size()}),
        )
        .await;
    assert_eq!(err.code, -32602, "{err:?}");
    stop(&mut ui, &a).await;

    // A dirty tree needs confirmation first, and the refusal leaves no draft behind.
    std::fs::write(work.join("dirty.txt"), "uncommitted").expect("dirty file");
    let before = ui.rpc("handoff.list", json!({})).await["handoffs"]
        .as_array()
        .map(Vec::len);
    let err = ui
        .rpc_err(
            "handoff.resumeSource",
            json!({"handoffId":first,"createReturnPackage":true,"size":size()}),
        )
        .await;
    assert_eq!(err.code, -32032, "{err:?}");
    assert!(err.data.as_ref().expect("data")["dirtyCount"].as_u64() > Some(0));
    let after = ui.rpc("handoff.list", json!({})).await["handoffs"]
        .as_array()
        .map(Vec::len);
    assert_eq!(
        before,
        after,
        "a refused resume must not create a draft: {err:?} {}",
        ui.rpc("handoff.list", json!({})).await
    );

    // B → A as a resume_back package, resuming A natively with the package prompt.
    let resumed = ui
        .rpc(
            "handoff.resumeSource",
            json!({"handoffId":first,"createReturnPackage":true,"confirmDirty":true,"size":size()}),
        )
        .await;
    let back = &resumed["handoff"];
    let second = back["handoffId"].as_str().expect("return id").to_owned();
    assert_eq!(back["reason"], "resume_back");
    assert_eq!(back["parentHandoffId"], first.as_str());
    assert_eq!(back["sourceSessionId"], b.as_str());
    assert_eq!(back["targetAgent"], "claude");
    assert_eq!(back["targetSessionId"], a.as_str());
    assert_eq!(resumed["session"]["sessionId"], a.as_str());
    assert_eq!(resumed["session"]["live"], true);
    let package = Path::new(back["packageDir"].as_str().expect("package dir")).to_owned();
    let markdown = std::fs::read_to_string(package.join("HANDOFF.md")).expect("return package");
    assert!(
        markdown.contains(&format!("`{first}`")),
        "chain list: {markdown}"
    );
    let cmdline = command_line(&daemon, &a);
    assert!(cmdline.contains("--resume"), "{cmdline}");
    // The launch record keeps only the prompt length (no prompt text is stored).
    let prompt = format!(
        "Read .switchbay/handoffs/{second}/HANDOFF.md and continue the task it describes. First restate the task and the next step."
    );
    assert!(
        cmdline.ends_with(&format!("<prompt:{} chars>", prompt.chars().count())),
        "{cmdline}"
    );
    ui.wait_screen(&a, "CLAUDE_READY", WAIT).await;
    wait_status(&mut ui, &second, "launched").await;

    // Chain from any member: Claude (A) → generic (B) → Claude (A again).
    for member in [&a, &b] {
        let chain = ui.rpc("handoff.chain", json!({"sessionId":member})).await;
        let nodes: Vec<_> = chain["nodes"]
            .as_array()
            .expect("nodes")
            .iter()
            .map(|n| n["sessionId"].as_str().expect("id").to_owned())
            .collect();
        assert_eq!(nodes, [a.clone(), b.clone(), a.clone()]);
        let edges = chain["edges"].as_array().expect("edges");
        assert_eq!(edges.len(), 2);
        assert_eq!(edges[0]["handoffId"], first.as_str());
        assert_eq!(edges[0]["reason"], "manual");
        assert_eq!(edges[1]["handoffId"], second.as_str());
        assert_eq!(edges[1]["reason"], "resume_back");
        assert_eq!(edges[1]["from"], b.as_str());
        assert_eq!(edges[1]["to"], a.as_str());
    }

    // Plain resume (no return package) returns no handoff.
    stop(&mut ui, &a).await;
    let plain = ui
        .rpc(
            "handoff.resumeSource",
            json!({"handoffId":first,"createReturnPackage":false,"size":size()}),
        )
        .await;
    assert!(plain.get("handoff").is_none());
    assert_eq!(plain["session"]["live"], true);

    // Delete package removes only Switchbay's files; a user file keeps the folder.
    let first_dir = Path::new(prepared["handoff"]["packageDir"].as_str().expect("dir")).to_owned();
    assert!(first_dir.join("HANDOFF.md").is_file());
    ui.rpc("handoff.deletePackage", json!({"handoffId":first}))
        .await;
    assert!(!first_dir.exists());
    assert_eq!(
        ui.rpc("handoff.get", json!({"handoffId":first})).await["packageMarkdown"],
        Value::Null
    );
    std::fs::write(package.join("notes.txt"), "mine").expect("user file");
    let err = ui
        .rpc_err("handoff.deletePackage", json!({"handoffId":second}))
        .await;
    assert_eq!(err.code, -32031, "{err:?}");
    assert!(package.join("notes.txt").is_file());
    assert!(!package.join("HANDOFF.md").exists());
    let err = ui
        .rpc_err("handoff.deletePackage", json!({"handoffId":"hof_missing"}))
        .await;
    assert_eq!(err.code, -32030);

    for id in [&a, &b] {
        ui.rpc("session.kill", json!({"sessionId":id})).await;
    }
}
