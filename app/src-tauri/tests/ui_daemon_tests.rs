//! Integration tests for `switchbay_app_lib::daemon_client` (`U-01`):
//! auto-spawn (`--started-by ui`), PID & exe path mismatch refusal against `daemon.json`,
//! JSON-RPC relay, `sb://notify` event relay, binary terminal channels, and reconnect.

#![allow(missing_docs)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use sb_ipc::frame::Frame;
use sb_ipc::pipe::{ConnectionHandle, NamedPipeServerListener, RpcHandler, ServerConfig};
use sb_ipc::security::{create_dir_user_only, current_user_sid, write_file_user_only};
use sb_protocol::{JsonRpcError, PROTOCOL_VERSION, RpcErrorKind};
use serde_json::{Value, json};
use switchbay_app_lib::daemon_client::{
    DaemonBridge, DaemonMetadataFile, DaemonUiConfig, UiClientError,
};
use tokio::sync::watch;

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sb-u01-{label}-{}-{nanos}", std::process::id()));
    create_dir_user_only(&dir).expect("create user-only dir");
    dir
}

fn write_fake_daemon_json(data_dir: &Path, meta: &DaemonMetadataFile) {
    let run_dir = data_dir.join("run");
    create_dir_user_only(&run_dir).expect("mkdir run");
    let raw = serde_json::to_vec_pretty(meta).expect("json");
    write_file_user_only(&run_dir.join("daemon.json"), &raw).expect("write daemon.json");
}

struct MockDaemonHandler {
    started_by: Vec<String>,
    shutdown_tx: watch::Sender<bool>,
}

impl RpcHandler for MockDaemonHandler {
    fn handle_request(
        &self,
        conn: &ConnectionHandle,
        method: &str,
        params: Value,
    ) -> Result<Value, JsonRpcError> {
        match method {
            "daemon.ping" => Ok(json!({
                "ok": true,
                "pid": std::process::id(),
                "args": self.started_by,
            })),
            "push.test_events" => {
                let stream_id =
                    u32::try_from(params["streamId"].as_u64().unwrap_or(7)).unwrap_or(7);
                conn.send_notification("session.stateChanged", json!({ "sessionId": "ses_ui" }));
                conn.send_term_frame(Frame::TermSnapshot {
                    stream_id,
                    seq: 10,
                    bytes: Bytes::from_static(b"SNAP"),
                });
                conn.send_term_frame(Frame::TermOutput {
                    stream_id,
                    seq: 14,
                    bytes: Bytes::from_static(b"OUT!"),
                });
                Ok(json!({ "sent": true }))
            }
            "daemon.shutdown" => {
                let _ = self.shutdown_tx.send(true);
                Ok(json!({ "ok": true }))
            }
            _ => Err(JsonRpcError {
                code: RpcErrorKind::MethodNotFound.code(),
                message: format!("unknown method `{method}`"),
                data: None,
            }),
        }
    }
}

fn run_fake_daemon_mode() -> ! {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data_dir = PathBuf::from(std::env::var("SWITCHBAY_DATA_DIR").expect("data dir"));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio");
    rt.block_on(async move {
        let sid = current_user_sid().expect("sid");
        let pipe = format!(r"\\.\pipe\switchbay-{sid}");
        let listener = NamedPipeServerListener::bind(&pipe).expect("bind test pipe");
        let token = "A".repeat(43);
        let meta = DaemonMetadataFile {
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            protocol_version: PROTOCOL_VERSION.to_string(),
            pipe: pipe.clone(),
            token: token.clone(),
            started_at: 1_700_000_000_000,
        };
        write_fake_daemon_json(&data_dir, &meta);

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let handler: Arc<dyn RpcHandler> = Arc::new(MockDaemonHandler {
            started_by: args,
            shutdown_tx: shutdown_tx.clone(),
        });
        let cfg = Arc::new(ServerConfig {
            token,
            hello_timeout: sb_ipc::pipe::DEFAULT_HELLO_TIMEOUT,
            daemon_version: env!("CARGO_PKG_VERSION").to_string(),
            features: vec!["u01_test".to_string()],
        });
        let _ = listener.run(cfg, handler, shutdown_rx).await;
    });
    std::process::exit(0);
}

async fn ui_spawns_daemon_when_absent_and_relays_rpc_notify_binary_and_reconnect() {
    let dir = unique_temp_dir("spawn-relay");
    let ver_dir = dir.join("bin").join(env!("CARGO_PKG_VERSION"));
    create_dir_user_only(&ver_dir).expect("mkdir version bin");

    let self_exe = std::env::current_exe().expect("current_exe");
    let staged_daemon = ver_dir.join("switchbayd.exe");
    std::fs::copy(&self_exe, &staged_daemon).expect("copy staged daemon");

    let cfg = DaemonUiConfig {
        data_dir: dir.clone(),
        daemon_exe: None,
        verify_exe_match: true,
        auto_spawn: true,
        spawn_env: vec![("SB_U01_FAKE_DAEMON".to_string(), "1".to_string())],
        subscribe_topics: vec!["sessions".to_string()],
        timeout: Duration::from_secs(6),
    };
    let bridge = DaemonBridge::new(cfg);

    let notifications: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let n_cb = Arc::clone(&notifications);
    bridge
        .set_notification_callback(Arc::new(move |method, _params| {
            n_cb.lock().expect("n lock").push(method.to_string());
        }))
        .await;

    let frames: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let f_cb = Arc::clone(&frames);
    bridge
        .open_term_channel(
            7,
            Arc::new(move |pkt| {
                f_cb.lock().expect("f lock").push(pkt);
            }),
        )
        .await;

    // 1. Auto-spawn daemon when absent, verifying `--started-by ui` + PID/exe verification.
    let ping = bridge
        .rpc("daemon.ping", json!({}))
        .await
        .expect("rpc auto-spawn + ping");
    assert_eq!(ping["ok"], json!(true));
    assert_eq!(ping["args"], json!(["--started-by", "ui"]));
    let first_pid = ping["pid"].as_u64().expect("pid");

    // 2. Notification relay + binary terminal channel delivery.
    let pushed = bridge
        .rpc("push.test_events", json!({ "streamId": 7 }))
        .await
        .expect("push events");
    assert_eq!(pushed["sent"], json!(true));
    tokio::time::sleep(Duration::from_millis(80)).await;

    assert!(
        notifications
            .lock()
            .expect("n lock")
            .iter()
            .any(|m| m == "session.stateChanged"),
        "expected relayed notification"
    );
    let got_frames = frames.lock().expect("f lock").clone();
    assert_eq!(got_frames.len(), 2, "expected snapshot + output packets");
    assert_eq!(got_frames[0][0], 0x13);
    assert_eq!(&got_frames[0][9..], b"SNAP");
    assert_eq!(got_frames[1][0], 0x10);
    assert_eq!(&got_frames[1][9..], b"OUT!");

    // 3. Disconnect & reconnect after daemon restart.
    let _ = bridge
        .rpc("daemon.shutdown", json!({ "force": true }))
        .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let _ = std::fs::remove_file(dir.join("run").join("daemon.json"));
    bridge.disconnect().await;

    let ping2 = bridge
        .rpc("daemon.ping", json!({}))
        .await
        .expect("reconnect spawns daemon 2");
    let second_pid = ping2["pid"].as_u64().expect("pid2");
    assert_ne!(
        first_pid, second_pid,
        "reconnected to freshly spawned daemon"
    );

    let _ = bridge
        .rpc("daemon.shutdown", json!({ "force": true }))
        .await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    let _ = std::fs::remove_dir_all(&dir);
}

async fn ui_refuses_daemon_when_pid_or_exe_path_mismatches_daemon_json() {
    let dir = unique_temp_dir("mismatch");
    let ver_dir = dir.join("bin").join(env!("CARGO_PKG_VERSION"));
    create_dir_user_only(&ver_dir).expect("mkdir version bin");

    let sid = current_user_sid().expect("sid");
    let pipe = format!(r"\\.\pipe\switchbay-{sid}");
    let listener = NamedPipeServerListener::bind(&pipe).expect("bind pipe");
    let token = "B".repeat(43);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let handler: Arc<dyn RpcHandler> = Arc::new(MockDaemonHandler {
        started_by: vec![],
        shutdown_tx: shutdown_tx.clone(),
    });
    let server_cfg = Arc::new(ServerConfig {
        token: token.clone(),
        hello_timeout: sb_ipc::pipe::DEFAULT_HELLO_TIMEOUT,
        daemon_version: env!("CARGO_PKG_VERSION").to_string(),
        features: vec![],
    });
    let server_task = tokio::spawn(listener.run(server_cfg, handler, shutdown_rx));

    // Case A: PID in daemon.json does NOT match actual pipe peer PID -> must REFUSE (`server_pid_mismatch`).
    write_fake_daemon_json(
        &dir,
        &DaemonMetadataFile {
            pid: std::process::id().wrapping_add(777),
            version: env!("CARGO_PKG_VERSION").to_string(),
            protocol_version: PROTOCOL_VERSION.to_string(),
            pipe: pipe.clone(),
            token: token.clone(),
            started_at: 1_700_000_000_000,
        },
    );

    let bridge = DaemonBridge::new(DaemonUiConfig {
        data_dir: dir.clone(),
        daemon_exe: None,
        verify_exe_match: false,
        auto_spawn: false,
        ..DaemonUiConfig::default()
    });
    let err_pid = bridge
        .ensure_connected()
        .await
        .expect_err("must refuse mismatched PID");
    assert!(
        matches!(err_pid, UiClientError::IdentityMismatch(ref m) if m.contains("server_pid_mismatch")),
        "expected IdentityMismatch(server_pid_mismatch), got {err_pid:?}"
    );

    // Case B: PID matches, and `<data>\bin\<ver>\switchbayd.exe` exists on disk,
    // but pipe peer executable is `current_exe()` outside `<data>\bin\` -> must REFUSE!
    let staged_exe = ver_dir.join("switchbayd.exe");
    std::fs::copy(std::env::current_exe().expect("current_exe"), &staged_exe).expect("stage exe");
    write_fake_daemon_json(
        &dir,
        &DaemonMetadataFile {
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            protocol_version: PROTOCOL_VERSION.to_string(),
            pipe,
            token,
            started_at: 1_700_000_000_000,
        },
    );
    let bridge_exe = DaemonBridge::new(DaemonUiConfig {
        data_dir: dir.clone(),
        daemon_exe: None,
        verify_exe_match: true,
        auto_spawn: false,
        ..DaemonUiConfig::default()
    });
    let err_exe = bridge_exe
        .ensure_connected()
        .await
        .expect_err("must refuse server exe outside `<data>\\bin\\`");
    assert!(
        matches!(err_exe, UiClientError::IdentityMismatch(ref m) if m.contains("squatter_outside_bin_dir") || m.contains("server_exe_mismatch")),
        "expected exe mismatch IdentityMismatch, got {err_exe:?}"
    );

    let _ = shutdown_tx.send(true);
    let _ = server_task.await;
    let _ = std::fs::remove_dir_all(&dir);
}

fn main() {
    if std::env::var_os("SB_U01_FAKE_DAEMON").is_some() {
        run_fake_daemon_mode();
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        println!("running U-01 test 1/2: ui_spawns_daemon_when_absent_and_relays_rpc_notify_binary_and_reconnect");
        ui_spawns_daemon_when_absent_and_relays_rpc_notify_binary_and_reconnect().await;
        println!("test ui_spawns_daemon_when_absent_and_relays_rpc_notify_binary_and_reconnect ... ok");

        println!("running U-01 test 2/2: ui_refuses_daemon_when_pid_or_exe_path_mismatches_daemon_json");
        ui_refuses_daemon_when_pid_or_exe_path_mismatches_daemon_json().await;
        println!("test ui_refuses_daemon_when_pid_or_exe_path_mismatches_daemon_json ... ok");
    });

    println!("test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out");
}
