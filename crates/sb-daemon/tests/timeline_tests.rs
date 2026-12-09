//! Integration tests for timeline & provenance persistence (`FR-301`, `03 §6.12`, `C-19`).

#![allow(missing_docs)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use sb_daemon::timeline::{
    NewTimelineEvent, append_timeline_event, get_session_timeline, get_state_history,
    get_state_transitions, persist_state_claim, persist_state_transition,
};
use sb_protocol::{NeedsYouKind, SessionTimelineParams, Source, StateName, TimelineEventKind};
use sb_state::{ClaimInput, StateEngine, StateEvent};
use sb_store::{Store, WriteOp};

fn unique_db_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "sb-timeline-{label}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir temp");
    dir.join("timeline.db")
}

async fn seed_session_and_run(store: &Store, session_id: &str, run_id: &str) {
    store
        .writer()
        .send(WriteOp::UpsertSession {
            session_id: session_id.to_string(),
            name: "timeline test".to_string(),
            agent: "claude".to_string(),
            preset_id: None,
            profile_id: "prf_default".to_string(),
            cwd: r"C:\repo".to_string(),
            repo_root: None,
            worktree_path: None,
            worktree_name: None,
            worktree_created_by_agent: false,
            agent_session_id: None,
            launch_options_json: "{}".to_string(),
            state: "starting".to_string(),
            state_json: "{}".to_string(),
            live: true,
            created_at: 1000,
            updated_at: 1000,
            last_activity_at: Some(1000),
        })
        .await
        .expect("upsert session");
    store
        .writer()
        .send(WriteOp::UpsertRun {
            run_id: run_id.to_string(),
            session_id: session_id.to_string(),
            kind: "launch".to_string(),
            agent_version: Some("2.1.295".to_string()),
            program: "claude.exe".to_string(),
            args_json: "[]".to_string(),
            pid: Some(4242),
            started_at: 1000,
            ended_at: None,
            exit_code: None,
            end_reason: None,
            hook_port: Some(50001),
            capabilities_json: "{}".to_string(),
        })
        .await
        .expect("upsert run");
    store.writer().flush().await.expect("flush seed");
}

async fn populate_c19_records(store: &Store) {
    let mut engine = StateEngine::default();
    engine.apply(StateEvent::RunStarted { at: 0 });
    let c_idle = ClaimInput {
        source: Source::Hook,
        state: StateName::Idle,
        needs_you_kind: None,
        error_kind: None,
        detail: Some("SessionStart".to_string()),
        lock: None,
        exit_code: None,
    };
    engine.apply(StateEvent::Claim {
        at: 900,
        claim: c_idle.clone(),
    });
    persist_state_claim(store, "ses_c19", "run_c19", 900, &c_idle, true).expect("claim 1");

    let c_work = ClaimInput {
        source: Source::Hook,
        state: StateName::Working,
        needs_you_kind: None,
        error_kind: None,
        detail: Some("Bearer sk-ant-secret-token-should-redact".to_string()),
        lock: None,
        exit_code: None,
    };
    engine.apply(StateEvent::Claim {
        at: 5000,
        claim: c_work.clone(),
    });
    persist_state_claim(store, "ses_c19", "run_c19", 5000, &c_work, true).expect("claim 2");

    let c_rej = ClaimInput {
        source: Source::Osc7501,
        state: StateName::Idle,
        needs_you_kind: None,
        error_kind: None,
        detail: Some("interrupted".to_string()),
        lock: None,
        exit_code: None,
    };
    let r = engine.apply(StateEvent::Claim {
        at: 5500,
        claim: c_rej.clone(),
    });
    assert_eq!(r.state, StateName::Working);
    persist_state_claim(store, "ses_c19", "run_c19", 5500, &c_rej, false).expect("claim 3");

    for tr in engine.transitions() {
        persist_state_transition(
            store,
            "ses_c19",
            "run_c19",
            tr,
            (tr.to == StateName::NeedsYou).then_some(NeedsYouKind::Permission),
        )
        .expect("persist transition");
    }

    let tool_data = BTreeMap::from([("tool".to_string(), serde_json::json!("Bash"))]);
    append_timeline_event(
        store,
        NewTimelineEvent {
            session_id: "ses_c19",
            run_id: Some("run_c19"),
            at: 6000,
            kind: TimelineEventKind::ToolRequest,
            source: Source::Hook,
            summary: "Bash: npm test",
            data: Some(&tool_data),
        },
    )
    .expect("tool request");
    append_timeline_event(
        store,
        NewTimelineEvent {
            session_id: "ses_c19",
            run_id: Some("run_c19"),
            at: 7000,
            kind: TimelineEventKind::Prompt,
            source: Source::User,
            summary: "Submitted prompt sk-proj-abc123456789012345678",
            data: None,
        },
    )
    .expect("prompt");
    store.writer().flush().await.expect("flush c19 rows");
}

#[tokio::test(flavor = "current_thread")]
async fn timeline_events_claims_transitions_redaction_and_pagination() {
    let db_path = unique_db_path("c19");
    let store = Store::open(&db_path).expect("open store");
    seed_session_and_run(&store, "ses_c19", "run_c19").await;
    populate_c19_records(&store).await;

    // Verify provenance claims (`accepted=true/false` + secret redaction).
    let claims = get_state_history(&store, "ses_c19", 20).expect("state history");
    assert_eq!(claims.len(), 3);
    assert!(
        !claims[0].accepted,
        "newest claim was rejected within grace"
    );
    assert_eq!(claims[0].source, Source::Osc7501);
    assert!(
        !claims[1]
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("sk-ant-secret"),
        "secret token in claim detail must be redacted"
    );

    // Verify persisted state transitions.
    let transitions = get_state_transitions(&store, "ses_c19", 20).expect("transitions");
    assert_eq!(transitions.len(), 3);
    assert_eq!(transitions[0].to_state, StateName::Working);

    // Verify pagination (`limit: 2` + `beforeEventId` + `hasMore`).
    let page1 = get_session_timeline(
        &store,
        &SessionTimelineParams {
            session_id: "ses_c19".to_string(),
            before_event_id: None,
            limit: Some(2),
            kinds: None,
            text: None,
        },
    )
    .expect("page1");
    assert_eq!(page1.events.len(), 2);
    assert!(page1.has_more);
    assert!(
        !page1.events[0].summary.contains("sk-proj-abc"),
        "secret in timeline summary must be redacted: {}",
        page1.events[0].summary
    );

    let page2 = get_session_timeline(
        &store,
        &SessionTimelineParams {
            session_id: "ses_c19".to_string(),
            before_event_id: Some(page1.events[1].event_id),
            limit: Some(10),
            kinds: None,
            text: None,
        },
    )
    .expect("page2");
    assert!(!page2.has_more);
    assert_eq!(page2.events.len(), 3);

    // Verify `kinds` & `text` filtering.
    let filtered = get_session_timeline(
        &store,
        &SessionTimelineParams {
            session_id: "ses_c19".to_string(),
            before_event_id: None,
            limit: None,
            kinds: Some(vec!["tool_request".to_string()]),
            text: Some("npm".to_string()),
        },
    )
    .expect("filtered");
    assert_eq!(filtered.events.len(), 1);
    assert_eq!(filtered.events[0].kind, TimelineEventKind::ToolRequest);

    drop(store);
    if let Some(dir) = db_path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}
