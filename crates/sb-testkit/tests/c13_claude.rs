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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn statusline_chains_user_output_and_collects_only_matching_session_quota() {
    use std::process::{Command, Stdio};

    let (daemon, config_dir, profile) = daemon(false).await;
    let settings = config_dir.join("settings.json");
    let original = br#"{"statusLine":{"type":"command","command":"cmd.exe /d /c type statusline.bin","padding":2,"refreshInterval":5}}"#;
    std::fs::write(&settings, original).expect("write fake Claude settings");
    let expected = b"custom status: 42%\r\nsecond line\n";
    std::fs::write(daemon.work.join("statusline.bin"), expected).expect("chain output fixture");
    let relay = daemon
        .data_dir()
        .join("bin")
        .join(env!("CARGO_PKG_VERSION"))
        .join("switchbay-hook.exe");
    std::fs::copy(common::workspace_bin("sb-hook", "switchbay-hook"), &relay)
        .expect("stage the real statusline relay");
    let mut ui = daemon.client().await;
    let launched = ui.rpc("session.launch", json!({"agent":"claude", "cwd":daemon.work,"profileId":profile,"size":{"cols":100,"rows":30}})).await;
    let sid = launched["session"]["sessionId"]
        .as_str()
        .expect("session id");
    let native = launched["session"]["agentSessionId"]
        .as_str()
        .expect("Claude session id");
    let runtime = daemon.data_dir().join("run/sessions").join(sid);
    let injected: Value = serde_json::from_slice(
        &std::fs::read(runtime.join("claude-settings.json")).expect("injected settings"),
    )
    .expect("JSON settings");
    let cfg: Value = serde_json::from_slice(
        &std::fs::read(runtime.join("hook.json")).expect("relay configuration"),
    )
    .expect("JSON config");
    assert_eq!(injected["statusLine"]["padding"], 2);
    assert_eq!(injected["statusLine"]["refreshInterval"], 5);
    assert!(
        injected["statusLine"]["command"]
            .as_str()
            .expect("generated command")
            .contains(" claude statusline --cfg ")
    );
    let endpoint = cfg["endpoint"].as_str().expect("hook endpoint");
    post(
        endpoint,
        "SessionStart",
        &json!({"session_id":native,"source":"startup","cwd":daemon.work}),
    );
    ui.wait_session(sid, WAIT, |v| v["session"]["state"]["state"] == "idle")
        .await;
    let rejected = post_raw(
        endpoint,
        "statusline",
        &json!({"session_id":"e922a821-f1b4-4986-9f4a-404e3bf296d8", "rate_limits":{"five_hour":{"used_percentage":99}}}),
    );
    assert!(rejected.starts_with("HTTP/1.1 403"));
    assert_eq!(ui.rpc("quota.get", json!({})).await["entries"], json!([]));
    ui.rpc("daemon.subscribe", json!({"topics":["quota"]}))
        .await;

    let mut child = Command::new(relay)
        .args(["claude", "statusline", "--cfg"])
        .arg(runtime.join("hook.json"))
        .env("SWITCHBAY_SESSION_ID", sid)
        .env("MSYS2_ARG_CONV_EXCL", "*")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start fake statusline invocation");
    serde_json::to_writer(
        child.stdin.take().expect("relay stdin"),
        &json!({
            "session_id": native, "workspace": {"current_dir": daemon.work},
            "rate_limits": {"five_hour": {"used_percentage":82.5,"resets_at":1_800_000_000_i64}},
            "context_window": {"used_percentage":24.5}, "cost":{"total_cost_usd":0.42},
        }),
    )
    .expect("write payload");
    let output = child.wait_with_output().expect("relay output");
    assert!(output.status.success());
    assert_eq!(output.stdout, expected);
    assert_eq!(
        std::fs::read(settings).expect("original settings"),
        original
    );
    let push = ui.notification("quota.updated", WAIT, |_| true).await;
    let entry = &push["entry"];
    assert_eq!(entry["source"], "claude_statusline");
    assert_eq!(entry["profileId"], profile);
    assert_eq!(
        entry["windows"],
        json!([{"id":"five_hour","usedPercent":82.5,"resetsAt":1_800_000_000_000_i64}])
    );
    assert_eq!(
        entry["sessionCostUsd"],
        json!([{"sessionId":sid,"usd":0.42}])
    );
    assert_eq!(
        ui.rpc("quota.get", json!({})).await["entries"],
        json!([entry])
    );
}

fn post(endpoint: &str, event: &str, payload: &Value) {
    assert_eq!(post_body(endpoint, event, payload).len(), 0);
}

fn post_body(endpoint: &str, event: &str, payload: &Value) -> String {
    let result = post_raw(endpoint, event, payload);
    assert!(result.starts_with("HTTP/1.1 200"));
    result
        .split_once("\r\n\r\n")
        .expect("HTTP headers")
        .1
        .to_owned()
}

fn post_raw(endpoint: &str, event: &str, payload: &Value) -> String {
    let (addr, path) = endpoint
        .strip_prefix("http://")
        .expect("test fixture")
        .split_once('/')
        .expect("test fixture");
    let body = payload.to_string();
    let mut socket = TcpStream::connect(addr).expect("loopback hook request");
    socket
        .set_read_timeout(Some(Duration::from_secs(24)))
        .expect("test fixture");
    write!(socket, "POST /{path}/claude/{event} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("loopback hook request");
    let mut result = String::new();
    socket
        .read_to_string(&mut result)
        .expect("loopback hook request");
    result
}

async fn daemon(sideload_disabled: bool) -> (Daemon, std::path::PathBuf, &'static str) {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let config_dir = temp.path().join("claude-config");
    std::fs::create_dir(&config_dir).expect("test fixture");
    let script = temp.path().join("script.json");
    std::fs::write(&script, r#"[{"sleep":90000}]"#).expect("test fixture");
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
                agy_adc_file: None,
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

struct ApprovalFixture {
    daemon: Daemon,
    launcher: common::Client,
    endpoint: String,
    session: String,
    payload: Value,
}

impl ApprovalFixture {
    #[allow(clippy::similar_names)]
    async fn new() -> Self {
        let (daemon, _, profile) = daemon(false).await;
        let mut launcher = daemon.client().await;
        let launched = launcher
            .rpc(
                "session.launch",
                json!({
                    "agent": "claude", "cwd": daemon.work, "profileId": profile,
                    "size":{"cols":100,"rows":30}
                }),
            )
            .await;
        let session = launched["session"]["sessionId"]
            .as_str()
            .expect("session")
            .to_owned();
        let run = daemon.data_dir().join("run/sessions").join(&session);
        let config: Value = serde_json::from_slice(
            &std::fs::read(run.join("hook.json")).expect("hook configuration"),
        )
        .expect("hook configuration");
        let endpoint = config["endpoint"].as_str().expect("endpoint").to_owned();
        let payload = json!({
            "session_id": launched["session"]["agentSessionId"],
            "tool_name": "Bash", "tool_input": {"command": "echo hello"},
            "permission_suggestions": [{
                "type": "addRules", "behavior":"allow", "destination": "localSettings",
                "rules":[{"toolName":"Bash", "ruleContent":"echo hello"}]
            }]
        });
        Self {
            daemon,
            launcher,
            endpoint,
            session,
            payload,
        }
    }

    async fn subscriber(&self) -> common::Client {
        let mut ui = self.daemon.client().await;
        ui.rpc("daemon.subscribe", json!({"topics":["approvals"]}))
            .await;
        ui
    }

    fn request(&self) -> tokio::task::JoinHandle<String> {
        let endpoint = self.endpoint.clone();
        let payload = self.payload.clone();
        tokio::task::spawn_blocking(move || post_body(&endpoint, "PermissionRequest", &payload))
    }

    async fn card(&mut self) -> Value {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let result = self
                .launcher
                .rpc("approval.list", json!({"sessionId": self.session}))
                .await;
            if let Some(card) = result["approvals"].get(0) {
                return card.clone();
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "permission card did not arrive"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

fn gesture(id: &Value, option: &str) -> Value {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis();
    json!({"approvalId": id, "option": option, "gestureAt": i64::try_from(timestamp).expect("timestamp")})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_apr_02_no_ui_returns_empty_and_audits_native_fallback() {
    let mut fixture = ApprovalFixture::new().await;
    let start = std::time::Instant::now();
    assert_eq!(fixture.request().await.expect("HTTP response").len(), 0);
    assert!(start.elapsed() < Duration::from_millis(50));
    let history = fixture.launcher.rpc("approval.history", json!({})).await;
    assert_eq!(history["approvals"][0]["status"], "timeout_native");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_apr_03_gesture_checked_wire_bodies_and_two_ui_responders() {
    let mut fixture = ApprovalFixture::new().await;
    let mut ui = fixture.subscriber().await;
    let mut second = fixture.subscriber().await;
    let wire = fixture.request();
    let card = fixture.card().await;
    let id = &card["approvalId"];
    let mut stale = gesture(id, "allow_once");
    stale["gestureAt"] = json!(0);
    assert_eq!(ui.rpc_err("approval.respond", stale).await.code, -32602);
    assert_eq!(
        ui.rpc_err(
            "approval.respond",
            json!({"approvalId":id, "option":"allow_once"})
        )
        .await
        .code,
        -32602
    );
    assert_eq!(
        fixture
            .launcher
            .rpc_err("approval.respond", gesture(id, "allow_once"))
            .await
            .code,
        -32001
    );
    assert!(!wire.is_finished());

    let (one, two) = tokio::join!(
        ui.request("approval.respond", gesture(id, "allow_once")),
        second.request("approval.respond", gesture(id, "deny"))
    );
    let body = wire.await.expect("HTTP response");
    let allow = r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}"#;
    let deny = r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny"}}}"#;
    if one.result.is_some() {
        assert_eq!(two.error.expect("duplicate response").code, -32021);
        assert_eq!(body, allow);
    } else {
        assert_eq!(one.error.expect("duplicate response").code, -32021);
        assert!(two.result.is_some());
        assert_eq!(body, deny);
    }

    for (option, message, expected) in [
        (
            "allow_session",
            None,
            r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow","updatedPermissions":[{"behavior":"allow","destination":"session","rules":[{"ruleContent":"echo hello","toolName":"Bash"}],"type":"addRules"}]}}}"#,
        ),
        (
            "deny_with_message",
            Some("Use a different command"),
            r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"Use a different command"}}}"#,
        ),
        (
            "cancel_turn",
            None,
            r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"Cancelled from Switchbay","interrupt":true}}}"#,
        ),
        ("answer_in_pane", None, ""),
    ] {
        let wire = fixture.request();
        let card = fixture.card().await;
        let mut params = gesture(&card["approvalId"], option);
        if let Some(message) = message {
            params["message"] = json!(message);
        }
        ui.rpc("approval.respond", params).await;
        assert_eq!(wire.await.expect("HTTP response"), expected);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_apr_04_timeout_and_focus_emit_no_allow_on_wire() {
    let mut fixture = ApprovalFixture::new().await;
    let mut ui = fixture.subscriber().await;
    let start = std::time::Instant::now();
    let wire = fixture.request();
    let timed_out = fixture.card().await;
    assert_eq!(wire.await.expect("HTTP response").len(), 0);
    assert!(start.elapsed() >= Duration::from_secs(20));
    assert!(start.elapsed() < Duration::from_secs(21));
    assert!(matches!(
        ui.rpc_err(
            "approval.respond",
            gesture(&timed_out["approvalId"], "allow_once")
        )
        .await
        .code,
        -32021 | -32023
    ));

    let wire = fixture.request();
    fixture.card().await;
    ui.rpc("session.markSeen", json!({"sessionId":fixture.session}))
        .await;
    assert_eq!(wire.await.expect("HTTP response").len(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_apr_05_raced_and_disconnected_emit_no_allow_on_wire() {
    let mut fixture = ApprovalFixture::new().await;
    let mut ui = fixture.subscriber().await;
    let wire = fixture.request();
    let raced = fixture.card().await;
    post(&fixture.endpoint, "PostToolUse", &fixture.payload);
    assert_eq!(wire.await.expect("HTTP response").len(), 0);
    assert_eq!(
        ui.rpc_err(
            "approval.respond",
            gesture(&raced["approvalId"], "allow_once")
        )
        .await
        .code,
        -32021
    );

    let wire = fixture.request();
    fixture.card().await;
    drop(ui);
    let response = tokio::time::timeout(Duration::from_secs(3), wire)
        .await
        .expect("last UI disconnect released the hook")
        .expect("HTTP response");
    assert_eq!(response.len(), 0);
}

/// VT-16: `claude --worktree` in a folder Claude has never trusted exits at once with
/// "Workspace trust not yet accepted", and Switchbay only showed `Exited`. The launch is
/// now refused up front with a message that says what to do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_new_worktree_needs_a_trusted_folder() {
    let (daemon, config_dir, profile) = daemon(false).await;
    let mut ui = daemon.client().await;
    let launch = json!({
        "agent":"claude","cwd":daemon.work,"profileId":profile,
        "size":{"cols":100,"rows":30},"worktree":{"mode":"new","name":"vt16-wt"},
    });
    let refused = ui.rpc_err("session.launch", launch.clone()).await;
    assert_eq!(refused.code, -32013, "{refused:?}");
    assert!(
        refused.message.contains("trust"),
        "the message must say the folder needs trust: {}",
        refused.message
    );
    let key = daemon.work.to_string_lossy().into_owned();
    std::fs::write(
        config_dir.join(".claude.json"),
        json!({"projects": {key: {"hasTrustDialogAccepted": true}}}).to_string(),
    )
    .expect("test trust record");
    let launched = ui.rpc("session.launch", launch).await;
    assert!(launched["session"]["sessionId"].is_string(), "{launched}");
}

/// VT-16: an agent that fails at start (for example Claude's "Error creating worktree")
/// showed only `Exited`. The last line on screen is now kept as the exit detail and as a
/// timeline note, which the fleet card shows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn early_exit_keeps_the_last_screen_line() {
    let (daemon, config_dir, profile) = daemon(false).await;
    let script = config_dir.parent().expect("temp root").join("script.json");
    std::fs::write(
        &script,
        r#"[{"print":"Error creating worktree: Workspace trust not yet accepted\r\n"},{"sleep":300},{"exit":1}]"#,
    )
    .expect("failing agent script");
    let mut ui = daemon.client().await;
    let launched = ui
        .rpc(
            "session.launch",
            json!({"agent":"claude","cwd":daemon.work,"profileId":profile,"size":{"cols":100,"rows":30}}),
        )
        .await;
    let sid = launched["session"]["sessionId"]
        .as_str()
        .expect("session id")
        .to_string();
    let ended = ui
        .wait_session(&sid, Duration::from_secs(10), |v| {
            v["session"]["live"] == false
        })
        .await;
    let detail = ended["session"]["exit"]["detail"].as_str().unwrap_or("");
    assert!(
        detail.contains("Workspace trust not yet accepted"),
        "exit detail: {ended}"
    );
    let timeline = ui
        .rpc("session.timeline", json!({"sessionId": sid, "limit": 5}))
        .await;
    assert!(
        timeline["events"]
            .as_array()
            .expect("events")
            .iter()
            .any(|e| e["summary"]
                .as_str()
                .is_some_and(|s| s.contains("Workspace trust not yet accepted"))),
        "{timeline}"
    );
}
