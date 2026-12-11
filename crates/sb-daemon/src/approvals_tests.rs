use super::*;
use serde_json::json;

#[test]
fn claude_approval_session_rules_are_rewritten_and_keep_only_known_fields() {
    let suggestions = vec![
        json!({"type":"setMode", "mode":"bypassPermissions"}),
        json!({"type":"addRules", "behavior":"allow", "destination":"localSettings",
               "rules":[{"toolName":"mcp__a__b", "ruleContent":"private", "unknown":true}]}),
    ];
    assert!(session_rule("mcp__a__b", &suggestions, Some(0)).is_none());
    assert_eq!(
        session_rule("mcp__a__b", &suggestions, None),
        Some(
            json!({"type":"addRules", "behavior":"allow", "destination":"session",
                    "rules":[{"toolName":"mcp__a__b"}]})
        )
    );
}

#[test]
fn approval_timeout_at_twenty_seconds_has_no_allow_on_wire() {
    let start = Instant::now();
    let (mut request, mut wire) = fixture(start);
    let end = start + Duration::from_secs(20);
    assert_eq!(request.terminal_at(end - Duration::from_nanos(1)), None);
    assert_eq!(
        request.terminal_at(end),
        Some(ApprovalStatus::TimeoutNative)
    );
    request.release();
    assert_eq!(wire.try_recv().expect("native response"), Vec::<u8>::new());
}

#[test]
fn approval_native_race_has_no_allow_on_wire() {
    let (mut request, mut wire) = fixture(Instant::now());
    request.release();
    assert_eq!(wire.try_recv().expect("native response"), Vec::<u8>::new());
    assert_eq!(
        request.terminal_at(Instant::now()),
        Some(ApprovalStatus::Withdrawn)
    );
}

#[test]
fn approval_ui_disconnect_has_no_allow_on_wire() {
    let (mut request, mut wire) = fixture(Instant::now());
    request.release();
    assert_eq!(wire.try_recv().expect("native response"), Vec::<u8>::new());
}

#[test]
fn approval_allow_wire_encoder_has_one_gesture_checked_rpc_caller() {
    let broker = include_str!("approvals.rs");
    assert_eq!(broker.matches("decision.behavior = \"allow\"").count(), 1);
    assert_eq!(broker.matches("fn encode_decision(").count(), 1);
    assert_eq!(broker.matches("hold.encode_decision(").count(), 1);
    assert_eq!(broker.matches("queue(CodexDecision {").count(), 1);
    assert_eq!(broker.matches("self.dispatch_authorized(").count(), 1);
    assert_eq!(
        include_str!("session/codex_server.rs")
            .matches(".approval_result(")
            .count(),
        1
    );
    let validated = broker
        .find("contains(&p.gesture_at)")
        .expect("gesture guard");
    let dispatch = broker
        .find("self.dispatch_authorized(")
        .expect("central decision dispatch");
    assert!(validated < dispatch);
    assert_eq!(
        include_str!("session/manager.rs")
            .matches("self.approvals.respond(")
            .count(),
        1
    );
}

fn fixture(start: Instant) -> (Held, oneshot::Receiver<Vec<u8>>) {
    let (tx, rx) = oneshot::channel();
    (
        Held {
            reply: Some(tx),
            deadline: start + Duration::from_secs(20),
            received: start,
            tool_hash: 0,
            suggestions: Vec::new(),
            tool: "Bash".into(),
            sequential: true,
            dialog_last_seen: None,
        },
        rx,
    )
}
