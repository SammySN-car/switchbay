//! `--shutdown-daemon [--force]`: what the uninstaller runs before it removes files.

use std::time::Duration;

use sb_ipc::client::{DaemonBridge, DaemonMetadataFile, DaemonUiConfig, UiClientError};
use sb_protocol::{RpcErrorKind, SessionListResult};
use serde_json::json;

/// The uninstaller asks a person whether to stop them (packaging/nsis/uninstall.nsh).
const SESSIONS_LIVE: i32 = 15;

/// Stops the daemon without starting one. 0 once none runs.
pub fn stop_daemon(force: bool) -> i32 {
    let config = DaemonUiConfig {
        auto_spawn: false,
        ..DaemonUiConfig::default()
    };
    let metadata = config.data_dir.join("run").join("daemon.json");
    let Ok(bytes) = std::fs::read(&metadata) else {
        return i32::from(metadata.is_file());
    };
    if let Ok(meta) = serde_json::from_slice::<DaemonMetadataFile>(&bytes)
        && sb_ipc::security::running_process_images()
            .is_ok_and(|running| running.iter().all(|(pid, _)| *pid != meta.pid))
    {
        // A daemon that crashed leaves the file behind.
        return 0;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        return 1;
    };
    runtime.block_on(async {
        let daemon = DaemonBridge::new(config);
        if force && !stop_sessions(&daemon).await {
            return 1;
        }
        let params = json!({ "force": force, "reason": "uninstall" });
        match daemon.rpc("daemon.shutdown", params).await {
            Ok(_) => {}
            Err(UiClientError::Rpc(error)) if error.code == RpcErrorKind::SessionsLive.code() => {
                return SESSIONS_LIVE;
            }
            Err(_) => return 1,
        }
        let gone = async {
            while metadata.exists() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let gone = tokio::time::timeout(Duration::from_secs(15), gone).await;
        i32::from(gone.is_err())
    })
}

/// Gives running agents their usual moment to finish before the daemon goes.
async fn stop_sessions(daemon: &DaemonBridge) -> bool {
    let live = json!({ "filter": { "live": true } });
    let Ok(answer) = daemon.rpc("session.list", live).await else {
        return false;
    };
    let Ok(live) = serde_json::from_value::<SessionListResult>(answer) else {
        return false;
    };
    for session in live.sessions {
        // It may have ended by itself in the meantime.
        let params = json!({ "sessionId": session.session_id });
        let _ = daemon.rpc("session.stop", params).await;
    }
    true
}
