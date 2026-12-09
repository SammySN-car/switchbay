use sb_codex_proto::{
    ClientInfo, CommandExecutionApprovalDecision, CommandExecutionApprovalKind,
    CommandExecutionRequestApprovalParams, CommandExecutionRequestApprovalResponse,
    FileChangeApprovalDecision, FileChangeRequestApprovalParams, FileChangeRequestApprovalResponse,
    GetAccountRateLimitsResponse, InitializeCapabilities, InitializeParams, InitializeResponse,
    OutboundRequest, RequestId, ServerRequestResolvedNotification, ThreadActiveFlag,
    ThreadLoadedListResponse, ThreadStatus, ThreadStatusChangedNotification,
    ThreadTokenUsageUpdatedNotification,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

fn schema_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/schema"))
}

fn load_schema(rel: &str) -> Value {
    let path = schema_dir().join(rel);
    let bytes = std::fs::read(&path).expect("read schema json");
    serde_json::from_slice(&bytes).expect("parse schema json")
}

fn assert_required_fields_present(schema_rel: &str, serialized: &Value) {
    let schema = load_schema(schema_rel);
    let required = schema["required"]
        .as_array()
        .expect("schema required array");
    let obj = serialized
        .as_object()
        .expect("serialized value must be json object");
    for field in required {
        let name = field.as_str().expect("field name string");
        assert!(
            obj.contains_key(name),
            "serialized value missing required field `{name}` from {schema_rel}: {serialized}"
        );
    }
}

#[test]
fn pinned_schema_bundle_exists_and_contains_expected_files() {
    let dir = schema_dir();
    assert!(dir.join("codex_app_server_protocol.schemas.json").is_file());
    assert!(
        dir.join("codex_app_server_protocol.v2.schemas.json")
            .is_file()
    );
    assert!(dir.join("v1/InitializeParams.json").is_file());
    assert!(dir.join("v1/InitializeResponse.json").is_file());
    assert!(
        dir.join("CommandExecutionRequestApprovalParams.json")
            .is_file()
    );
    assert!(
        dir.join("CommandExecutionRequestApprovalResponse.json")
            .is_file()
    );
    assert!(dir.join("FileChangeRequestApprovalParams.json").is_file());
    assert!(dir.join("FileChangeRequestApprovalResponse.json").is_file());
    assert!(
        dir.join("v2/ServerRequestResolvedNotification.json")
            .is_file()
    );
    assert!(
        dir.join("v2/ThreadStatusChangedNotification.json")
            .is_file()
    );
    assert!(dir.join("v2/ThreadLoadedListResponse.json").is_file());
    assert!(dir.join("v2/GetAccountRateLimitsResponse.json").is_file());
    assert!(
        dir.join("v2/ThreadTokenUsageUpdatedNotification.json")
            .is_file()
    );
    assert!(dir.join("v2/TurnCompletedNotification.json").is_file());
    assert!(dir.join("v2/ThreadStartedNotification.json").is_file());
}

#[test]
fn typed_messages_match_required_schema_fields_without_jsonrpc_envelope() {
    let init_params = InitializeParams {
        client_info: ClientInfo {
            name: "switchbay".to_string(),
            title: Some("Switchbay".to_string()),
            version: "0.1.0".to_string(),
        },
        capabilities: Some(InitializeCapabilities::switchbay_default()),
    };
    let init_val = serde_json::to_value(&init_params).expect("serialize InitializeParams");
    assert_required_fields_present("v1/InitializeParams.json", &init_val);

    let env_val = serde_json::to_value(OutboundRequest {
        id: RequestId::Int(1),
        method: "initialize",
        params: &init_params,
    })
    .expect("serialize OutboundRequest");
    assert!(env_val.get("jsonrpc").is_none());
    assert_eq!(env_val["id"], 1);

    let init_resp: InitializeResponse = serde_json::from_value(json!({
        "userAgent": "codex-cli 0.174.0",
        "codexHome": "C:\\Users\\test\\.codex",
        "platformFamily": "windows",
        "platformOs": "windows"
    }))
    .expect("deserialize InitializeResponse");
    assert_eq!(init_resp.platform_os, "windows");
    assert_required_fields_present(
        "v1/InitializeResponse.json",
        &serde_json::to_value(&init_resp).expect("reserialize"),
    );

    let cmd_req: CommandExecutionRequestApprovalParams = serde_json::from_value(json!({
        "kind": "command",
        "threadId": "thr_1",
        "turnId": "turn_1",
        "itemId": "call_1",
        "startedAtMs": 1_765_300_000_000_i64,
        "environmentId": null,
        "reason": "Run tests",
        "command": "cargo test",
        "cwd": "C:\\repo",
        "commandActions": []
    }))
    .expect("deserialize CommandExecutionRequestApprovalParams");
    assert_eq!(cmd_req.kind, CommandExecutionApprovalKind::Command);
    assert_required_fields_present(
        "CommandExecutionRequestApprovalParams.json",
        &serde_json::to_value(&cmd_req).expect("reserialize"),
    );

    let cmd_resp = CommandExecutionRequestApprovalResponse {
        decision: CommandExecutionApprovalDecision::Accept,
    };
    assert_required_fields_present(
        "CommandExecutionRequestApprovalResponse.json",
        &serde_json::to_value(cmd_resp).expect("serialize"),
    );

    let fc_req: FileChangeRequestApprovalParams = serde_json::from_value(json!({
        "threadId": "thr_1",
        "turnId": "turn_1",
        "itemId": "fc_1",
        "startedAtMs": 1_765_300_000_123_i64,
        "reason": null,
        "grantRoot": null
    }))
    .expect("deserialize FileChangeRequestApprovalParams");
    assert_required_fields_present(
        "FileChangeRequestApprovalParams.json",
        &serde_json::to_value(&fc_req).expect("reserialize"),
    );

    let fc_resp = FileChangeRequestApprovalResponse {
        decision: FileChangeApprovalDecision::AcceptForSession,
    };
    assert_required_fields_present(
        "FileChangeRequestApprovalResponse.json",
        &serde_json::to_value(fc_resp).expect("serialize"),
    );
}

#[test]
fn notifications_and_rate_limits_match_v2_schemas() {
    let loaded: ThreadLoadedListResponse = serde_json::from_value(json!({
        "data": ["thr_1"],
        "nextCursor": null
    }))
    .expect("deserialize ThreadLoadedListResponse");
    assert_required_fields_present(
        "v2/ThreadLoadedListResponse.json",
        &serde_json::to_value(&loaded).expect("reserialize"),
    );

    let status_schema = load_schema("v2/ThreadStatusChangedNotification.json");
    let flag_enum: BTreeSet<String> = status_schema["definitions"]["ThreadActiveFlag"]["enum"]
        .as_array()
        .expect("ThreadActiveFlag enum")
        .iter()
        .map(|v| v.as_str().expect("str").to_string())
        .collect();
    assert!(flag_enum.contains("waitingOnApproval"));
    assert!(flag_enum.contains("waitingOnUserInput"));

    let note: ThreadStatusChangedNotification = serde_json::from_value(json!({
        "threadId": "thr_1",
        "status": { "type": "active", "activeFlags": ["waitingOnApproval"] }
    }))
    .expect("deserialize ThreadStatusChangedNotification");
    assert_eq!(
        note.status,
        ThreadStatus::Active {
            active_flags: vec![ThreadActiveFlag::WaitingOnApproval]
        }
    );
    assert_required_fields_present(
        "v2/ThreadStatusChangedNotification.json",
        &serde_json::to_value(&note).expect("reserialize"),
    );

    let resolved: ServerRequestResolvedNotification = serde_json::from_value(json!({
        "threadId": "thr_1",
        "requestId": 0
    }))
    .expect("deserialize ServerRequestResolvedNotification");
    assert_eq!(resolved.request_id, RequestId::Int(0));
    assert_required_fields_present(
        "v2/ServerRequestResolvedNotification.json",
        &serde_json::to_value(&resolved).expect("reserialize"),
    );

    let rl: GetAccountRateLimitsResponse = serde_json::from_value(json!({
        "rateLimits": {
            "limitId": "codex",
            "limitName": "Codex",
            "primary": { "usedPercent": 15, "windowDurationMins": 300, "resetsAt": 1_800_000_000_i64 },
            "secondary": null,
            "credits": { "balance": null, "hasCredits": false, "unlimited": false },
            "planType": "plus",
            "rateLimitReachedType": null
        },
        "rateLimitsByLimitId": null
    }))
    .expect("deserialize GetAccountRateLimitsResponse");
    assert_required_fields_present(
        "v2/GetAccountRateLimitsResponse.json",
        &serde_json::to_value(&rl).expect("reserialize"),
    );

    let usage: ThreadTokenUsageUpdatedNotification = serde_json::from_value(json!({
        "threadId": "thr_1",
        "turnId": "turn_1",
        "tokenUsage": {
            "last": {
                "cachedInputTokens": 100,
                "inputTokens": 200,
                "outputTokens": 50,
                "reasoningOutputTokens": 10,
                "totalTokens": 250
            },
            "total": {
                "cachedInputTokens": 100,
                "inputTokens": 200,
                "outputTokens": 50,
                "reasoningOutputTokens": 10,
                "totalTokens": 250
            },
            "modelContextWindow": 200_000
        }
    }))
    .expect("deserialize ThreadTokenUsageUpdatedNotification");
    assert_required_fields_present(
        "v2/ThreadTokenUsageUpdatedNotification.json",
        &serde_json::to_value(&usage).expect("reserialize"),
    );
}
