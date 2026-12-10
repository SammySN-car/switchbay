//! Runtime self-check diagnostics through the daemon's named-pipe RPC (`C-28`).

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sb_daemon::paths::SwitchbayPaths;
use sb_ipc::pipe::IpcClient;
use sb_protocol::{ClientKind, DiagCollectResult};
use serde_json::json;

struct DaemonFixture {
    directory: PathBuf,
    child: Child,
}

impl Drop for DaemonFixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

#[tokio::test]
async fn diag_collect_includes_every_full_self_check_cache_file() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let paths = SwitchbayPaths::from_data_dir(
        std::env::temp_dir().join(format!("sb-selfcheck-diag-{}-{unique}", std::process::id())),
    );
    let cache_dir = paths.cache_dir();
    std::fs::create_dir_all(&cache_dir).expect("create capability cache folder");
    let fixture_files = ["host", "claude", "codex", "gemini", "agy"].map(|scope| {
        let name = format!("{scope}-caps.json");
        let content = format!(
            "{{\n  \"1.0.0\": {{\"{scope}Ok\": false, \"checkedAt\": 1000}},\n  \"2.0.0\": {{\"{scope}Ok\": true, \"pending\": null, \"checkedAt\": 2000}}\n}}"
        );
        std::fs::write(cache_dir.join(&name), &content).expect("seed capability cache file");
        (name, content)
    });

    let child = Command::new(env!("CARGO_BIN_EXE_switchbayd"))
        .env("SWITCHBAY_DATA_DIR", &paths.data_dir)
        .stdin(Stdio::null())
        .spawn()
        .expect("start daemon");
    let mut daemon = DaemonFixture {
        directory: paths.data_dir.clone(),
        child,
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let metadata = loop {
        if let Ok(metadata) = paths.read_daemon_json() {
            break metadata;
        }
        assert!(Instant::now() < deadline, "daemon metadata not published");
        assert!(daemon.child.try_wait().expect("check child").is_none());
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let mut client = IpcClient::connect_with_retry(&metadata.pipe, None, Duration::from_secs(3))
        .await
        .expect("connect to daemon pipe");
    client
        .hello(&metadata.token, ClientKind::Cli)
        .await
        .expect("authenticate to fixture daemon");
    let response = client
        .call_raw(
            "diag.collect",
            json!({ "includeLogs": false, "includeConfig": false }),
        )
        .await
        .expect("collect diagnostics via pipe");
    let DiagCollectResult { text } = serde_json::from_value(response).expect("diagnostics result");
    for (name, content) in fixture_files {
        assert!(text.contains(&name), "missing cache filename {name}");
        if name == "host-caps.json" {
            // The daemon records SC-H01 into host-caps.json at start (16 §1.3, §2), so the file is
            // rewritten: diagnostics must carry the complete file as it is on disk, and the
            // seeded entries must survive that write.
            let on_disk = std::fs::read_to_string(cache_dir.join(&name)).expect("read host caps");
            assert!(text.contains(&on_disk), "incomplete cache file {name}");
            let seeded: serde_json::Value = serde_json::from_str(&content).expect("seed json");
            let actual: serde_json::Value = serde_json::from_str(&on_disk).expect("disk json");
            for version in ["1.0.0", "2.0.0"] {
                assert_eq!(
                    actual[version], seeded[version],
                    "seeded {version} entry lost"
                );
            }
            assert!(
                actual[sb_pty::host::OPENCONSOLE_VERSION]["openconsole"].is_boolean(),
                "SC-H01 result not cached at daemon start: {on_disk}"
            );
        } else {
            assert!(text.contains(&content), "incomplete cache file {name}");
        }
    }

    client
        .call_raw("daemon.shutdown", json!({ "force": true }))
        .await
        .expect("stop daemon");
    drop(client);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(exit) = daemon.child.try_wait().expect("check child") {
            assert!(exit.success(), "daemon exited with {exit}");
            break;
        }
        assert!(Instant::now() < deadline, "daemon did not shut down");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[test]
fn sc_h01_sc_h02_host_selection_is_cached_under_the_pinned_openconsole_version() {
    use sb_daemon::selfcheck::{SelfCheckCache, SelfCheckScope, record_host_selection};
    use sb_pty::host::{HostFallbackReason, OPENCONSOLE_VERSION};

    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sb-host-caps-{}-{unique}", std::process::id()));
    let mut cache = SelfCheckCache::load(&dir);
    let inbox =
        sb_pty::HostSelection::inbox(Some(HostFallbackReason::MissingFile("conpty.dll".into())));
    record_host_selection(&mut cache, &inbox, 1000, None).expect("record inbox");
    assert_eq!(
        cache.flag(SelfCheckScope::Host, OPENCONSOLE_VERSION, "openconsole"),
        Some(false)
    );
    let raw = std::fs::read_to_string(SelfCheckCache::file_path(&dir, SelfCheckScope::Host))
        .expect("host-caps.json written");
    let parsed: serde_json::Value = serde_json::from_str(&raw).expect("json");
    assert_eq!(parsed[OPENCONSOLE_VERSION]["openconsole"], json!(false));
    assert_eq!(parsed[OPENCONSOLE_VERSION]["checkedAt"], json!(1000));
    let _ = std::fs::remove_dir_all(&dir);
}
