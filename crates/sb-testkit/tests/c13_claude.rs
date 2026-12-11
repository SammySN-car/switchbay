#![cfg(windows)]

mod common;

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::time::Duration;

use common::{Daemon, Host, toml_lit};
use sb_daemon::paths::SwitchbayPaths;
use sb_store::{Store, WriteOp};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(10);

fn post(endpoint: &str, event: &str, payload: &Value) {
    let (addr, path) = endpoint
        .strip_prefix("http://")
        .expect("test fixture")
        .split_once('/')
        .expect("test fixture");
    let body = payload.to_string();
    let mut socket = TcpStream::connect(addr).expect("loopback hook request");
    socket
        .set_read_timeout(Some(Duration::from_secs(4)))
        .expect("test fixture");
    write!(socket, "POST /{path}/claude/{event} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("loopback hook request");
    let mut result = String::new();
    socket
        .read_to_string(&mut result)
        .expect("loopback hook request");
    assert!(result.starts_with("HTTP/1.1 200"));
    assert!(result.ends_with("\r\n\r\n"));
}

async fn daemon(sideload_disabled: bool) -> (Daemon, std::path::PathBuf, &'static str) {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let config_dir = temp.path().join("claude-config");
    std::fs::create_dir(&config_dir).expect("test fixture");
    let script = temp.path().join("script.json");
    std::fs::write(&script, r#"[{"sleep":30000}]"#).expect("test fixture");
    let profile = "prf_01JF3Z8Q4W5N6P7R8S9T0V1W2X";
    let paths = SwitchbayPaths::from_data_dir(temp.path().to_owned());
    {
        let store = Store::open(&paths.db_path()).expect("test fixture");
        store
            .writer()
            .try_send(WriteOp::UpsertProfile {
                profile_id: profile.into(),
                name: "Fake Claude".into(),
                color: "#123456".into(),
                claude_config_dir: Some(config_dir.to_string_lossy().into_owned()),
                codex_home: None,
                gemini_cli_home: None,
                gemini_share_trust: false,
                env_json: "{}".into(),
                keep_env_json: "[]".into(),
                created_at: 0,
                updated_at: 0,
            })
            .expect("test fixture");
        store.writer().flush().await.expect("persist test profile");
    }
    let mut config = format!(
        "\n[agents.claude]\npath = {}\n[agents.claude.env]\nSB_TESTKIT_CLAUDE_SCRIPT = {}\nSB_TESTKIT_CLAUDE_AGENTS_JSON = {}\n",
        toml_lit(env!("CARGO_BIN_EXE_fake-claude")),
        toml_lit(&script.to_string_lossy()),
        toml_lit(&temp.path().join("agents.json").to_string_lossy()),
    );
    if sideload_disabled {
        config.push_str("SB_TESTKIT_CLAUDE_SIDELOAD_DISABLED = '1'\n");
    }
    let daemon = Daemon::start_configured(temp, Host::Inbox, &[], &config);
    (daemon, config_dir, profile)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_vt08_daemon_hooks_and_native_resume() {
    let (daemon, config_dir, profile) = daemon(false).await;
    let mut ui = daemon.client().await;
    let size = json!({"cols":100,"rows":30});
    let launched = ui
        .rpc(
            "session.launch",
            json!({"agent":"claude", "cwd":daemon.work,"profileId":profile,"size":size}),
        )
        .await;
    let session = &launched["session"];
    let sid = session["sessionId"]
        .as_str()
        .expect("native session identity");
    let id = session["agentSessionId"]
        .as_str()
        .expect("native session identity");
    assert_eq!(session["agentVersion"], "2.1.340");
    let runtime = daemon.data_dir().join("run/sessions").join(sid);
    let cfg: Value =
        serde_json::from_slice(&std::fs::read(runtime.join("hook.json")).expect("runtime file"))
            .expect("runtime file");
    let endpoint = cfg["endpoint"].as_str().expect("hook endpoint");
    let plugin = runtime.join("claude-plugin");
    assert!(plugin.join(".claude-plugin/plugin.json").is_file());
    assert!(plugin.join("hooks/hooks.json").is_file());
    assert!(runtime.join("claude-settings.json").is_file());

    post(
        endpoint,
        "SessionStart",
        &json!({"session_id":id,"source":"startup","cwd":daemon.work}),
    );
    ui.wait_session(sid, WAIT, |v| v["session"]["state"]["state"] == "idle")
        .await;
    post(
        endpoint,
        "UserPromptSubmit",
        &json!({"session_id":id,"prompt":"private"}),
    );
    ui.wait_session(sid, WAIT, |v| v["session"]["state"]["state"] == "working")
        .await;
    post(
        endpoint,
        "PermissionRequest",
        &json!({"session_id":id,"tool_name":"AskUserQuestion"}),
    );
    ui.wait_session(sid, WAIT, |v| {
        v["session"]["state"]["needsYouKind"] == "question"
    })
    .await;
    post(
        endpoint,
        "Stop",
        &json!({"session_id":id,"last_assistant_message":"done"}),
    );
    ui.wait_session(sid, WAIT, |v| v["session"]["state"]["state"] == "done")
        .await;
    ui.rpc("session.kill", json!({"sessionId":sid})).await;
    ui.wait_session(sid, WAIT, |v| v["session"]["live"] == false)
        .await;
    let resumed = ui
        .rpc("session.resume", json!({"sessionId":sid,"size":size}))
        .await;
    assert_eq!(resumed["session"]["agentSessionId"], id);
    let launch: Value =
        serde_json::from_slice(&std::fs::read(runtime.join("launch.json")).expect("runtime file"))
            .expect("runtime file");
    let args = launch["commandLine"]
        .as_str()
        .expect("recorded command line");
    for arg in ["--resume", id, "--settings", "--plugin-dir"] {
        assert!(args.contains(arg));
    }
    assert!(
        std::fs::read_dir(config_dir)
            .expect("temporary config directory")
            .next()
            .is_none()
    );
    ui.rpc("session.kill", json!({"sessionId":sid})).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_vt08_sideload_policy_retries_once() {
    let (daemon, _, profile) = daemon(true).await;
    let mut ui = daemon.client().await;
    let launch = ui.rpc("session.launch", json!({
        "agent":"claude", "cwd":daemon.work,"profileId":profile,"size":{"cols":100,"rows":30}
    })).await;
    let sid = launch["session"]["sessionId"]
        .as_str()
        .expect("native session identity");
    let first = &launch["session"]["currentRunId"];
    let restarted = ui
        .wait_session(sid, WAIT, |v| {
            v["session"]["live"] == true && v["session"]["currentRunId"] != *first
        })
        .await;
    assert_eq!(
        restarted["session"]["agentSessionId"],
        launch["session"]["agentSessionId"]
    );
    assert_eq!(
        restarted["session"]["capabilities"]["selfChecks"]["SC-C03"],
        "fallback"
    );
    let dir = daemon.data_dir().join("run/sessions").join(sid);
    let settings: Value = serde_json::from_slice(
        &std::fs::read(dir.join("claude-settings.json")).expect("runtime file"),
    )
    .expect("runtime file");
    assert!(settings["hooks"]["Stop"].is_array());
    let launch: Value =
        serde_json::from_slice(&std::fs::read(dir.join("launch.json")).expect("runtime file"))
            .expect("runtime file");
    assert!(
        !launch["commandLine"]
            .as_str()
            .expect("test fixture")
            .contains("--plugin-dir")
    );
    ui.rpc("session.kill", json!({"sessionId":sid})).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_vt08_watches_own_registry_then_polls_native_list() {
    let (daemon, config, profile) = daemon(false).await;
    let mut ui = daemon.client().await;
    let sessions = config.join("sessions");
    std::fs::create_dir(&sessions).expect("isolated Claude registry");
    let launch = ui.rpc("session.launch", json!({
        "agent":"claude", "cwd":daemon.work,"profileId":profile,"size":{"cols":100,"rows":30}
    })).await;
    let session = &launch["session"];
    let sid = session["sessionId"].as_str().expect("Switchbay session id");
    let pid = &session["pid"];
    let id = &session["agentSessionId"];
    let path = sessions.join(format!("{pid}.json"));
    std::fs::write(
        &path,
        json!({"pid":pid,"sessionId":id,"status":"busy"}).to_string(),
    )
    .expect("fake registry update");
    ui.wait_session(sid, WAIT, |v| {
        v["session"]["state"]["source"] == "agents_json"
            && v["session"]["state"]["state"] == "working"
    })
    .await;
    std::fs::write(
        daemon.data_dir().join("agents.json"),
        json!([{"pid":pid,"sessionId":id,"status":"waiting","waitingFor":"permission prompt"}])
            .to_string(),
    )
    .expect("fake CLI listing");
    std::fs::write(&path, "{invalid").expect("changed native schema");
    ui.wait_session(sid, WAIT, |v| {
        v["session"]["capabilities"]["selfChecks"]["SC-C06"] == "fallback"
            && v["session"]["state"]["source"] == "agents_json"
            && v["session"]["state"]["needsYouKind"] == "permission"
    })
    .await;
    ui.rpc("session.kill", json!({"sessionId":sid})).await;
}
