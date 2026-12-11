//! Reconcile sessions whose process-owning daemon disappeared (FR-108).

use sb_protocol::{SessionExitReason, Source, StateInfo, StateName};
use sb_store::{Store, StoreError, WriteOp};

pub(crate) fn mark_lost(store: &Store, at: i64) -> Result<(), StoreError> {
    mark_exited(store, at, "daemon_lost")
}

pub(crate) fn mark_exited(store: &Store, at: i64, detail: &str) -> Result<(), StoreError> {
    let summary = StateInfo {
        state: StateName::Exited,
        needs_you_kind: None,
        error_kind: None,
        source: Source::Daemon,
        since: at,
        detail: Some(detail.to_owned()),
        seen: true,
        stale: None,
    };
    let state_json = serde_json::to_string(&summary).map_err(std::io::Error::other)?;
    store
        .writer()
        .commit(WriteOp::MarkLiveSessionsExited { at, state_json })
}

pub(super) fn exit_reason(run_reason: Option<&str>, state: &StateInfo) -> SessionExitReason {
    match run_reason {
        Some("exit" | "stopped") => SessionExitReason::Exited,
        Some("killed") => SessionExitReason::Killed,
        Some("launch_failed") => SessionExitReason::LaunchFailed,
        Some("daemon_exit") => match state.detail.as_deref() {
            Some("daemon_lost") => SessionExitReason::DaemonLost,
            Some("os_shutdown") => SessionExitReason::OsShutdown,
            _ => SessionExitReason::Killed,
        },
        _ if state.detail.as_deref() == Some("os_shutdown") => SessionExitReason::OsShutdown,
        _ => SessionExitReason::DaemonLost,
    }
}
