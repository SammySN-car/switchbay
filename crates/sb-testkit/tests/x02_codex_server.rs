#![cfg(windows)]

mod common;

use std::time::Duration;

use common::{Daemon, Host, toml_lit};
use sb_daemon::paths::SwitchbayPaths;
use sb_store::{Store, WriteOp};
use serde_json::{Value, json};

const THREAD: &str = "01bf4e2c-c860-49ef-9eca-406754361cf5";
const PROFILE: &str = "prf_01JF3Z8Q4W5N6P7R8S9T0V1W2X";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_quota_reads_windows_then_applies_notifications_and_tokens() {
    let daemon = fixture(false, false).await;
    let mut ui = daemon.client().await;
    ui.rpc("daemon.subscribe", json!({"topics":["quota"]}))
        .await;
    let launched = ui
        .rpc(
            "session.launch",
            json!({"agent":"codex", "cwd":daemon.work,
        "size":{"cols":100,"rows":30}, "profileId":PROFILE}),
        )
        .await;
    let session = &launched["session"]["sessionId"];
    let initial = ui
        .notification("quota.updated", Duration::from_secs(8), |p| {
            p["entry"]["windows"][0]["usedPercent"].as_f64() == Some(12.0)
        })
        .await;
    assert_eq!(initial["entry"]["planType"], "plus");
    assert_eq!(
        initial["entry"]["windows"][0]["resetsAt"],
        1_800_000_000_000_i64
    );
    let updated = ui
        .notification("quota.updated", Duration::from_secs(8), |p| {
            p["entry"]["windows"][0]["usedPercent"].as_f64() == Some(96.0)
                && p["entry"]["tokens"].is_array()
        })
        .await;
    assert_eq!(updated["entry"]["status"], "limit");
    assert_eq!(updated["entry"]["source"], "codex_app_server");
    assert_eq!(updated["entry"]["profileId"], PROFILE);
    assert_eq!(
        updated["entry"]["tokens"],
        json!([{"sessionId":session,"input":300,"cached":80,"output":123}])
    );
}

/// VT-16b: Codex 0.177 cannot resume (subscribe to) a thread before its first turn ("no rollout
/// found"). Switchbay retried twice at once and gave up, so the session never got quota or
/// inbox approvals. It must subscribe again when the thread's first turn starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_subscribes_again_when_the_first_turn_starts() {
    let daemon = fixture_with(false, false, "SB_TESTKIT_CODEX_ROLLOUT_AFTER_TURN = '1'\n").await;
    let mut ui = daemon.client().await;
    ui.rpc("daemon.subscribe", json!({"topics":["quota"]}))
        .await;
    let launched = ui
        .rpc(
            "session.launch",
            json!({"agent":"codex", "cwd":daemon.work,
        "size":{"cols":100,"rows":30}, "profileId":PROFILE}),
        )
        .await;
    let sid = launched["session"]["sessionId"]
        .as_str()
        .expect("session id")
        .to_owned();
    ui.notification("quota.updated", Duration::from_secs(20), |p| {
        p["entry"]["windows"][0]["usedPercent"].as_f64() == Some(12.0)
    })
    .await;
    // The fake then starts an empty thread whose subscription fails (twice, about 1 s each).
    tokio::time::sleep(Duration::from_secs(6)).await;
    let session = ui.rpc("session.get", json!({"sessionId": sid})).await;
    let caps = &session["session"]["capabilities"];
    assert_eq!(caps["approvals"], "answer", "{session}");
    assert_eq!(caps["selfChecks"]["SC-X05"], "pass", "{session}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn vt09_it_cx_unix_proxy_and_detached_reattach() {
    cycle(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn vt09_it_cx_loopback_auth_and_detached_reattach() {
    cycle(true).await;
}

async fn fixture(ws: bool, approvals: bool) -> Daemon {
    fixture_with(ws, approvals, "").await
}

/// `fixture`, plus extra `[agents.codex.env]` lines; a non-empty `extra` keeps the TUI 30 s.
async fn fixture_with(ws: bool, approvals: bool, extra: &str) -> Daemon {
    let temp = tempfile::Builder::new()
        .prefix("sb-x02-")
        .tempdir()
        .expect("test data");
    let home = temp.path().join("codex-home");
    std::fs::create_dir_all(&home).expect("isolated Codex home");
    let paths = SwitchbayPaths::from_data_dir(temp.path().into());
    if ws {
        std::fs::create_dir_all(paths.cache_dir()).expect("cache directory");
        let build = sb_pty::winenv::windows_build_number().unwrap_or_else(|| "unknown".into());
        let key = format!("unixSocket:{build}");
        std::fs::write(
            paths.cache_dir().join("codex-caps.json"),
            json!({"0.177.1":{(key):false, "checkedAt":0}}).to_string(),
        )
        .expect("cached AF_UNIX failure");
    }
    {
        let store = Store::open(&paths.db_path()).expect("test database");
        let writer = store.writer();
        writer
            .try_send(WriteOp::UpsertProfile {
                profile_id: PROFILE.into(),
                name: "Fake Codex".into(),
                color: "#123456".into(),
                claude_config_dir: None,
                codex_home: Some(home.to_string_lossy().into_owned()),
                gemini_cli_home: None,
                agy_adc_file: None,
                gemini_share_trust: false,
                env_json: "{}".into(),
                keep_env_json: "[]".into(),
                created_at: 0,
                updated_at: 0,
            })
            .expect("fixture profile");
        writer.flush().await.expect("write profile");
        writer.shutdown().await.expect("close fixture store");
    }
    let script = temp.path().join("codex-tui.json");
    std::fs::write(
        &script,
        json!([
            {"osc7501": {"state":"idle", "app":"codex"}},
            {"sleep": if approvals { 45_000 } else if extra.is_empty() { 5000 } else { 30_000 }}
        ])
        .to_string(),
    )
    .expect("fake TUI script");
    let mut config = format!(
        "\n[agents.codex]\npath = {}\n[agents.codex.env]\nSB_TESTKIT_CODEX_APP_SERVER = {}\nSB_TESTKIT_CODEX_SCRIPT = {}\n",
        toml_lit(env!("CARGO_BIN_EXE_fake-codex")),
        toml_lit(env!("CARGO_BIN_EXE_fake-codex-app-server")),
        toml_lit(&script.to_string_lossy()),
    );
    config.push_str("SB_TESTKIT_CODEX_QUOTA_UPDATES = '1'\n");
    config.push_str(extra);
    if approvals {
        use std::fmt::Write as _;
        write!(
            &mut config,
            "SB_TESTKIT_CODEX_APPROVAL_LOG = {}\nSB_TESTKIT_CODEX_NATIVE_RESULT = {}\n",
            toml_lit(&temp.path().join("approval-wire.ndjson").to_string_lossy()),
            toml_lit(&temp.path().join("fake-native-resolved").to_string_lossy()),
        )
        .expect("fixture config");
    }
    Daemon::start_configured(temp, Host::OpenConsole, &[], &config)
}

async fn cycle(ws: bool) {
    let daemon = fixture(ws, false).await;
    let mut ui = daemon.client().await;
    let size = json!({"cols":100,"rows":30});
    let launched = ui
        .rpc(
            "session.launch",
            json!({
                "agent":"codex", "cwd":daemon.work, "size":size, "profileId":PROFILE
            }),
        )
        .await;
    let session = &launched["session"];
    let id = session["sessionId"].as_str().expect("session");
    assert_eq!(session["capabilities"]["codexMode"], "app_server");
    assert_eq!(
        session["capabilities"]["codexTransport"],
        if ws { "ws" } else { "unix" }
    );
    ui.wait_session(id, Duration::from_secs(4), |v| {
        v["session"]["state"]["source"] == "app_server" && v["session"]["agentSessionId"] == THREAD
    })
    .await;
    let first = launch_record(&daemon, id);
    let argv = first["commandLine"].as_str().expect("launch record");
    assert!(argv.contains("--remote"));
    assert!(argv.contains(" -C "));
    assert!(!argv.contains("--no-daemon"));
    ui.wait_session(id, Duration::from_secs(8), |v| {
        v["session"]["exit"]["detail"] == "Detached – running"
    })
    .await;

    let resumed = ui
        .rpc("session.resume", json!({"sessionId":id,"size":size}))
        .await;
    assert_eq!(
        resumed["session"]["capabilities"]["codexMode"],
        "app_server"
    );
    let second = launch_record(&daemon, id);
    let argv2 = second["commandLine"].as_str().expect("reattach record");
    assert_eq!(argv.split(" -C ").next(), argv2.split(" -C ").next());
    assert!(argv2.contains(&format!("resume {THREAD}")));
    ui.rpc("session.kill", json!({"sessionId":id})).await;
}

fn launch_record(daemon: &Daemon, id: &str) -> Value {
    let path = daemon
        .data_dir()
        .join("run/sessions")
        .join(id)
        .join("launch.json");
    serde_json::from_slice(&std::fs::read(path).expect("launch record"))
        .expect("launch record JSON")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_apr_06_codex_unix_approval_and_resolved_elsewhere_no_second_wire_reply() {
    codex_approval_cycle(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_apr_06_codex_ws_approval_and_resolved_elsewhere_no_second_wire_reply() {
    codex_approval_cycle(true).await;
}

#[allow(clippy::too_many_lines)]
async fn codex_approval_cycle(ws: bool) {
    let daemon = fixture(ws, true).await;
    let mut ui = daemon.client().await;
    ui.rpc(
        "daemon.subscribe",
        json!({"topics":["sessions","approvals"]}),
    )
    .await;
    let launched = ui.rpc("session.launch", json!({
        "agent":"codex", "cwd":daemon.work, "size":{"cols":100,"rows":30}, "profileId":PROFILE,
    })).await;
    let session = launched["session"]["sessionId"].as_str().expect("session");
    let end = tokio::time::Instant::now() + Duration::from_secs(4);
    let cards = loop {
        let response = ui.rpc("approval.list", json!({"sessionId":session})).await;
        let all = response["approvals"].as_array().expect("cards");
        let codex: Vec<_> = all
            .iter()
            .filter(|card| card["channel"] == "codex_app_server")
            .cloned()
            .collect();
        if codex.len() == 3 {
            break codex;
        }
        assert!(
            tokio::time::Instant::now() < end,
            "all three answerable cards should arrive"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    };

    let stdin = cards
        .iter()
        .find(|card| card["input"]["kind"] == "writeStdin")
        .expect("stdin card");
    let command = cards
        .iter()
        .find(|card| card["input"]["kind"] == "command")
        .expect("command card");
    let file = cards
        .iter()
        .find(|card| card["kind"] == "file_change")
        .expect("file card");
    assert_eq!(file["input"]["files"], json!(["temp.txt"]));
    assert!(
        !stdin["options"]
            .as_array()
            .expect("options")
            .contains(&json!("allow_session"))
    );

    ui.expect_code(
        "approval.respond",
        gesture(&stdin["approvalId"], "allow_session"),
        -32022,
        "ApprovalOptionUnsupported",
    )
    .await;
    ui.rpc("approval.respond", gesture(&command["approvalId"], "deny"))
        .await;
    ui.rpc(
        "approval.respond",
        gesture(&file["approvalId"], "allow_once"),
    )
    .await;
    std::fs::write(
        daemon.data_dir().join("fake-native-resolved"),
        b"resolved in fake TUI",
    )
    .expect("fake TUI");
    let end = tokio::time::Instant::now() + Duration::from_secs(4);
    loop {
        let response = ui
            .rpc("approval.history", json!({"sessionId":session}))
            .await;
        if response["approvals"]
            .as_array()
            .expect("history")
            .iter()
            .any(|card| {
                card["approvalId"] == stdin["approvalId"] && card["status"] == "answered_in_pane"
            })
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < end,
            "native resolution should close the stdin card"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    ui.expect_code(
        "approval.respond",
        gesture(&stdin["approvalId"], "allow_once"),
        -32021,
        "ApprovalAlreadyResolved",
    )
    .await;
    let audit = daemon.data_dir().join("approval-wire.ndjson");
    let end = tokio::time::Instant::now() + Duration::from_secs(3);
    let wire = loop {
        let contents = std::fs::read_to_string(&audit).unwrap_or_default();
        if contents.lines().count() >= 2 {
            break contents;
        }
        assert!(tokio::time::Instant::now() < end, "two wire responses");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let sent: Vec<Value> = wire
        .lines()
        .map(|line| serde_json::from_str(line).expect("wire log"))
        .collect();
    assert_eq!(
        sent,
        [
            json!({"id":100,"decision":"decline"}),
            json!({"id":101,"decision":"accept"})
        ]
    );
    // VT-16b: the Needs-you chip comes before the app-server request; it must not leave an
    // alert-only twin ("answered in pane") next to each answerable card.
    let history = ui
        .rpc("approval.history", json!({"sessionId":session}))
        .await;
    let twins: Vec<_> = history["approvals"]
        .as_array()
        .expect("history")
        .iter()
        .filter(|card| card["channel"] == "alert_only")
        .collect();
    assert!(twins.is_empty(), "alert-only twins: {twins:?}");
    ui.rpc("session.kill", json!({"sessionId":session})).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_lone_permissions_request_keeps_its_alert_after_the_grace() {
    let daemon = fixture_with(true, false, "SB_TESTKIT_CODEX_PERMISSIONS_ONLY = '1'\n").await;
    let mut ui = daemon.client().await;
    let launched = ui.rpc("session.launch", json!({
        "agent":"codex", "cwd":daemon.work, "size":{"cols":100,"rows":30}, "profileId":PROFILE,
    })).await;
    let session = launched["session"]["sessionId"].as_str().expect("session");
    let started = tokio::time::Instant::now();
    let end = started + Duration::from_secs(10);
    let card = loop {
        let pending = ui.rpc("approval.list", json!({"sessionId":session})).await;
        if let Some(card) = pending["approvals"]
            .as_array()
            .expect("cards")
            .iter()
            .find(|card| card["channel"] == "alert_only")
        {
            break card.clone();
        }
        assert!(
            tokio::time::Instant::now() < end,
            "the permissions prompt must still raise an alert"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(card["kind"], "permissions", "{card}");
    assert_eq!(card["options"], json!(["answer_in_pane"]), "{card}");
    let state = ui.rpc("session.get", json!({"sessionId":session})).await;
    assert_eq!(state["session"]["state"]["state"], "needsYou", "{state}");
    ui.rpc("session.kill", json!({"sessionId":session})).await;
}

fn gesture(id: &Value, option: &str) -> Value {
    let stamped = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis();
    json!({"approvalId":id,"option":option,"gestureAt":i64::try_from(stamped).expect("epoch ms")})
}
