#![cfg(windows)]

mod common;

use std::time::Duration;

use common::{Daemon, Host, toml_lit, write_script};
use sb_daemon::paths::SwitchbayPaths;
use sb_store::{Store, WriteOp};
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::too_many_lines)]
async fn codex_tui_launches_a_real_cmd_shim_and_captures_exit_id() {
    let temp = tempfile::tempdir().expect("test data");
    let home = temp.path().join("codex-home");
    std::fs::create_dir(&home).expect("temp CODEX_HOME");
    let shim = temp.path().join("fake-codex.cmd");
    std::fs::write(
        &shim,
        format!(
            "@echo off\r\n\"{}\" %*\r\n",
            env!("CARGO_BIN_EXE_fake-codex")
        ),
    )
    .expect("fake Codex shim");
    let id = "01935fea-223d-7433-8430-04dbad4c5001";
    let script = write_script(
        temp.path(),
        "codex-fixture.json",
        &json!([
            {"osc7501":{"state":"blocked","kind":"permission","id":"startup/trust","app":"codex"}},
            {"sleep":600},
            {"osc7501":{"state":"working","app":"codex"}},
            {"sleep":600},
            {"osc7501":{"state":"done","app":"codex"}},
            {"print":format!("codex resume {id}\n")},
        ]),
    );
    let argv = temp.path().join("argv.json");
    let profile = "prf_01JF3Z8Q4W5N6P7R8S9T0V1W2X";
    let paths = SwitchbayPaths::from_data_dir(temp.path().to_owned());
    {
        let store = Store::open(&paths.db_path()).expect("test database");
        store
            .writer()
            .try_send(WriteOp::UpsertProfile {
                profile_id: profile.into(),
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
            .expect("test profile");
        store.writer().flush().await.expect("persist test profile");
    }
    let config = format!(
        "\n[agents.codex]\nintegration = \"tui\"\npath = {}\n[agents.codex.env]\nSB_TESTKIT_CODEX_SCRIPT = {}\nSB_TESTKIT_CODEX_ARGV = {}\n",
        toml_lit(&shim.to_string_lossy()),
        toml_lit(&script.to_string_lossy()),
        toml_lit(&argv.to_string_lossy()),
    );
    let daemon = Daemon::start_configured(temp, Host::OpenConsole, &[], &config);
    let mut ui = daemon.client().await;
    let launched = ui.rpc("session.launch", json!({
        "agent":"codex","cwd":daemon.work,"profileId":profile,"size":{"cols":100,"rows":30},"initialPrompt":"existing shim"
    })).await;
    let session = &launched["session"];
    let sid = session["sessionId"].as_str().expect("session id");
    assert_eq!(session["agentVersion"], "0.177.1");
    assert_eq!(session["capabilities"]["codexMode"], "tui");
    assert_eq!(session["capabilities"]["launchMode"], "cmd");
    let finished = ui
        .wait_session(sid, Duration::from_secs(10), |v| {
            v["session"]["live"] == false
        })
        .await;
    assert_eq!(finished["session"]["agentSessionId"], id, "{finished}");
    let history = finished["stateHistory"].as_array().expect("state history");
    for state in ["needsYou", "working", "done"] {
        assert!(
            history
                .iter()
                .any(|c| c["source"] == "osc7501" && c["state"] == state),
            "{history:?}"
        );
    }
    let argv: Vec<String> =
        serde_json::from_slice(&std::fs::read(argv).expect("captured argv")).expect("argv JSON");
    assert_eq!(
        argv,
        [
            "--no-daemon",
            "-c",
            "tui.notification_method=osc9",
            "-c",
            "tui.notification_condition=always",
            "-c",
            "tui.notifications=['approval-requested','plan-mode-prompt','async-question']",
            "-c",
            "approvals_reviewer=user",
            "existing shim",
        ]
    );
    assert!(
        std::fs::read_dir(home)
            .expect("temp Codex home unchanged")
            .next()
            .is_none()
    );
}

/// VT-16: real Codex 0.177.1 in TUI mode showed a startup trust dialog, then later asked
/// for a command approval (OSC 9 and OSC 7501 `blocked`/`permission` in one write). The chip
/// went to needsYou·permission but the inbox got no card: a resolved alert card from the
/// same run suppressed every later one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_tui_command_prompt_after_osc9_raises_an_alert_card() {
    let temp = tempfile::tempdir().expect("test data");
    let shim = temp.path().join("fake-codex.cmd");
    std::fs::write(
        &shim,
        format!(
            "@echo off\r\n\"{}\" %*\r\n",
            env!("CARGO_BIN_EXE_fake-codex")
        ),
    )
    .expect("fake Codex shim");
    let script = write_script(
        temp.path(),
        "codex-prompt.json",
        &json!([
            {"osc7501":{"state":"blocked","kind":"permission","id":"startup/trust","app":"codex"}},
            {"sleep":800},
            {"osc7501":{"state":"idle","app":"codex"}},
            {"sleep":800},
            {"osc7501":{"state":"working","app":"codex"}},
            {"sleep":600},
            {"print":"\u{1b}]9;Approval requested: Set-Content outside-codex.txt\u{7}\u{1b}]7501;state=blocked:kind=permission:app=codex\u{1b}\\"},
            {"sleep":30000},
        ]),
    );
    let config = format!(
        "\n[agents.codex]\nintegration = \"tui\"\npath = {}\n[agents.codex.env]\nSB_TESTKIT_CODEX_SCRIPT = {}\n",
        toml_lit(&shim.to_string_lossy()),
        toml_lit(&script.to_string_lossy()),
    );
    let daemon = Daemon::start_configured(temp, Host::OpenConsole, &[], &config);
    let mut ui = daemon.client().await;
    let launched = ui
        .rpc(
            "session.launch",
            json!({"agent":"codex","cwd":daemon.work,"size":{"cols":100,"rows":30}}),
        )
        .await;
    let sid = launched["session"]["sessionId"]
        .as_str()
        .expect("session id")
        .to_string();
    ui.wait_session(&sid, Duration::from_secs(10), |v| {
        v["session"]["state"]["state"] == "working"
    })
    .await;
    ui.wait_session(&sid, Duration::from_secs(10), |v| {
        v["session"]["state"]["state"] == "needsYou"
            && v["session"]["state"]["needsYouKind"] == "permission"
    })
    .await;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let list = ui.rpc("approval.list", json!({})).await;
        let cards = list["approvals"].as_array().expect("approvals");
        if let Some(card) = cards
            .iter()
            .find(|c| c["sessionId"] == sid.as_str() && c["reason"].is_null())
        {
            assert_eq!(card["channel"], "alert_only", "{card}");
            assert_eq!(card["kind"], "permissions", "{card}");
            assert_eq!(card["options"], json!(["answer_in_pane"]), "{card}");
            break;
        }
        if std::time::Instant::now() >= deadline {
            let hist = ui.rpc("approval.history", json!({})).await;
            let got = ui.rpc("session.get", json!({"sessionId": sid})).await;
            panic!(
                "no alert card for the Codex prompt: {list}\nHIST {hist}\nSTATE {}",
                got["stateHistory"]
            );
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
