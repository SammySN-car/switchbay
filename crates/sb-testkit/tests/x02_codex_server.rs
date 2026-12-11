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
async fn vt09_it_cx_unix_proxy_and_detached_reattach() {
    cycle(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn vt09_it_cx_loopback_auth_and_detached_reattach() {
    cycle(true).await;
}

async fn cycle(ws: bool) {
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
            json!({"0.174.0":{(key):false}}).to_string(),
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
            {"sleep": 5000}
        ])
        .to_string(),
    )
    .expect("fake TUI script");
    let config = format!(
        "\n[agents.codex]\npath = {}\n[agents.codex.env]\nSB_TESTKIT_CODEX_APP_SERVER = {}\nSB_TESTKIT_CODEX_SCRIPT = {}\n",
        toml_lit(env!("CARGO_BIN_EXE_fake-codex")),
        toml_lit(env!("CARGO_BIN_EXE_fake-codex-app-server")),
        toml_lit(&script.to_string_lossy()),
    );
    let daemon = Daemon::start_configured(temp, Host::OpenConsole, &[], &config);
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
