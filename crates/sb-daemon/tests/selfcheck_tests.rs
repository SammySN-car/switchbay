//! Runtime self-check diagnostics through the daemon's named-pipe RPC (`C-28`).

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use sb_daemon::paths::SwitchbayPaths;
use sb_ipc::pipe::IpcClient;
use sb_protocol::{ClientKind, DiagCollectResult};
use serde_json::json;

const DIAG_SECRETS: &[&str] = &[
    "fixture-bearer-91a0",
    "fixture-credential-04b0",
    "fixture-kept-env-568a",
    "fixture-prompt-8f1d",
    "fixture-hook-payload-3b9d",
];

fn assert_no_diagnostic_secrets(text: &str) {
    let utf16: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    for secret in DIAG_SECRETS {
        let utf8 = secret.as_bytes();
        let wide: Vec<_> = secret.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(!text.as_bytes().windows(utf8.len()).any(|s| s == utf8));
        assert!(!utf16.windows(wide.len()).any(|s| s == wide));
    }
}

struct DaemonFixture {
    child: Child,
}

impl Drop for DaemonFixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[tokio::test]
async fn diag_collect_includes_every_full_self_check_cache_file() {
    let dir = tempfile::Builder::new()
        .prefix("sb-selfcheck-diag-")
        .tempdir()
        .expect("create diagnostic test directory");
    let paths = SwitchbayPaths::from_data_dir(dir.path().to_path_buf());
    let cache_dir = paths.cache_dir();
    std::fs::create_dir_all(&cache_dir).expect("create capability cache folder");
    let fixture_files = [
        ("host", "passthrough", "osc7501"),
        ("claude", "httpHooksBroken", "sideload_disabled"),
        ("codex", "approvalRouting", "unixSocket"),
        ("gemini", "titleSignal", "sessionId"),
        ("agy", "settingsFlag", "tuiHooks"),
    ].map(|(scope, flag, pending)| {
        let name = format!("{scope}-caps.json");
        let content = format!(
            "{{\n  \"1.0.0\": {{\"{flag}\": false, \"checkedAt\": 1000}},\n  \"2.0.0\": {{\"{flag}\": true, \"{pending}\": null, \"checkedAt\": 2000}}\n}}"
        );
        std::fs::write(cache_dir.join(&name), &content).expect("seed capability cache file");
        (name, content)
    });

    let child = Command::new(env!("CARGO_BIN_EXE_switchbayd"))
        .env("SWITCHBAY_DATA_DIR", &paths.data_dir)
        .stdin(Stdio::null())
        .spawn()
        .expect("start daemon");
    let mut daemon = DaemonFixture { child };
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
fn diag_bundle_redacts_all_sensitive_surfaces_in_both_encodings() {
    let root = tempfile::tempdir().expect("isolated diagnostics");
    let paths = SwitchbayPaths::from_data_dir(root.path().to_owned());
    std::fs::create_dir(paths.cache_dir()).expect("cache");
    std::fs::create_dir(paths.logs_dir()).expect("logs");
    std::fs::write(
        paths.cache_dir().join("codex-caps.json"),
        json!({
            "0.177.1": {"approvalRouting":true, "checkedAt": 0, (DIAG_SECRETS[0]):true},
            (DIAG_SECRETS[1]): {"checkedAt":0},
        })
        .to_string(),
    )
    .expect("cache fixture");
    std::fs::write(
        paths.logs_dir().join("switchbayd.log"),
        format!(
            "{}\n",
            json!({
                "ts":11, "level":"WARN", "target":"sb_daemon::lifecycle",
                "fields":{"pid":314, "error": DIAG_SECRETS[0], "payload": DIAG_SECRETS[4],
                    "reason": DIAG_SECRETS[3], "message":DIAG_SECRETS[1], "token":DIAG_SECRETS[0]},
            })
        ),
    )
    .expect("log fixture");
    let mut config = sb_config::SwitchbayConfig::default();
    config
        .agents
        .claude
        .env
        .insert("KEEP_THIS".into(), DIAG_SECRETS[2].into());
    config.handoff.launch_prompt = DIAG_SECRETS[3].into();
    config.privacy.redact_patterns.push(DIAG_SECRETS[1].into());
    let options = sb_protocol::DiagCollectParams {
        include_logs: true,
        include_config: true,
    };
    let bundle = sb_daemon::diag::collect(&paths, &config, &[], "0.1.0", &options);
    assert!(bundle.text.contains("codex-caps.json"));
    assert!(bundle.text.contains("approvalRouting"));
    assert!(bundle.text.contains("\"pid\":314"));
    assert!(bundle.text.contains("sequential_hold_s"));
    assert_no_diagnostic_secrets(&bundle.text);
    let minimal = sb_daemon::diag::collect(
        &paths,
        &config,
        &[],
        "0.1.0",
        &sb_protocol::DiagCollectParams {
            include_logs: false,
            include_config: false,
        },
    );
    assert!(!minimal.text.contains("\"pid\":314"));
    assert!(!minimal.text.contains("sequential_hold_s"));
}

#[test]
fn sc_h01_sc_h02_host_selection_is_cached_under_the_pinned_openconsole_version() {
    use sb_daemon::selfcheck::{SelfCheckCache, SelfCheckScope, record_host_selection};
    use sb_pty::host::{HostFallbackReason, OPENCONSOLE_VERSION};

    let dir = tempfile::Builder::new()
        .prefix("sb-host-caps-")
        .tempdir()
        .expect("create host capability test directory");
    let mut cache = SelfCheckCache::load(dir.path());
    let inbox =
        sb_pty::HostSelection::inbox(Some(HostFallbackReason::MissingFile("conpty.dll".into())));
    record_host_selection(&mut cache, &inbox, 1000, None).expect("record inbox");
    assert_eq!(
        cache.flag(SelfCheckScope::Host, OPENCONSOLE_VERSION, "openconsole"),
        Some(false)
    );
    let raw = std::fs::read_to_string(SelfCheckCache::file_path(dir.path(), SelfCheckScope::Host))
        .expect("host-caps.json written");
    let parsed: serde_json::Value = serde_json::from_str(&raw).expect("json");
    assert_eq!(parsed[OPENCONSOLE_VERSION]["openconsole"], json!(false));
    assert_eq!(parsed[OPENCONSOLE_VERSION]["checkedAt"], json!(1000));
}
