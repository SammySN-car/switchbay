#![cfg(windows)]
//! IT-FP-02 (`11 §6.3`, Z-01): baseline, automatic check after a fake agent's run exits
//! (pass), then a planted Switchbay string in agent config (fail with file and line).
//! All agent config lives in a temp `USERPROFILE`.

mod common;

use std::path::Path;
use std::time::Duration;

use common::{Client, Daemon, Host, Preset, launch_params, write_script};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(20);

async fn baseline(ui: &mut Client) {
    // The startup trigger may still be baselining; retry while the profile is busy.
    let started = std::time::Instant::now();
    loop {
        let response = ui
            .request("footprint.baseline", json!({"profileId":"prf_default"}))
            .await;
        match response.error {
            None => {
                let op = response.result.expect("result")["operationId"].clone();
                ui.notification("footprint.completed", WAIT, |p| {
                    p["operationId"] == op && p["kind"] == "baseline"
                })
                .await;
                return;
            }
            Some(err) if err.code == -32050 && started.elapsed() < WAIT => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Some(err) => panic!("baseline failed: {err:?}"),
        }
    }
}

async fn check(ui: &mut Client) -> Value {
    let op = ui
        .rpc("footprint.check", json!({"profileId":"prf_default"}))
        .await["operationId"]
        .clone();
    ui.notification("footprint.completed", WAIT, |p| p["operationId"] == op)
        .await["result"]
        .clone()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    std::fs::write(path, text).expect("write fixture");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_fp_02_run_exit_passes_and_planted_fingerprint_fails_with_line() {
    let data = tempfile::Builder::new()
        .prefix("sb-footprint-")
        .tempdir()
        .expect("isolated data");
    let home = data.path().join("home");
    let settings = home.join(".claude").join("settings.json");
    write(&settings, "{\n  \"theme\": \"dark\"\n}\n");
    write(&home.join(".claude").join(".credentials.json"), "not read");
    write(&home.join(".codex").join("config.toml"), "model = \"x\"\n");
    let script = write_script(
        data.path(),
        "quick.json",
        &json!([{"print":"FP_DONE"}, {"sleep": 300}, {"exit": 0}]),
    );
    let script_s = script.to_string_lossy().into_owned();
    let presets = [Preset {
        id: "quick",
        command: "fake-agent",
        args: &["--script", &script_s],
        resume_args: &[],
        initial_prompt_args: &[],
    }];
    let daemon = Daemon::start_configured_with_env(
        data,
        Host::Inbox,
        &presets,
        "",
        &[
            ("USERPROFILE", &home),
            ("ProgramData", &home.join("programdata")),
            ("ProgramFiles", &home.join("programfiles")),
        ],
    );
    let mut ui = daemon.client().await;
    ui.rpc("daemon.subscribe", json!({"topics":["footprint"]}))
        .await;
    baseline(&mut ui).await;

    // FR-1004: a run of a session under the profile exits → automatic check, verdict pass.
    ui.rpc("session.launch", launch_params("quick", &daemon.work))
        .await;
    let auto = ui
        .notification("footprint.completed", WAIT, |p| p["kind"] == "check")
        .await;
    let result = &auto["result"];
    assert_eq!(result["verdict"], "pass", "{auto}");
    assert!(result["filesChecked"].as_u64() >= Some(2), "{result}");
    assert_eq!(result["changes"], json!([]));

    // An agent or user edit is reported neutrally and passes.
    write(&settings, "{\n  \"theme\": \"light\"\n}\n");
    let neutral = check(&mut ui).await;
    assert_eq!(neutral["verdict"], "pass", "{neutral}");
    assert_eq!(neutral["changes"][0]["attribution"], "agent_or_user");

    // FR-1003: a planted Switchbay fingerprint fails with the file and line.
    write(
        &settings,
        "{\n  \"theme\": \"light\",\n  \"statusLine\": {\"command\": \"switchbay-hook.exe statusline\"}\n}\n",
    );
    let failed = check(&mut ui).await;
    assert_eq!(failed["verdict"], "fail", "{failed}");
    let change = &failed["changes"][0];
    assert_eq!(change["path"], settings.to_string_lossy().as_ref());
    assert_eq!(change["change"], "modified");
    assert_eq!(change["attribution"], "switchbay");
    assert_eq!(change["fingerprints"][0]["line"], 3);

    // A failed check does not rebaseline: the same file fails again.
    let again = check(&mut ui).await;
    assert_eq!(again["verdict"], "fail");

    let list = ui.rpc("footprint.list", json!({"limit":10})).await;
    let verdicts: Vec<_> = list["results"]
        .as_array()
        .expect("results")
        .iter()
        .map(|r| r["verdict"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(verdicts, ["fail", "fail", "pass", "pass"]);
    // Nothing from the credential file was recorded.
    assert!(!list.to_string().contains(".credentials.json"));

    let err = ui
        .rpc_err("footprint.check", json!({"profileId":"prf_missing"}))
        .await;
    assert_eq!(err.code, -32040);
}
