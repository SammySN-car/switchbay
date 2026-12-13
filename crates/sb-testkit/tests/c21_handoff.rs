#![cfg(windows)]

mod common;

use std::path::Path;
use std::time::Duration;

use common::{Daemon, Host, Preset, fake_agent, launch_params, toml_lit, workspace_bin};
use sb_daemon::paths::SwitchbayPaths;
use serde_json::json;

const WAIT: Duration = Duration::from_secs(8);
const PROMPT: &str = "switchbay synthetic handoff prompt 59415";

fn cmd_shim(path: &Path, binary: &Path, recorded: &Path) {
    std::fs::write(path, format!(
        "@echo off\r\nif not \"%~1\"==\"--version\" if not \"%~1\"==\"--help\" >\"{}\" echo %*\r\n\"{}\" %*\r\n",
        recorded.display(), binary.display()
    )).expect("fake cmd shim");
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_hof_03_every_adapter_receives_the_prompt_without_storing_it() {
    let temp = tempfile::tempdir().expect("test root");
    let root = temp.path();
    let home = root.join("home");
    std::fs::create_dir(&home).expect("isolated agent config");
    let script = common::write_script(root, "hold.json", &json!([{"sleep": 30_000}]));
    let mut config = String::new();
    let mut targets = Vec::new();
    for (agent, binary) in [
        ("claude", env!("CARGO_BIN_EXE_fake-claude")),
        ("codex", env!("CARGO_BIN_EXE_fake-codex")),
        ("agy", env!("CARGO_BIN_EXE_fake-agy")),
        ("gemini", env!("CARGO_BIN_EXE_fake-gemini")),
    ] {
        use std::fmt::Write as _;
        let shim = root.join(format!("fixture-{agent}.cmd"));
        let recorded = root.join(format!("{agent}-argv.txt"));
        cmd_shim(&shim, Path::new(binary), &recorded);
        writeln!(
            config,
            "\n[agents.{agent}]\npath = {}",
            toml_lit(&shim.to_string_lossy())
        )
        .expect("append fixture config");
        if agent == "codex" {
            config.push_str("integration = 'tui'\n");
        }
        targets.push((agent, recorded));
    }
    let generic = root.join("fixture-generic.cmd");
    let generic_record = root.join("generic-argv.txt");
    cmd_shim(&generic, &fake_agent(), &generic_record);
    targets.push(("generic", generic_record));
    let presets = [
        Preset {
            id: "source",
            command: "fake-agent",
            args: &["same"],
            resume_args: &[],
            initial_prompt_args: &[],
        },
        Preset {
            id: "target",
            command: generic.to_str().expect("target shim"),
            args: &["argv"],
            resume_args: &[],
            initial_prompt_args: &["{prompt}"],
        },
    ];
    let daemon = Daemon::start_configured_with_env(
        temp,
        Host::Inbox,
        &presets,
        &config,
        &[
            ("USERPROFILE", &home),
            ("CLAUDE_CONFIG_DIR", &home),
            ("CODEX_HOME", &home),
            ("GEMINI_CLI_HOME", &home),
            ("SWITCHBAY_FAKE_SCRIPT", &script),
        ],
    );
    std::fs::copy(
        workspace_bin("sb-hook", "switchbay-hook"),
        daemon.bin.join("switchbay-hook.exe"),
    )
    .expect("stage relay executable");
    let mut ui = daemon.client().await;
    let source = ui
        .rpc("session.launch", launch_params("source", &daemon.work))
        .await;
    let sid = source["session"]["sessionId"].as_str().expect("source id");
    for (agent, recorded) in targets {
        let mut params = json!({"sourceSessionId":sid,"targetAgent":agent,"reason":"manual"});
        if agent == "generic" {
            params["targetPresetId"] = json!("target");
        }
        let prepared = ui.rpc("handoff.prepare", params).await;
        let h = &prepared["handoff"];
        let id = h["handoffId"].as_str().expect("handoff id");
        let folder = Path::new(h["packageDir"].as_str().expect("package dir"));
        assert!(!folder.exists());
        let changed = ui
            .rpc(
                "handoff.update",
                json!({"handoffId":id,"launchPrompt":PROMPT}),
            )
            .await;
        if agent == "generic" {
            // Launch recollects Git state. Cross a timestamp boundary so the
            // preview comparison also checks that unchanged facts keep their provenance.
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let launched = ui
            .rpc(
                "handoff.launch",
                json!({
                    "handoffId":id,"confirmDirty":true,"size":{"rows":25,"cols":100}
                }),
            )
            .await;
        assert_eq!(launched["targetSession"]["agent"], agent);
        let started = std::time::Instant::now();
        loop {
            if let Ok(args) = std::fs::read_to_string(&recorded)
                && args.trim_end().ends_with(&format!("\"{PROMPT}\""))
            {
                break;
            }
            assert!(started.elapsed() < WAIT, "prompt did not reach {agent}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let get = ui.rpc("handoff.get", json!({"handoffId":id})).await;
        assert_eq!(get["packageMarkdown"], changed["preview"]);
        assert!(
            !std::fs::read_to_string(folder.join("meta.json"))
                .expect("package metadata")
                .contains(PROMPT)
        );
    }
    let rows = ui.rpc("handoff.list", json!({})).await;
    assert_eq!(
        rows["handoffs"].as_array().expect("handoff history").len(),
        5
    );
    let paths = SwitchbayPaths::from_data_dir(daemon.data_dir().to_owned());
    for path in [paths.db_path(), paths.db_path().with_extension("db-wal")]
        .into_iter()
        .chain(
            std::fs::read_dir(daemon.data_dir().join("logs"))
                .expect("logs")
                .map(|entry| entry.expect("log entry").path()),
        )
    {
        if let Ok(bytes) = std::fs::read(&path) {
            // On a leak, show what surrounds it (the prompt is synthetic): a 1-in-25 leak to
            // the WAL was seen once in a full Git Bash run and has not been reproduced.
            let leak = bytes
                .windows(PROMPT.len())
                .position(|data| data == PROMPT.as_bytes());
            assert!(
                leak.is_none(),
                "prompt leaked to {}: {}",
                path.display(),
                leak.map_or_else(String::new, |at| {
                    let context = &bytes[at.saturating_sub(600)..(at + 300).min(bytes.len())];
                    String::from_utf8_lossy(context).replace(char::is_control, ".")
                })
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_hof_cancel_while_launching_stops_the_target_and_keeps_the_source() {
    let temp = tempfile::tempdir().expect("isolated test root");
    let home = temp.path().join("home");
    std::fs::create_dir(&home).expect("isolated CODEX_HOME");
    let shim = temp.path().join("fixture-codex.cmd");
    let script = common::write_script(temp.path(), "hold.json", &json!([{"sleep": 30_000}]));
    std::fs::write(
        &shim,
        format!(
            "@echo off\r\nif \"%~1\"==\"--version\" ping -n 2 127.0.0.1 >nul\r\n\"{}\" %*\r\n",
            env!("CARGO_BIN_EXE_fake-codex")
        ),
    )
    .expect("slow version-probe shim");
    let config = format!(
        "\n[agents.codex]\npath = {}\nintegration = 'tui'\n",
        toml_lit(&shim.to_string_lossy())
    );
    let daemon = Daemon::start_configured_with_env(
        temp,
        Host::Inbox,
        &[Preset {
            id: "source",
            command: "fake-agent",
            args: &["same"],
            resume_args: &[],
            initial_prompt_args: &[],
        }],
        &config,
        &[("CODEX_HOME", &home), ("SWITCHBAY_FAKE_SCRIPT", &script)],
    );
    let mut ui = daemon.client().await;
    let mut observer = daemon.client().await;
    observer
        .rpc("daemon.subscribe", json!({"topics":["handoffs"]}))
        .await;
    let source = ui
        .rpc("session.launch", launch_params("source", &daemon.work))
        .await;
    let source_id = source["session"]["sessionId"].as_str().expect("source id");
    let prepared = ui
        .rpc(
            "handoff.prepare",
            json!({
                "sourceSessionId":source_id,"targetAgent":"codex","reason":"manual"
            }),
        )
        .await;
    let id = prepared["handoff"]["handoffId"]
        .as_str()
        .expect("handoff id");
    let launching = ui.rpc_err(
        "handoff.launch",
        json!({
            "handoffId":id,"size":{"cols":100,"rows":25},"confirmDirty":true
        }),
    );
    let cancel = async {
        let _ = observer
            .notification("handoff.updated", WAIT, |v| {
                v["handoff"]["status"] == "launching"
            })
            .await;
        let result = observer
            .rpc("handoff.cancel", json!({"handoffId":id}))
            .await;
        assert_eq!(result["handoff"]["status"], "cancelled");
    };
    let (reply, ()) = tokio::join!(launching, cancel);
    assert_eq!(reply.code, -32031);
    let sessions = observer.rpc("session.list", json!({})).await;
    let sessions = sessions["sessions"].as_array().expect("session list");
    assert!(
        sessions
            .iter()
            .any(|s| { s["sessionId"] == source_id && s["live"] == true })
    );
    for session in sessions {
        let id = session["sessionId"].as_str().expect("listed id");
        if id != source_id {
            observer
                .wait_session(id, WAIT, |v| v["session"]["live"] == false)
                .await;
        }
    }
}
