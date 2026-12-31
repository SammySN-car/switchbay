use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::{Config, ExportError, TS};

use crate::{error, notify, rpc, types};

/// Root bundle containing every Switchbay IPC type for JSON Schema and TypeScript generation.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProtocolSchemaBundle {
    pub empty_params: rpc::EmptyParams,
    pub empty_result: rpc::EmptyResult,
    pub rpc_error_kind: error::RpcErrorKind,
    pub json_rpc_error: error::JsonRpcError,
    pub json_rpc_request: rpc::JsonRpcRequest,
    pub json_rpc_response: rpc::JsonRpcResponse,
    pub json_rpc_notification: rpc::JsonRpcNotification,
    pub agent_id: types::AgentId,
    pub source: types::Source,
    pub state_name: types::StateName,
    pub needs_you_kind: types::NeedsYouKind,
    pub error_kind: types::ErrorKind,
    pub state_info: types::StateInfo,
    pub state_claim_record: types::StateClaimRecord,
    pub session_capabilities: types::SessionCapabilities,
    pub worktree_info: types::WorktreeInfo,
    pub session_exit_info: types::SessionExitInfo,
    pub session_summary: types::SessionSummary,
    pub timeline_event: types::TimelineEvent,
    pub approval: types::Approval,
    pub quota_entry: types::QuotaEntry,
    pub handoff: types::Handoff,
    pub profile: types::Profile,
    pub agent_info: types::AgentInfo,
    pub inventory_snapshot: types::InventorySnapshot,
    pub footprint_result: types::FootprintResult,
    pub daemon_hello_params: rpc::DaemonHelloParams,
    pub daemon_hello_result: rpc::DaemonHelloResult,
    pub daemon_info_result: rpc::DaemonInfoResult,
    pub daemon_subscribe_params: rpc::DaemonSubscribeParams,
    pub daemon_subscribe_result: rpc::DaemonSubscribeResult,
    pub daemon_shutdown_params: rpc::DaemonShutdownParams,
    pub daemon_shutdown_result: rpc::DaemonShutdownResult,
    pub agents_list_result: rpc::AgentsListResult,
    pub session_launch_params: rpc::SessionLaunchParams,
    pub session_launch_result: rpc::SessionLaunchResult,
    pub session_resume_params: rpc::SessionResumeParams,
    pub session_list_params: rpc::SessionListParams,
    pub session_list_result: rpc::SessionListResult,
    pub session_get_params: rpc::SessionGetParams,
    pub session_get_result: rpc::SessionGetResult,
    pub session_interrupt_params: rpc::SessionInterruptParams,
    pub session_stop_params: rpc::SessionStopParams,
    pub session_stop_result: rpc::SessionStopResult,
    pub session_kill_params: rpc::SessionKillParams,
    pub session_rename_params: rpc::SessionRenameParams,
    pub session_remove_params: rpc::SessionRemoveParams,
    pub session_mark_seen_params: rpc::SessionMarkSeenParams,
    pub session_mark_seen_result: rpc::SessionMarkSeenResult,
    pub session_send_text_params: rpc::SessionSendTextParams,
    pub session_send_text_result: rpc::SessionSendTextResult,
    pub session_timeline_params: rpc::SessionTimelineParams,
    pub session_timeline_result: rpc::SessionTimelineResult,
    pub term_attach_params: rpc::TermAttachParams,
    pub term_attach_result: rpc::TermAttachResult,
    pub term_detach_params: rpc::TermDetachParams,
    pub term_resize_params: rpc::TermResizeParams,
    pub term_snapshot_text_params: rpc::TermSnapshotTextParams,
    pub term_snapshot_text_result: rpc::TermSnapshotTextResult,
    pub approval_list_params: rpc::ApprovalListParams,
    pub approval_history_params: rpc::ApprovalHistoryParams,
    pub approval_list_result: rpc::ApprovalListResult,
    pub approval_respond_params: rpc::ApprovalRespondParams,
    pub approval_respond_result: rpc::ApprovalRespondResult,
    pub quota_get_result: rpc::QuotaGetResult,
    pub handoff_prepare_params: rpc::HandoffPrepareParams,
    pub handoff_preview_result: rpc::HandoffPreviewResult,
    pub handoff_request_summary_params: rpc::HandoffRequestSummaryParams,
    pub handoff_result: rpc::HandoffResult,
    pub handoff_update_params: rpc::HandoffUpdateParams,
    pub handoff_launch_params: rpc::HandoffLaunchParams,
    pub handoff_launch_result: rpc::HandoffLaunchResult,
    pub handoff_id_params: rpc::HandoffIdParams,
    pub handoff_list_params: rpc::HandoffListParams,
    pub handoff_list_result: rpc::HandoffListResult,
    pub handoff_get_result: rpc::HandoffGetResult,
    pub handoff_chain_params: rpc::HandoffChainParams,
    pub handoff_chain_result: rpc::HandoffChainResult,
    pub handoff_resume_source_params: rpc::HandoffResumeSourceParams,
    pub handoff_resume_source_result: rpc::HandoffResumeSourceResult,
    pub inventory_scan_params: rpc::InventoryScanParams,
    pub inventory_get_params: rpc::InventoryGetParams,
    pub inventory_get_result: rpc::InventoryGetResult,
    pub profile_list_result: rpc::ProfileListResult,
    pub profile_create_params: rpc::ProfileCreateParams,
    pub profile_update_params: rpc::ProfileUpdateParams,
    pub profile_result: rpc::ProfileResult,
    pub profile_delete_params: rpc::ProfileDeleteParams,
    pub profile_auth_status_params: rpc::ProfileAuthStatusParams,
    pub profile_auth_status_result: rpc::ProfileAuthStatusResult,
    pub worktree_list_params: rpc::WorktreeListParams,
    pub worktree_list_result: rpc::WorktreeListResult,
    pub wsl_list_result: rpc::WslListResult,
    pub wsl_inspect_params: rpc::WslInspectParams,
    pub wsl_inspect_result: rpc::WslInspectResult,
    pub footprint_baseline_params: rpc::FootprintBaselineParams,
    pub footprint_check_params: rpc::FootprintCheckParams,
    pub footprint_list_params: rpc::FootprintListParams,
    pub footprint_list_result: rpc::FootprintListResult,
    pub operation_result: rpc::OperationResult,
    pub config_result: rpc::ConfigResult,
    pub config_set_params: rpc::ConfigSetParams,
    pub ui_focus_params: rpc::UiFocusParams,
    pub ui_state_get_params: rpc::UiStateGetParams,
    pub ui_state_get_result: rpc::UiStateGetResult,
    pub ui_state_set_params: rpc::UiStateSetParams,
    pub diag_collect_params: rpc::DiagCollectParams,
    pub diag_collect_result: rpc::DiagCollectResult,
    pub daemon_synced: notify::DaemonSyncedNotification,
    pub daemon_notice: notify::DaemonNoticeNotification,
    pub agents_updated: notify::AgentsUpdatedNotification,
    pub session_event: notify::SessionEventNotification,
    pub session_state_changed: notify::SessionStateChangedNotification,
    pub session_exited: notify::SessionExitedNotification,
    pub session_removed: notify::SessionRemovedNotification,
    pub timeline_appended: notify::TimelineAppendedNotification,
    pub approval_event: notify::ApprovalEventNotification,
    pub quota_updated: notify::QuotaUpdatedNotification,
    pub handoff_updated: notify::HandoffUpdatedNotification,
    pub inventory_updated: notify::InventoryUpdatedNotification,
    pub footprint_completed: notify::FootprintCompletedNotification,
    pub term_snapshot_done: notify::TermSnapshotDoneNotification,
    pub term_closed: notify::TermClosedNotification,
    pub term_title_changed: notify::TermTitleChangedNotification,
}

/// Generates the pretty-printed JSON Schema for [`ProtocolSchemaBundle`].
///
/// # Errors
/// Returns a serialization error if formatting the schema fails.
pub fn generate_json_schema_pretty() -> Result<String, serde_json::Error> {
    let schema = schemars::schema_for!(ProtocolSchemaBundle);
    let mut json = serde_json::to_string_pretty(&schema)?;
    json.push('\n');
    Ok(json)
}

/// Exports all protocol TypeScript declarations and a barrel `index.ts` to `out_dir`.
///
/// # Errors
/// Returns an error if `ts-rs` export or writing `index.ts` fails.
pub fn export_typescript(out_dir: &Path) -> Result<(), ExportError> {
    std::fs::create_dir_all(out_dir)?;
    let cfg = Config::new().with_out_dir(out_dir).with_large_int("number");
    ProtocolSchemaBundle::export_all(&cfg)?;

    let mut modules: Vec<String> = std::fs::read_dir(out_dir)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name != "index.ts"
                && Path::new(&name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("ts"))
            {
                Some(name.trim_end_matches(".ts").to_string())
            } else {
                None
            }
        })
        .collect();
    modules.sort();

    let mut barrel = String::from("// Generated by sb-protocol; do not edit.\n");
    for module in modules {
        barrel.push_str("export type { ");
        barrel.push_str(&module);
        barrel.push_str(" } from \"./");
        barrel.push_str(&module);
        barrel.push_str("\";\n");
    }
    std::fs::write(out_dir.join("index.ts"), barrel)?;
    Ok(())
}
