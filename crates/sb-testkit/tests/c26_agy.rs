#![cfg(windows)]

mod common;

use std::time::Duration;

use common::{Daemon, Host, toml_lit, workspace_bin};
use serde_json::{Value, json};

const CONVERSATION: &str = "01bf4e2c-c860-49ef-9eca-406754361cf5";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agy_usage_runs_only_on_explicit_refresh() {
    let temp = tempfile::TempDir::new().expect("temp data directory");
    let home = temp.path().join("home");
    std::fs::create_dir(&home).expect("test home");
    let script = temp.path().join("script.json");
    std::fs::write(&script, r#"[{"sleep":30000}]"#).expect("fake agent script");
    let marker = temp.path().join("usage-ran");
    let config = format!(
        "\n[agents.agy]\npath = {}\n[agents.agy.env]\nSB_TESTKIT_AGY_SCRIPT = {}\nSB_TESTKIT_AGY_USAGE_MARKER = {}\n",
        toml_lit(env!("CARGO_BIN_EXE_fake-agy")),
        toml_lit(&script.to_string_lossy()),
        toml_lit(&marker.to_string_lossy())
    );
    let daemon = Daemon::start_configured_with_env(
        temp,
        Host::Inbox,
        &[],
        &config,
        &[("USERPROFILE", &home)],
    );
    let mut ui = daemon.client().await;
    let response = ui
        .rpc(
            "session.launch",
            json!({"agent":"agy", "cwd":daemon.work,"size":{"cols":100,"rows":30}}),
        )
        .await;
    let id = &response["session"]["sessionId"];
    ui.rpc("quota.get", json!({})).await;
    assert!(!marker.exists());
    let refresh = ui.rpc("quota.refresh", json!({"sessionId":id})).await;
    assert_eq!(refresh["entry"]["source"], "agy_usage");
    assert_eq!(
        refresh["entry"]["windows"][0]["usedPercent"].as_f64(),
        Some(75.0)
    );
    assert_eq!(
        refresh["entry"]["windows"][0]["resetsAt"],
        1_800_000_000_000_i64
    );
    assert_eq!(
        std::fs::read_to_string(marker).expect("usage cwd"),
        daemon.work.to_string_lossy()
    );
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn vt11_agy_cmd_shim_launch_title_relay_quota_and_resume() {
    let temp = tempfile::Builder::new()
        .prefix("sb-agy-")
        .tempdir()
        .expect("test data");
    let home = temp.path().join("home");
    let config_dir = home.join(".gemini/antigravity-cli");
    std::fs::create_dir_all(&config_dir).expect("test home");
    let user_settings = config_dir.join("settings.json");
    let original = br#"{"title":{"enabled":false},"agentMode":"plan"}"#;
    std::fs::write(&user_settings, original).expect("test settings");

    let shim = temp.path().join("fake-agy.cmd");
    std::fs::write(
        &shim,
        format!("@echo off\r\n\"{}\" %*\r\n", env!("CARGO_BIN_EXE_fake-agy")),
    )
    .expect("test cmd shim");
    let script = temp.path().join("script.json");
    let title = temp.path().join("title.json");
    std::fs::write(
        &title,
        json!({
            "agent_state":"idle", "conversation_id":CONVERSATION,
            "quota":{"daily":{"remaining_fraction":0.5,"reset_in_seconds":5}},
            "email":"fixture@example.invalid"
        })
        .to_string(),
    )
    .expect("title payload");
    std::fs::write(
        &script,
        json!([
            {"agy_title":{"json_file":"title.json"}}, {"sleep":30_000}
        ])
        .to_string(),
    )
    .expect("script fixture");
    let config = format!(
        "\n[agents.agy]\npath = {}\n[agents.agy.env]\nSB_TESTKIT_AGY_SCRIPT = {}\n",
        toml_lit(&shim.to_string_lossy()),
        toml_lit(&script.to_string_lossy()),
    );
    let daemon = Daemon::start_configured_with_env(
        temp,
        Host::Inbox,
        &[],
        &config,
        &[("USERPROFILE", &home)],
    );
    std::fs::copy(
        workspace_bin("sb-hook", "switchbay-hook"),
        daemon.bin.join("switchbay-hook.exe"),
    )
    .expect("stage fake fixture relay");
    let mut ui = daemon.client().await;
    let size = json!({"cols":100,"rows":30});
    let launched = ui
        .rpc(
            "session.launch",
            json!({
                "agent":"agy", "cwd": daemon.work, "size": size,
            }),
        )
        .await;
    let session = &launched["session"];
    let sid = session["sessionId"].as_str().expect("session");
    assert_eq!(session["agentVersion"], "1.5.9");
    assert_eq!(session["capabilities"]["launchMode"], "cmd");
    assert_eq!(session["capabilities"]["approvals"], "alert");
    assert_eq!(session["profileId"], "prf_default");
    let runtime = daemon.data_dir().join("run/sessions").join(sid);
    let settings: Value = serde_json::from_slice(
        &std::fs::read(runtime.join("agy-settings.json")).expect("injected settings"),
    )
    .expect("title settings");
    assert_eq!(settings.as_object().expect("settings object").len(), 1);
    assert_eq!(settings["title"]["type"], "command");
    assert!(
        settings["title"]["command"]
            .as_str()
            .expect("relay")
            .contains(" agy title --cfg ")
    );
    ui.wait_session(sid, Duration::from_secs(8), |v| {
        v["session"]["agentSessionId"] == CONVERSATION
    })
    .await;
    // V43: the end-to-end claim retains status_cmd provenance.
    ui.wait_session(sid, Duration::from_secs(4), |v| {
        v["session"]["state"]["state"] == "idle"
            && v["session"]["state"]["source"] == "status_cmd"
            && v["session"]["capabilities"]["statusCmd"] == "active"
    })
    .await;
    let quota = ui.rpc("quota.get", json!({})).await;
    assert_eq!(quota["entries"][0]["source"], "agy_title");
    assert_eq!(quota["entries"][0]["windows"][0]["usedPercent"], 50.0);
    ui.rpc("session.kill", json!({"sessionId":sid})).await;
    // `session.kill` is asynchronous (03 §6.9): resume only after the run has ended.
    ui.wait_session(sid, Duration::from_secs(8), |v| {
        v["session"]["live"] == false
    })
    .await;
    ui.rpc("session.resume", json!({"sessionId":sid,"size":size}))
        .await;
    let launch = std::fs::read_to_string(runtime.join("launch.json")).expect("resume record");
    // cmd-mode launches quote every argument (04 §3.3), so accept both spellings.
    let record: serde_json::Value = serde_json::from_str(&launch).expect("resume record JSON");
    let command = record["commandLine"].as_str().expect("resume command line");
    assert!(
        command.contains(&format!("--conversation {CONVERSATION}"))
            || command.contains(&format!("\"--conversation\" \"{CONVERSATION}\"")),
        "resume command line: {command}"
    );
    assert!(launch.contains("--settings"));
    ui.rpc("session.kill", json!({"sessionId":sid})).await;
    assert_eq!(
        std::fs::read(user_settings).expect("unchanged fake home"),
        original
    );
}
