use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sb_protocol::{
    AgentInfo, Approval, ApprovalRespondParams, DaemonHelloParams, DaemonHelloResult,
    DaemonInfoResult, DaemonShutdownParams, DaemonSubscribeParams, HandoffPrepareParams,
    JsonRpcError, JsonRpcRequest, QuotaEntry, RpcErrorKind, SessionGetResult, SessionLaunchParams,
    SessionMarkSeenResult, SessionSendTextParams, SessionStateChangedNotification, SessionSummary,
    SessionTimelineResult, TermAttachResult, export_typescript, generate_json_schema_pretty,
};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn read_dir_ts_map(dir: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("read ts dir") {
        let entry = entry.expect("dir entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        if Path::new(&name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ts"))
        {
            let content = std::fs::read_to_string(entry.path())
                .expect("read ts file")
                .replace("\r\n", "\n");
            map.insert(name, content);
        }
    }
    map
}

#[test]
fn protocol_json_schema_matches_golden() {
    let schema_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/protocol.schema.json");
    let committed = std::fs::read_to_string(&schema_path)
        .expect("committed schema/protocol.schema.json must exist")
        .replace("\r\n", "\n");
    let generated = generate_json_schema_pretty()
        .expect("generate schema")
        .replace("\r\n", "\n");
    assert_eq!(
        committed, generated,
        "protocol.schema.json is out of date; run `cargo run -p sb-protocol --bin gen_protocol`"
    );
}

#[test]
fn protocol_typescript_bindings_match_golden() {
    let committed_dir = repo_root().join("app/src/lib/protocol/generated");
    let temp_dir = std::env::temp_dir().join(format!("sb-protocol-ts-test-{}", std::process::id()));
    if temp_dir.exists() {
        std::fs::remove_dir_all(&temp_dir).expect("clean temp ts dir");
    }
    export_typescript(&temp_dir).expect("export typescript");

    let committed = read_dir_ts_map(&committed_dir);
    let generated = read_dir_ts_map(&temp_dir);
    std::fs::remove_dir_all(&temp_dir).ok();

    assert!(
        !generated.is_empty(),
        "must export generated TypeScript files"
    );
    assert_eq!(
        committed.keys().collect::<Vec<_>>(),
        generated.keys().collect::<Vec<_>>(),
        "generated TS file list differs from app/src/lib/protocol/generated/"
    );
    for (name, gen_src) in &generated {
        let com_src = committed.get(name).expect("key checked");
        assert_eq!(
            com_src, gen_src,
            "generated TS file {name} differs; run `cargo run -p sb-protocol --bin gen_protocol`"
        );
    }
}

#[test]
fn doc03_core_examples_round_trip() {
    let hello_request: JsonRpcRequest = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":1,"method":"daemon.hello","params":{"protocolVersion":"1.0","clientName":"Switchbay.exe","clientVersion":"0.1.0","clientKind":"ui","token":"q3V0Yk9xU0R5cWx2bmJ4d0p6Q2tZV0p3dEZZcFRqbVc","pid":14820}}"#,
    )
    .expect("hello req");
    let hello_params: DaemonHelloParams =
        serde_json::from_value(hello_request.params).expect("hello params");
    assert_eq!(hello_params.protocol_version, "1.0");

    let hello_reply: DaemonHelloResult = serde_json::from_str(
        r#"{"protocolVersion":"1.0","daemonVersion":"0.1.0","daemonPid":9932,"startedAt":1765180800000,"features":["codex_app_server","gemini_hooks","claude_http_hooks","agy_title_relay","conpty:openconsole"]}"#,
    )
    .expect("hello result");
    assert_eq!(hello_reply.daemon_pid, 9932);

    let err = JsonRpcError::new(RpcErrorKind::SessionsLive, "3 sessions are live");
    assert_eq!(err.code, -32015);
    assert_eq!(
        err.data
            .as_ref()
            .and_then(|d| d.get("kind"))
            .and_then(|v| v.as_str()),
        Some("SessionsLive")
    );

    let info_res: DaemonInfoResult = serde_json::from_str(
        r#"{"daemonVersion":"0.1.0","protocolVersion":"1.0","pid":9932,"startedAt":1765180800000,"dataDir":"C:\\Users\\maya\\AppData\\Local\\Switchbay","logDir":"C:\\Users\\maya\\AppData\\Local\\Switchbay\\logs","dbPath":"C:\\Users\\maya\\AppData\\Local\\Switchbay\\switchbay.db","liveSessions":3,"clients":1}"#,
    )
    .expect("daemon info");
    assert_eq!(info_res.live_sessions, 3);

    let sub: DaemonSubscribeParams =
        serde_json::from_str(r#"{"topics":["sessions","approvals","quota","handoffs","notices"]}"#)
            .expect("subscribe");
    assert_eq!(sub.topics.len(), 5);

    let shut: DaemonShutdownParams =
        serde_json::from_str(r#"{"force":false,"reason":"upgrade"}"#).expect("shutdown");
    assert!(!shut.force);

    let agents: Vec<AgentInfo> = serde_json::from_str(
        r#"[
          {"agent":"claude","displayName":"Claude Code","path":"C:\\Users\\maya\\.local\\bin\\claude.exe","kind":"exe","version":"2.1.340","minVersion":"2.1.295","supported":"yes","capabilities":{"hooks":"yes","approvals":"yes","allowForSession":"pending_check"},"capabilityText":{"hooks":"Hooks: http (127.0.0.1)"}},
          {"agent":"codex","displayName":"Codex","path":"C:\\Users\\maya\\AppData\\Roaming\\npm\\codex.cmd","kind":"cmd_shim","launch":"node_direct","version":"0.174.0","minVersion":"0.174.0","supported":"yes","capabilities":{"appServer":"yes"},"capabilityText":{"appServer":"Codex mode: app-server (pinned 0.174.0)"}},
          {"agent":"agy","displayName":"Antigravity CLI","path":"C:\\Users\\maya\\.gemini\\bin\\agy.exe","kind":"exe","source":"managed by Antigravity IDE","version":"1.5.9","minVersion":"1.5.9","supported":"yes","capabilities":{"statusCmd":"yes","approvals":"no"},"capabilityText":{"statusCmd":"agy status: title relay"}}
        ]"#,
    )
    .expect("agents");
    assert_eq!(agents.len(), 3);
}

#[test]
fn doc03_session_and_feature_examples_round_trip() {
    let launch: SessionLaunchParams = serde_json::from_str(
        r#"{"agent":"claude","cwd":"C:\\src\\shop","name":"cart fix","profileId":"prf_01JF3Y0000000000000000WORK","worktree":{"mode":"new","name":"cart-fix"},"size":{"cols":120,"rows":34}}"#,
    )
    .expect("launch params");
    assert_eq!(launch.size.cols, 120);

    let summary: SessionSummary = serde_json::from_str(
        r#"{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","name":"cart fix","agent":"claude","agentVersion":"2.1.340","profileId":"prf_01JF3Y0000000000000000WORK","cwd":"C:\\src\\shop","repoRoot":"C:\\src\\shop","branch":"main","worktree":{"path":"C:\\src\\shop\\.claude\\worktrees\\cart-fix","name":"cart-fix","createdBy":"agent_flag","isMain":false},"state":{"state":"starting","source":"process","since":1765181000000,"seen":true},"agentSessionId":"6f1c2b8e-3d0a-4c55-9a1e-2b7c9d4e8f10","currentRunId":"run_01JF3Z8Q50000000000000000A","pid":22112,"createdAt":1765181000000,"lastActivityAt":1765181000000,"resumable":true,"live":true,"pendingApprovals":0,"capabilities":{"statusSources":["hook","agents_json","osc7501","process"],"approvals":"answer","quota":"vendor","resume":true,"handoffLastMessage":"stop_hook","hooks":"pending","osc7501":"not_seen","conptyHost":"openconsole","launchMode":"direct","selfChecks":{"SC-C01":"pass","SC-C08":"pass"}}}"#,
    )
    .expect("session summary");
    assert!(summary.live);

    let get_res: SessionGetResult = serde_json::from_value(serde_json::json!({
        "session": summary,
        "stateHistory": [
            {"state":"working","source":"hook","at":1_765_181_100_000_i64,"accepted":true,"detail":"UserPromptSubmit"},
            {"state":"needsYou","needsYouKind":"permission","source":"hook","at":1_765_181_200_000_i64,"accepted":true,"detail":"Bash: npm install"}
        ]
    }))
    .expect("session.get");
    assert_eq!(get_res.state_history.len(), 2);

    let mark_seen: SessionMarkSeenResult = serde_json::from_str(
        r#"{"state":{"state":"idle","source":"user","since":1765181300000,"seen":true}}"#,
    )
    .expect("markSeen");
    assert!(mark_seen.state.seen);

    let send_text: SessionSendTextParams = serde_json::from_str(
        r#"{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","text":"Write a handoff note…","submit":true}"#,
    )
    .expect("sendText");
    assert!(send_text.submit);

    let timeline: SessionTimelineResult = serde_json::from_str(
        r#"{"events":[{"eventId":981,"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","at":1765181200000,"kind":"approval_requested","source":"hook","summary":"Bash: npm install (apr_01JF3ZC…)"},{"eventId":980,"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","at":1765181100000,"kind":"prompt","source":"hook","summary":"Prompt submitted (412 chars)"}],"hasMore":true}"#,
    )
    .expect("timeline");
    assert!(timeline.has_more);

    let attach: TermAttachResult = serde_json::from_str(
        r#"{"streamId":3,"snapshotSeq":1843221,"outputSeq":1843221,"cols":120,"rows":34,"title":"✳ cart fix"}"#,
    )
    .expect("term.attach");
    assert_eq!(attach.stream_id, 3);

    let approve_req: ApprovalRespondParams = serde_json::from_str(
        r#"{"approvalId":"apr_01JF3ZC4D5E6F7G8H9J0K1M2N3","option":"deny_with_message","message":"Use pnpm, not npm, in this repo.","gestureAt":1765181209800}"#,
    )
    .expect("approval.respond");
    assert_eq!(approve_req.approval_id, "apr_01JF3ZC4D5E6F7G8H9J0K1M2N3");

    let approval: Approval = serde_json::from_str(
        r#"{"approvalId":"apr_01JF3ZC4D5E6F7G8H9J0K1M2N3","sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","agent":"claude","channel":"claude_hook","kind":"command","toolName":"Bash","status":"denied","resolvedBy":"inbox","resolvedAt":1765181210000,"message":"Use pnpm, not npm, in this repo.","options":["allow_once","allow_session","deny","deny_with_message","cancel_turn","answer_in_pane"],"createdAt":1765181200000,"expiresAt":1765181320000}"#,
    )
    .expect("approval");
    assert_eq!(approval.options.len(), 6);

    let quotas: Vec<QuotaEntry> = serde_json::from_str(
        r#"[
         {"agent":"claude","profileId":"prf_01JF3Y0000000000000000WORK","status":"warn","windows":[{"id":"five_hour","usedPercent":83.5,"resetsAt":1765195200000},{"id":"seven_day","usedPercent":41.2,"resetsAt":1765584000000}],"sessionCostUsd":[{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","usd":1.42}],"source":"claude_statusline","observedAt":1765181205000},
         {"agent":"gemini","profileId":"prf_default","status":"unknown","windows":[],"source":"none","unknownReason":"Gemini CLI reports no usage to Switchbay in interactive mode"}
        ]"#,
    )
    .expect("quotas");
    assert_eq!(quotas.len(), 2);

    let hof: HandoffPrepareParams = serde_json::from_str(
        r#"{"sourceSessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","targetAgent":"codex","targetProfileId":"prf_default","reason":"limit_hit"}"#,
    )
    .expect("handoff.prepare");
    assert_eq!(hof.target_profile_id.as_deref(), Some("prf_default"));

    let state_changed: SessionStateChangedNotification = serde_json::from_str(
        r#"{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","state":{"state":"needsYou","needsYouKind":"permission","source":"hook","since":1765181200000,"detail":"Bash: npm install","seen":true},"previous":{"state":"working","source":"hook","since":1765181100000,"seen":true},"claim":{"state":"needsYou","needsYouKind":"permission","source":"hook","at":1765181200000,"accepted":true,"detail":"Bash: npm install"}}"#,
    )
    .expect("stateChanged");
    assert_eq!(state_changed.session_id, "ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X");
}
