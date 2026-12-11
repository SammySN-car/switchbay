#![cfg(windows)]

mod common;

use std::time::{Duration, Instant};

use common::{
    Daemon, Host, Preset, launch_params, toml_lit, wait_all_dead, workspace_bin, write_script,
};
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::too_many_lines)]
async fn e2e_09_daemon_crash_restores_and_natively_resumes_generic_and_claude() {
    let data = tempfile::Builder::new()
        .prefix("sb-restore-")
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
        id: "restore",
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
        &[("CLAUDE_CONFIG_DIR", &home)],
    );
    std::fs::copy(
        workspace_bin("sb-hook", "switchbay-hook"),
        daemon.bin.join("switchbay-hook.exe"),
    )
    .expect("stage relay");
    let mut ui = daemon.client().await;
    let generic = ui
        .rpc("session.launch", launch_params("restore", &daemon.work))
        .await;
    let claude = ui
        .rpc(
            "session.launch",
            json!({
                "agent":"claude","cwd":daemon.work,"size":{"cols":100,"rows":25}
            }),
        )
        .await;
    // Kill immediately after the successful launch response, with no IPC query to flush the store.
    let data = daemon.take_data();
    let sessions = [&generic["session"], &claude["session"]];
    let first_pids =
        sessions.map(|s| u32::try_from(s["pid"].as_u64().expect("PID")).expect("PID range"));
    assert_eq!(
        wait_all_dead(&first_pids, Duration::from_secs(3)),
        Vec::<u32>::new()
    );
    drop(ui);
    let before = Instant::now();
    let daemon = Daemon::start_configured_with_env(
        data,
        Host::Inbox,
        &presets,
        &config,
        &[("CLAUDE_CONFIG_DIR", &home)],
    );
    let mut ui = daemon.client().await;
    let listed = ui
        .rpc(
            "session.list",
            json!({"filter":{"resumableAfterLoss":true}}),
        )
        .await;
    assert!(
        before.elapsed() < Duration::from_secs(3),
        "restore took {:?}",
        before.elapsed()
    );
    let restored = listed["sessions"].as_array().expect("lost sessions");
    assert_eq!(restored.len(), 2);
    for previous in sessions {
        let id = previous["sessionId"].as_str().expect("session ID");
        let lost = restored
            .iter()
            .find(|s| s["sessionId"] == id)
            .expect("listed lost session");
        assert_eq!(lost["state"]["state"], "exited");
        assert_eq!(lost["state"]["source"], "daemon");
        assert_eq!(lost["exit"]["reason"], "daemon_lost");
        assert_eq!(lost["state"]["since"], lost["exit"]["at"]);
        assert_eq!(lost["agentSessionId"], previous["agentSessionId"]);
        let result = ui
            .rpc(
                "session.resume",
                json!({"sessionId":id,"size":{"cols":100,"rows":25}}),
            )
            .await;
        let resumed = &result["session"];
        assert_eq!(resumed["sessionId"], id);
        assert_eq!(resumed["live"], true);
        assert_ne!(resumed["currentRunId"], previous["currentRunId"]);
        let screen = if lost["agent"] == "claude" {
            let record = daemon
                .data_dir()
                .join("run/sessions")
                .join(id)
                .join("launch.json");
            let launch: Value =
                serde_json::from_slice(&std::fs::read(record).expect("launch record"))
                    .expect("record JSON");
            let cmdline = launch["commandLine"].as_str().expect("native argv");
            assert!(cmdline.contains("--resume"));
            assert!(cmdline.contains(lost["agentSessionId"].as_str().expect("native session id")));
            "CLAUDE_READY"
        } else {
            "SAME_READY"
        };
        ui.wait_screen(id, screen, Duration::from_secs(8)).await;
    }
}
