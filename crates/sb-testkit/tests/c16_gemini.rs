#![cfg(windows)]

mod common;

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::time::Duration;

use common::{Daemon, Host, toml_lit, workspace_bin, write_script};
use sb_daemon::paths::SwitchbayPaths;
use sb_store::{Store, WriteOp};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(10);

fn send_hook(defaults: &Value, event: &str, body: &Value) {
    let command = defaults["hooks"][event][0]["hooks"][0]["command"]
        .as_str()
        .expect("PowerShell hook");
    let mut relay = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", command])
        .env_remove("SWITCHBAY_SESSION_ID")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("execute generated PowerShell command");
    relay
        .stdin
        .take()
        .expect("relay stdin")
        .write_all(body.to_string().as_bytes())
        .expect("hook JSON");
    let output = relay.wait_with_output().expect("relay exit");
    assert!(
        output.status.success(),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"{}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::too_many_lines)]
async fn gemini_vt10_real_cmd_shim_profile_and_powershell_hooks() {
    let temp = tempfile::Builder::new()
        .prefix("sb-gemini [O'Neil]-")
        .tempdir()
        .expect("isolated data dir");
    let scratch = tempfile::tempdir().expect("shim directory");
    let home = temp.path().join("gemini-home");
    std::fs::create_dir_all(home.join(".gemini")).expect("test Gemini settings directory");
    let settings = home.join(".gemini/settings.json");
    let original = b"{\"security\":{\"folderTrust\":{\"enabled\":false},\"auth\":{\"selectedType\":\"oauth-personal\"}}}";
    std::fs::write(&settings, original).expect("test Gemini settings");
    let shim = scratch.path().join("fake-gemini.cmd");
    std::fs::write(
        &shim,
        format!(
            "@echo off\r\n\"{}\" %*\r\n",
            env!("CARGO_BIN_EXE_fake-gemini")
        ),
    )
    .expect("fake Gemini shim");
    let script = write_script(
        scratch.path(),
        "gemini-fixture.json",
        &json!([{"sleep":30000}]),
    );
    let profile = "prf_01JF3Z8Q4W5N6P7R8S9T0V1W2X";
    let paths = SwitchbayPaths::from_data_dir(temp.path().to_owned());
    {
        let store = Store::open(&paths.db_path()).expect("test database");
        store
            .writer()
            .try_send(WriteOp::UpsertProfile {
                profile_id: profile.into(),
                name: "Fake Gemini".into(),
                color: "#123456".into(),
                claude_config_dir: None,
                codex_home: None,
                gemini_cli_home: Some(home.to_string_lossy().into_owned()),
                agy_adc_file: None,
                gemini_share_trust: false,
                env_json: "{}".into(),
                keep_env_json: "[]".into(),
                created_at: 0,
                updated_at: 0,
            })
            .expect("test profile");
        store.writer().flush().await.expect("persist test profile");
    }
    let config = format!(
        "\n[agents.gemini]\npath = {}\n[agents.gemini.env]\nSB_TESTKIT_GEMINI_SCRIPT = {}\n",
        toml_lit(&shim.to_string_lossy()),
        toml_lit(&script.to_string_lossy())
    );
    let daemon = Daemon::start_configured(temp, Host::Inbox, &[], &config);
    std::fs::copy(
        workspace_bin("sb-hook", "switchbay-hook"),
        daemon.bin.join("switchbay-hook.exe"),
    )
    .expect("fake daemon relay");
    let mut ui = daemon.client().await;
    let launched = ui.rpc("session.launch", json!({
        "agent":"gemini","cwd":daemon.work,"profileId":profile,"size":{"cols":100,"rows":30},"initialPrompt":"test prompt"
    })).await;
    let session = &launched["session"];
    let sid = session["sessionId"].as_str().expect("session id");
    let id = session["agentSessionId"].as_str().expect("Gemini UUID");
    assert_eq!(session["agentVersion"], "0.55.1");
    assert_eq!(session["capabilities"]["launchMode"], "cmd");
    assert_eq!(session["capabilities"]["selfChecks"]["SC-G07"], "fallback");
    let runtime = daemon.data_dir().join("run/sessions").join(sid);
    let defaults: Value = serde_json::from_slice(
        &std::fs::read(runtime.join("gemini-system-defaults.json")).expect("per-run defaults"),
    )
    .expect("JSON defaults");
    send_hook(
        &defaults,
        "SessionStart",
        &json!({"session_id":id,"source":"startup","cwd":daemon.work}),
    );
    ui.wait_session(sid, WAIT, |v| v["session"]["state"]["state"] == "idle")
        .await;
    send_hook(
        &defaults,
        "BeforeAgent",
        &json!({"session_id":id,"prompt":"test"}),
    );
    ui.wait_session(sid, WAIT, |v| v["session"]["state"]["state"] == "working")
        .await;
    send_hook(
        &defaults,
        "Notification",
        &json!({"session_id":id,"notification_type":"ToolPermission","message":"Approve test tool"}),
    );
    ui.wait_session(sid, WAIT, |v| {
        v["session"]["state"]["needsYouKind"] == "permission"
    })
    .await;
    send_hook(
        &defaults,
        "AfterAgent",
        &json!({"session_id":id,"prompt_response":"done"}),
    );
    ui.wait_session(sid, WAIT, |v| v["session"]["state"]["state"] == "done")
        .await;
    assert_eq!(std::fs::read(&settings).expect("original config"), original);
    assert_eq!(
        std::fs::read_dir(home.join(".gemini"))
            .expect("isolated config contents")
            .count(),
        1
    );
    ui.rpc("session.kill", json!({"sessionId":sid})).await;
    ui.wait_session(sid, WAIT, |v| v["session"]["live"] == false)
        .await;
    ui.expect_code(
        "session.resume",
        json!({
            "sessionId":sid,"profileId":"prf_default","size":{"cols":100,"rows":30}
        }),
        -32602,
        "InvalidParams",
    )
    .await;
    ui.rpc(
        "session.resume",
        json!({"sessionId":sid,"size":{"cols":100,"rows":30}}),
    )
    .await;
    let launch: Value =
        serde_json::from_slice(&std::fs::read(runtime.join("launch.json")).expect("resume launch"))
            .expect("launch metadata");
    let args = launch["commandLine"].as_str().expect("resume command line");
    assert!(args.contains("--resume"));
    assert!(args.contains(id));
    ui.rpc("session.kill", json!({"sessionId":sid})).await;
}
