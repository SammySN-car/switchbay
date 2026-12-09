//! Integration and lifecycle tests for `switchbayd` (`02 §5`, `C-02`).

#![allow(missing_docs)]

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sb_daemon::lifecycle::{
    EXIT_ALREADY_RUNNING, EXIT_ELEVATED_REFUSED, EXIT_OK, HKCU_RUN_VALUE_NAME, LifecycleError,
    cleanup_old_bin_dirs, run_preflight_checks, sync_login_autostart,
};
use sb_daemon::paths::{DaemonMetadata, SwitchbayPaths};
use sb_ipc::pipe::{IpcClient, IpcError};
use sb_ipc::security::{delete_hkcu_subkey, read_hkcu_run_value};
use sb_protocol::ClientKind;
use serde_json::json;

static DAEMON_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("sb-daemon-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

struct ChildGuard(Option<Child>);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(ref mut ch) = self.0 {
            let _ = ch.kill();
            let _ = ch.wait();
        }
    }
}

fn spawn_daemon(
    data_dir: &std::path::Path,
    extra_env: &[(&str, &str)],
    extra_args: &[&str],
) -> Child {
    let bin = env!("CARGO_BIN_EXE_switchbayd");
    let mut cmd = Command::new(bin);
    cmd.env("SWITCHBAY_DATA_DIR", data_dir)
        .args(extra_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.spawn().expect("spawn switchbayd")
}

fn wait_for_daemon_json(data_dir: &std::path::Path, timeout: Duration) -> DaemonMetadata {
    let paths = SwitchbayPaths::from_data_dir(data_dir.to_path_buf());
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(meta) = paths.read_daemon_json() {
            return meta;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for daemon.json at {}",
            paths.daemon_json_path().display()
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn wait_for_exit(child: &mut Child, timeout: Duration) -> i32 {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().expect("try_wait daemon") {
            return status.code().unwrap_or(-1);
        }
        assert!(
            Instant::now() < deadline,
            "daemon did not exit within {timeout:?}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn elevation_refusal_returns_exit_code_4() {
    let err = run_preflight_checks(Some(true), r"Local\Switchbay.Test.Unused")
        .err()
        .expect("elevated must fail");
    assert!(matches!(err, LifecycleError::Elevated));
    assert_eq!(err.exit_code(), EXIT_ELEVATED_REFUSED);

    let dir = unique_temp_dir("elevated");
    let mut child = spawn_daemon(
        &dir,
        &[("SWITCHBAY_TEST_ELEVATED", "1")],
        &["--test-elevated"],
    );
    let code = wait_for_exit(&mut child, Duration::from_secs(5));
    assert_eq!(code, 4, "elevated switchbayd must exit with code 4");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn single_instance_mutex_rejects_second_daemon_with_exit_code_3() {
    let _guard = DAEMON_LOCK.lock().await;
    let dir1 = unique_temp_dir("mutex-1");
    let dir2 = unique_temp_dir("mutex-2");

    let mut d1_guard = ChildGuard(Some(spawn_daemon(
        &dir1,
        &[("SWITCHBAY_IDLE_EXIT_MS", "5000")],
        &[],
    )));
    let meta = wait_for_daemon_json(&dir1, Duration::from_secs(5));

    // Second instance in same user logon must hit mutex and exit with code 3.
    let mut d2 = spawn_daemon(&dir2, &[], &[]);
    let code2 = wait_for_exit(&mut d2, Duration::from_secs(5));
    assert_eq!(
        code2, EXIT_ALREADY_RUNNING,
        "second switchbayd instance must exit with code 3"
    );

    // Cleanly stop first daemon via IPC shutdown.
    let mut client = IpcClient::connect_with_retry(&meta.pipe, None, Duration::from_secs(3))
        .await
        .expect("connect to daemon 1");
    client
        .hello(&meta.token, ClientKind::Cli)
        .await
        .expect("hello");
    let res = client
        .call_raw("daemon.shutdown", json!({ "force": true }))
        .await
        .expect("shutdown");
    assert_eq!(res["ok"], json!(true));
    drop(client);

    let mut ch1 = d1_guard.0.take().expect("d1");
    assert_eq!(wait_for_exit(&mut ch1, Duration::from_secs(5)), EXIT_OK);

    let _ = std::fs::remove_dir_all(&dir1);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_exit_stops_without_clients_and_stays_alive_while_connected() {
    let _guard = DAEMON_LOCK.lock().await;
    let dir = unique_temp_dir("idle-exit");

    let mut d_guard = ChildGuard(Some(spawn_daemon(
        &dir,
        &[("SWITCHBAY_IDLE_EXIT_MS", "250")],
        &["--started-by", "ui"],
    )));
    let meta = wait_for_daemon_json(&dir, Duration::from_secs(5));

    // Connect before 250 ms and stay connected 450 ms (> idle timeout) -> must stay alive.
    let mut client = IpcClient::connect_with_retry(&meta.pipe, None, Duration::from_secs(3))
        .await
        .expect("connect");
    client
        .hello(&meta.token, ClientKind::Ui)
        .await
        .expect("hello");
    tokio::time::sleep(Duration::from_millis(450)).await;
    let ping = client
        .call_raw("daemon.ping", json!({}))
        .await
        .expect("daemon still alive while client connected");
    assert_eq!(ping["ok"], json!(true));

    // Drop last client; idle timeout 250 ms should cleanly exit code 0 and remove daemon.json.
    drop(client);
    let mut ch = d_guard.0.take().expect("daemon child");
    assert_eq!(wait_for_exit(&mut ch, Duration::from_secs(5)), EXIT_OK);
    assert!(
        !SwitchbayPaths::from_data_dir(dir.clone())
            .daemon_json_path()
            .exists(),
        "daemon.json should be cleaned up on exit"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_refuses_live_sessions_unless_force_true() {
    let _guard = DAEMON_LOCK.lock().await;
    let dir = unique_temp_dir("shutdown-live");

    let mut d_guard = ChildGuard(Some(spawn_daemon(
        &dir,
        &[
            ("SWITCHBAY_IDLE_EXIT_MS", "5000"),
            ("SWITCHBAY_TEST_LIVE_SESSIONS", "1"),
        ],
        &[],
    )));
    let meta = wait_for_daemon_json(&dir, Duration::from_secs(5));

    let mut client = IpcClient::connect_with_retry(&meta.pipe, None, Duration::from_secs(3))
        .await
        .expect("connect");
    client
        .hello(&meta.token, ClientKind::Cli)
        .await
        .expect("hello");

    let err = client
        .call_raw("daemon.shutdown", json!({ "force": false }))
        .await
        .expect_err("must refuse non-forced shutdown with live sessions");
    match err {
        IpcError::Rpc(rpc) => assert_eq!(rpc.code, -32015, "expected SessionsLive -32015"),
        other => panic!("expected Rpc error -32015, got {other:?}"),
    }

    let ok = client
        .call_raw("daemon.shutdown", json!({ "force": true }))
        .await
        .expect("forced shutdown must succeed");
    assert_eq!(ok["ok"], json!(true));
    drop(client);

    let mut ch = d_guard.0.take().expect("daemon child");
    assert_eq!(wait_for_exit(&mut ch, Duration::from_secs(5)), EXIT_OK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hkcu_run_option_writes_and_deletes_isolated_registry_value() {
    let subkey = format!(r"Software\SwitchbayTest\C02-{}", std::process::id());
    let exe = PathBuf::from(r"C:\Users\example\AppData\Local\Switchbay\bin\0.1.0\switchbayd.exe");

    sync_login_autostart(true, &exe, &subkey).expect("write HKCU value");
    let got = read_hkcu_run_value(&subkey, HKCU_RUN_VALUE_NAME).expect("read HKCU value");
    assert_eq!(
        got.as_deref(),
        Some(
            r#""C:\Users\example\AppData\Local\Switchbay\bin\0.1.0\switchbayd.exe" --started-by login"#
        )
    );

    sync_login_autostart(false, &exe, &subkey).expect("delete HKCU value");
    let after = read_hkcu_run_value(&subkey, HKCU_RUN_VALUE_NAME).expect("read after delete");
    assert_eq!(after, None);

    let _ = delete_hkcu_subkey(&subkey);
    let _ = delete_hkcu_subkey(r"Software\SwitchbayTest");
}

#[test]
fn old_bin_dir_cleanup_keeps_current_running_and_three_newest() {
    let dir = unique_temp_dir("bin-cleanup");
    let versions = ["0.0.1", "0.0.2", "0.0.3", "0.0.4", "0.0.5", "0.1.0"];
    for v in &versions {
        std::fs::create_dir_all(dir.join(v)).expect("mkdir version");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Mark 0.0.1 as still running an active process so it MUST NOT be removed.
    let running = vec![(9999_u32, dir.join("0.0.1").join("switchbayd.exe"))];
    let removed = cleanup_old_bin_dirs(&dir, "0.1.0", &running, 3);

    assert!(dir.join("0.1.0").exists(), "current version preserved");
    assert!(dir.join("0.0.1").exists(), "running version preserved");
    assert!(!removed.is_empty(), "oldest unused dirs cleaned up");
    assert!(
        !dir.join("0.0.2").exists(),
        "stale unused 0.0.2 should be deleted"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
