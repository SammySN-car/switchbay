#![cfg(windows)]
//! Antigravity accounts per profile (11 §4.5): a profile with an ADC credentials file runs `agy`
//! with `AGY_ADC_AUTH=true` and `GOOGLE_APPLICATION_CREDENTIALS` pointing at it; any other
//! profile keeps running under the default account. Switchbay stores the path only and never
//! opens the file (the fixture file is a dummy, and a test proves the path rules).

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{Daemon, Host, toml_lit, workspace_bin};
use serde_json::json;

/// One dump per `agy` start: the shim writes its environment.
struct Dump {
    env: std::collections::BTreeMap<String, String>,
}

fn dumps(dir: &Path) -> Vec<Dump> {
    std::fs::read_dir(dir).map_or_else(
        |_| Vec::new(),
        |rd| {
            rd.filter_map(Result::ok)
                .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                .map(|text| {
                    let mut env = std::collections::BTreeMap::new();
                    for line in text.lines() {
                        if let Some((k, v)) = line.split_once('=') {
                            env.insert(k.to_ascii_uppercase(), v.to_owned());
                        }
                    }
                    Dump { env }
                })
                .collect()
        },
    )
}

/// The session starts (not the `login --status` checks), waiting for `count` of them.
fn session_dumps(dir: &Path, count: usize) -> Vec<Dump> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        // One record per session: a launch the daemon retries (for example with different
        // flags) runs the shim again under the same session id.
        let mut seen = std::collections::BTreeSet::new();
        let found: Vec<Dump> = dumps(dir)
            .into_iter()
            .filter(|d| {
                d.env
                    .get("SWITCHBAY_SESSION_ID")
                    .is_some_and(|id| seen.insert(id.clone()))
            })
            .collect();
        if found.len() >= count || Instant::now() > deadline {
            return found;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[allow(clippy::too_many_lines)] // one end-to-end scenario
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_prof_02_adc_profile_gets_its_own_agy_account_and_others_stay_default() {
    let temp = tempfile::Builder::new()
        .prefix("sb-agy-prof-")
        .tempdir()
        .expect("test data");
    let home = temp.path().join("home");
    std::fs::create_dir_all(&home).expect("home");
    let adc = temp.path().join("cloud-adc.json");
    std::fs::write(&adc, "{}").expect("dummy adc fixture");
    let record_dir = temp.path().join("records");
    let shim = temp.path().join("fake-agy.cmd");
    std::fs::write(
        &shim,
        format!(
            "@echo off\r\nif not exist \"{dir}\" mkdir \"{dir}\"\r\nset > \"{dir}\\%SWITCHBAY_SESSION_ID%-%RANDOM%.txt\"\r\n\"{}\" %*\r\n",
            env!("CARGO_BIN_EXE_fake-agy"),
            dir = record_dir.display(),
        ),
    )
    .expect("test cmd shim");
    let config = format!(
        "\n[agents.agy]\npath = {}\n",
        toml_lit(&shim.to_string_lossy()),
    );
    let daemon = Daemon::start_configured_with_env(
        temp,
        Host::Inbox,
        &[],
        &config,
        &[
            ("USERPROFILE", &home),
            ("SWITCHBAY_RECORD_DIR", &record_dir),
        ],
    );
    std::fs::copy(
        workspace_bin("sb-hook", "switchbay-hook"),
        daemon.bin.join("switchbay-hook.exe"),
    )
    .expect("stage the hook relay");
    let mut ui = daemon.client().await;
    let adc_s = adc.to_string_lossy().into_owned();

    // Path rules: absolute local .json file that exists.
    for bad in [
        "relative.json",
        "C:\\no\\such\\file.json",
        &format!("{adc_s}.txt"),
    ] {
        let err = ui
            .rpc_err(
                "profile.create",
                json!({"name":"Bad","agyAdcFile":bad,"createDirs":false}),
            )
            .await;
        assert_eq!(err.code, -32042, "{bad} must be refused");
    }
    let cloud = ui
        .rpc(
            "profile.create",
            json!({"name":"Cloud","agyAdcFile":adc_s,"createDirs":false}),
        )
        .await["profile"]
        .clone();
    assert_eq!(cloud["agyAdcFile"], adc_s.as_str());
    let plain = ui
        .rpc("profile.create", json!({"name":"Plain","createDirs":false}))
        .await["profile"]
        .clone();
    assert!(plain.get("agyAdcFile").is_none());

    let size = json!({"cols":100,"rows":30});
    let on_cloud = ui
        .rpc(
            "session.launch",
            json!({"agent":"agy","cwd":daemon.work,"size":size,"profileId":cloud["profileId"]}),
        )
        .await["session"]
        .clone();
    assert_eq!(on_cloud["profileId"], cloud["profileId"]);
    let on_plain = ui
        .rpc(
            "session.launch",
            json!({"agent":"agy","cwd":daemon.work,"size":size,"profileId":plain["profileId"]}),
        )
        .await["session"]
        .clone();
    assert_eq!(
        on_plain["profileId"], "prf_default",
        "no ADC file: default account"
    );

    let sessions = session_dumps(&record_dir, 2);

    assert_eq!(sessions.len(), 2, "two agy launches");
    let with_adc: Vec<&Dump> = sessions
        .iter()
        .filter(|d| d.env.contains_key("AGY_ADC_AUTH"))
        .collect();
    assert_eq!(with_adc.len(), 1, "only the ADC profile sets AGY_ADC_AUTH");
    assert_eq!(with_adc[0].env["AGY_ADC_AUTH"], "true");
    assert_eq!(with_adc[0].env["GOOGLE_APPLICATION_CREDENTIALS"], adc_s);
    let without = sessions
        .iter()
        .find(|d| !d.env.contains_key("AGY_ADC_AUTH"))
        .expect("default-account launch");
    assert!(!without.env.contains_key("GOOGLE_APPLICATION_CREDENTIALS"));

    // Sign-in status: the ADC profile asks agy itself; the plain profile says it is the default.
    let cloud_status = ui
        .rpc(
            "profile.authStatus",
            json!({"profileId":cloud["profileId"]}),
        )
        .await;
    let agy = cloud_status["statuses"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["agent"] == "agy"))
        .expect("agy status");
    assert_eq!(agy["state"], "signed_in");
    let plain_status = ui
        .rpc(
            "profile.authStatus",
            json!({"profileId":plain["profileId"]}),
        )
        .await;
    let agy = plain_status["statuses"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["agent"] == "agy"))
        .expect("agy status");
    assert_eq!(agy["state"], "unknown");
    assert!(
        agy["note"]
            .as_str()
            .is_some_and(|n| n.contains("default account"))
    );
    assert!(!cloud_status.to_string().contains("SECRET"));

    // An empty string clears the file again.
    let cleared = ui
        .rpc(
            "profile.update",
            json!({"profileId":cloud["profileId"],"agyAdcFile":""}),
        )
        .await["profile"]
        .clone();
    assert!(cleared.get("agyAdcFile").is_none());
}
