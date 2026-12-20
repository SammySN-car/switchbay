#![cfg(windows)]
//! Gemini CLI dialogs that only show on screen (VT-16 follow-up). In the 2026-12-13 run the
//! folder-trust question showed as `Done · title`, because Gemini's title still said Ready.
//! With API-key sign-in, the daily usage-limit dialog is the only quota signal Gemini gives.

mod common;

use std::time::Duration;

use common::{Client, Daemon, Host, toml_lit, write_script};
use sb_daemon::paths::SwitchbayPaths;
use sb_store::{Store, WriteOp};
use serde_json::json;

const WAIT: Duration = Duration::from_secs(10);

/// Starts a daemon whose Gemini is the testkit fake playing `steps`, on an API-key profile.
async fn launch(steps: &serde_json::Value) -> (Daemon, Client, String, String, tempfile::TempDir) {
    let temp = tempfile::tempdir().expect("isolated data dir");
    let scratch = tempfile::tempdir().expect("shim directory");
    let home = temp.path().join("gemini-home");
    std::fs::create_dir_all(home.join(".gemini")).expect("test Gemini settings directory");
    std::fs::write(
        home.join(".gemini/settings.json"),
        br#"{"security":{"auth":{"selectedType":"gemini-api-key"}}}"#,
    )
    .expect("test Gemini settings");
    let shim = scratch.path().join("fake-gemini.cmd");
    std::fs::write(
        &shim,
        format!(
            "@echo off\r\n\"{}\" %*\r\n",
            env!("CARGO_BIN_EXE_fake-gemini")
        ),
    )
    .expect("fake Gemini shim");
    let script = write_script(scratch.path(), "gemini-screens.json", steps);
    let profile = "prf_01JF3Z8Q4W5N6P7R8S9T0V1W2Y";
    let paths = SwitchbayPaths::from_data_dir(temp.path().to_owned());
    {
        let store = Store::open(&paths.db_path()).expect("test database");
        store
            .writer()
            .try_send(WriteOp::UpsertProfile {
                profile_id: profile.into(),
                name: "Gemini API key".into(),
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
    let daemon = Daemon::start_configured(temp, Host::OpenConsole, &[], &config);
    let mut ui = daemon.client().await;
    let launched = ui
        .rpc(
            "session.launch",
            json!({"agent":"gemini","cwd":daemon.work,"profileId":profile,"size":{"cols":100,"rows":30}}),
        )
        .await;
    let sid = launched["session"]["sessionId"]
        .as_str()
        .expect("session id")
        .to_string();
    (daemon, ui, sid, profile.to_owned(), scratch)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gemini_screen_dialogs_drive_the_chip_and_the_daily_quota() {
    let clear = "\u{1b}[2J\u{1b}[H";
    let steps = json!([
            {"osc0": "\u{2726}  Updating (shop)"},
            {"sleep": 300},
            {"osc0": "\u{25c7}  Ready (shop)"},
            {"print": " \u{256d}\u{2500}\u{2500}\u{256e}\r\n \u{2502} Do you trust the files in this folder? \u{2502}\r\n \u{2502} \u{25cf} 1. Trust folder (shop) \u{2502}\r\n"},
            {"sleep": 4000},
            {"print": format!("{clear}> Type your message\r\n")},
            {"sleep": 4000},
            {"print": format!("{clear}\u{2502} Usage limit reached for gemini-3-flash. \u{2502}\r\n\u{2502} Access resets at 5:30 AM GMT+5:30. \u{2502}\r\n\u{2502} /model to switch models. \u{2502}\r\n")},
            {"sleep": 30000},
    ]);
    let (_daemon, mut ui, sid, profile, _scratch) = launch(&steps).await;
    let profile = profile.as_str();

    // Folder trust: Needs you · permission, not Done, even though the title says Ready.
    let trust = ui
        .wait_session(&sid, WAIT, |v| {
            v["session"]["state"]["state"] == "needsYou"
                && v["session"]["state"]["needsYouKind"] == "permission"
        })
        .await;
    let detail = trust["session"]["state"]["detail"].as_str().unwrap_or("");
    assert!(detail.contains("trust this folder"), "{trust}");
    // It must stay that way past the title's 1.5 s Ready → Done delay.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let still = ui.rpc("session.get", json!({"sessionId": sid})).await;
    assert_eq!(still["session"]["state"]["state"], "needsYou", "{still}");

    // The dialog closes: the chip follows the title again (Ready → Idle).
    ui.wait_session(&sid, WAIT, |v| v["session"]["state"]["state"] == "idle")
        .await;

    // Daily usage limit: Error · rate limit and a full daily quota window.
    let limited = ui
        .wait_session(&sid, WAIT, |v| {
            v["session"]["state"]["state"] == "error"
                && v["session"]["state"]["errorKind"] == "rate_limit"
        })
        .await;
    let detail = limited["session"]["state"]["detail"].as_str().unwrap_or("");
    assert!(detail.contains("gemini-3-flash"), "{limited}");
    let quota = ui.rpc("quota.get", json!({})).await;
    let entry = quota["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .find(|e| e["agent"] == "gemini" && e["profileId"] == profile)
        .unwrap_or_else(|| panic!("no Gemini quota row: {quota}"))
        .clone();
    assert_eq!(entry["source"], "gemini_screen", "{entry}");
    assert_eq!(entry["status"], "limit", "{entry}");
    assert_eq!(entry["windows"][0]["id"], "daily", "{entry}");
    assert_eq!(entry["windows"][0]["usedPercent"].as_f64(), Some(100.0));
    assert_eq!(entry["windows"][0]["windowMinutes"], 1440);
    let resets = entry["windows"][0]["resetsAt"].as_i64().expect("resetsAt");
    let observed = entry["observedAt"].as_i64().expect("observedAt");
    assert!(
        resets > observed && resets - observed <= 86_400_000,
        "reset within a day: {entry}"
    );
}

/// VT-16b: Gemini 0.73 skips Switchbay's per-session system defaults file because the folder
/// is not owned by an administrator. SC-G02 must say so, and handoffs must not count on the
/// `AfterAgent` hook.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gemini_skipped_settings_file_is_named_as_the_hooks_reason() {
    let steps = json!([
        {"print": "\u{26a0}  Security Warning: Skipping system defaults file\r\n   'C:\\x\\gemini-system-defaults.json': Parent directory is insecure\r\n"},
        {"osc0": "\u{25c7}  Ready (shop)"},
        {"sleep": 40000},
    ]);
    let (_daemon, mut ui, sid, _profile, _scratch) = launch(&steps).await;
    ui.rpc("daemon.subscribe", json!({"topics": ["notices"]}))
        .await;
    let notice = ui
        .notification("daemon.notice", Duration::from_secs(30), |p| {
            p["code"] == "gemini_hooks_inactive"
        })
        .await;
    assert!(
        notice["message"]
            .as_str()
            .is_some_and(|m| m.contains("ignores Switchbay's settings file")),
        "{notice}"
    );
    let session = ui.rpc("session.get", json!({"sessionId": sid})).await;
    let caps = &session["session"]["capabilities"];
    assert_eq!(caps["hooks"], "degraded", "{session}");
    assert_eq!(caps["handoffLastMessage"], "none", "{session}");
}
