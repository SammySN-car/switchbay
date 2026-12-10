//! Integration tests for timeline & provenance persistence (`FR-301`, `03 §6.12`, `C-19`).

#![allow(missing_docs)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use sb_config::RetentionConfig;
use sb_daemon::timeline::{
    NewTimelineEvent, append_timeline_event, get_session_timeline, get_state_history,
    get_state_transitions, persist_state_claim, persist_state_transition,
};
use sb_protocol::{
    SessionTimelineParams, SessionTimelineResult, Source, StateName, TimelineEventKind,
};
use sb_state::{ClaimInput, StateEngine, StateEvent};
use sb_store::{Store, WriteOp};

const SESSION_ID: &str = "ses_c19";
const RUN_ID: &str = "run_c19";
const PROMPT_TOKEN: &str = "sk-proj-syntheticFixtureToken0000";
const REDACTED_PROMPT: &str = "Submitted prompt npm_test «redacted:openai_key»";
const DAY_MS: i64 = 86_400_000;

fn unique_db_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sb-timeline-c19-{}-{nanos}", std::process::id()));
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
    let idle_claim = ClaimInput {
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
        claim: idle_claim.clone(),
    });
    persist_state_claim(store, SESSION_ID, RUN_ID, 900, &idle_claim, true).expect("idle claim");

    let working_claim = ClaimInput {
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
        claim: working_claim.clone(),
    });
    persist_state_claim(store, SESSION_ID, RUN_ID, 5000, &working_claim, true)
        .expect("working claim");

    let interrupted_claim = ClaimInput {
        source: Source::Osc7501,
        state: StateName::Idle,
        needs_you_kind: None,
        error_kind: None,
        detail: Some("interrupted".to_string()),
        lock: None,
        exit_code: None,
    };
    let effective = engine.apply(StateEvent::Claim {
        at: 5500,
        claim: interrupted_claim.clone(),
    });
    assert_eq!(effective.state, StateName::Working);
    persist_state_claim(
        store,
        SESSION_ID,
        RUN_ID,
        5500,
        &interrupted_claim,
        effective.source == interrupted_claim.source,
    )
    .expect("idle claim within override grace");

    for tr in engine.transitions() {
        persist_state_transition(store, SESSION_ID, RUN_ID, tr, None).expect("persist transition");
    }

    let tool_data = BTreeMap::from([("tool".to_string(), serde_json::json!("Bash"))]);
    append_timeline_event(
        store,
        NewTimelineEvent {
            session_id: SESSION_ID,
            run_id: Some(RUN_ID),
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
            session_id: SESSION_ID,
            run_id: Some(RUN_ID),
            at: 7000,
            kind: TimelineEventKind::Prompt,
            source: Source::User,
            summary: &format!("Submitted prompt npm_test {PROMPT_TOKEN}"),
            data: None,
        },
    )
    .expect("prompt");
    store.writer().flush().await.expect("flush c19 rows");
}

struct TestDatabase(PathBuf);

impl TestDatabase {
    async fn seed(&self) -> Store {
        let store = Store::open(&self.0).expect("open store");
        seed_session_and_run(&store, SESSION_ID, RUN_ID).await;
        populate_c19_records(&store).await;
        store
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().expect("test database directory"));
    }
}

fn session_timeline_params() -> SessionTimelineParams {
    SessionTimelineParams {
        session_id: SESSION_ID.to_string(),
        before_event_id: None,
        limit: None,
        kinds: None,
        text: None,
    }
}

fn event_times(result: &SessionTimelineResult) -> Vec<i64> {
    result.events.iter().map(|event| event.at).collect()
}

#[tokio::test(flavor = "current_thread")]
async fn rejected_claim_persists_its_detail_without_a_transition() {
    let db = TestDatabase(unique_db_path());
    let store = db.seed().await;
    store
        .writer()
        .shutdown()
        .await
        .expect("close seeded writer");
    drop(store);
    let store = Store::open(&db.0).expect("reopen store");

    let claims = get_state_history(&store, SESSION_ID, 20).expect("state history");
    assert_eq!(claims.len(), 3);
    let rejected = &claims[0];
    assert!(!rejected.accepted, "newest claim was rejected within grace");
    assert_eq!(rejected.at, 5500);
    assert_eq!(rejected.state, StateName::Idle);
    assert_eq!(rejected.source, Source::Osc7501);
    assert_eq!(rejected.detail.as_deref(), Some("interrupted"));
    assert!(claims[1].accepted);
    assert_eq!(
        claims[1].detail.as_deref(),
        Some("Bearer «redacted:anthropic_key»"),
    );
    assert!(claims[2].accepted);

    let transitions = get_state_transitions(&store, SESSION_ID, 20).expect("transitions");
    assert_eq!(
        transitions
            .iter()
            .map(|transition| transition.at)
            .collect::<Vec<_>>(),
        [5000, 900, 0],
    );
    assert_eq!(transitions[0].to_state, StateName::Working);
    assert_eq!(transitions[0].source, Source::Hook);
    assert_eq!(transitions[0].reason, "claim");

    let timeline = get_session_timeline(
        &store,
        &SessionTimelineParams {
            kinds: Some(vec!["state".to_string()]),
            ..session_timeline_params()
        },
    )
    .expect("state timeline");
    assert_eq!(event_times(&timeline), [5000, 900, 0]);
    assert_eq!(timeline.events[0].source, Source::Hook);
    let data = timeline.events[0].data.as_ref().expect("transition data");
    assert_eq!(data["reason"], "claim");
    store
        .writer()
        .shutdown()
        .await
        .expect("close reopened writer");
}

#[tokio::test(flavor = "current_thread")]
async fn timeline_cursor_covers_every_event_once() {
    let db = TestDatabase(unique_db_path());
    let store = db.seed().await;
    append_timeline_event(
        &store,
        NewTimelineEvent {
            session_id: SESSION_ID,
            run_id: Some(RUN_ID),
            at: 4500,
            kind: TimelineEventKind::Note,
            source: Source::User,
            summary: "Late entry for an earlier event",
            data: None,
        },
    )
    .expect("append out-of-order event");
    store.writer().flush().await.expect("flush timeline");
    let mut params = SessionTimelineParams {
        limit: Some(2),
        ..session_timeline_params()
    };
    let mut event_ids = Vec::new();
    for (expected_times, has_more) in [
        (&[4500, 7000][..], true),
        (&[6000, 5000][..], true),
        (&[900, 0][..], false),
    ] {
        let page = get_session_timeline(&store, &params).expect("timeline page");
        assert_eq!(event_times(&page), expected_times);
        assert_eq!(page.has_more, has_more);
        event_ids.extend(page.events.iter().map(|event| event.event_id));
        params.before_event_id = event_ids.last().copied();
    }
    assert!(event_ids.windows(2).all(|ids| ids[0] > ids[1]));
    let empty = get_session_timeline(&store, &params).expect("past oldest event");
    assert_eq!(empty.events.len(), 0, "events: {:?}", empty.events);
    assert!(!empty.has_more);
    store.writer().shutdown().await.expect("close writer");
}

#[tokio::test(flavor = "current_thread")]
async fn timeline_filters_by_kind_and_searches_redacted_summary_text() {
    let db = TestDatabase(unique_db_path());
    let store = db.seed().await;
    for (kinds, text, expected_times) in [
        (
            Some(vec!["tool_request", "state"]),
            None,
            &[6000, 5000, 900, 0][..],
        ),
        (None, Some("npm"), &[7000, 6000][..]),
        (
            Some(vec!["tool_request", "state"]),
            Some("npm"),
            &[6000][..],
        ),
        (None, Some("npm_test"), &[7000][..]),
        (None, Some(PROMPT_TOKEN), &[][..]),
    ] {
        let result = get_session_timeline(
            &store,
            &SessionTimelineParams {
                kinds: kinds.map(|kinds| kinds.into_iter().map(str::to_string).collect()),
                text: text.map(str::to_string),
                ..session_timeline_params()
            },
        )
        .expect("filtered timeline");
        assert_eq!(event_times(&result), expected_times);
        assert!(!result.has_more);
    }

    let redacted = get_session_timeline(
        &store,
        &SessionTimelineParams {
            text: Some("«redacted:openai_key»".to_string()),
            ..session_timeline_params()
        },
    )
    .expect("search redacted timeline");
    assert_eq!(event_times(&redacted), [7000]);
    assert_eq!(redacted.events[0].summary, REDACTED_PROMPT);
    store.writer().shutdown().await.expect("close writer");
}

#[tokio::test(flavor = "current_thread")]
async fn retention_expires_claims_before_timeline_and_preserves_cursor_semantics() {
    let db = TestDatabase(unique_db_path());
    let store = db.seed().await;
    let mut params = SessionTimelineParams {
        limit: Some(1),
        ..session_timeline_params()
    };
    let newest = get_session_timeline(&store, &params).expect("newest event");
    assert_eq!(event_times(&newest), [7000]);
    assert!(newest.has_more);
    params.before_event_id = Some(newest.events[0].event_id);

    store
        .writer()
        .run_retention(7 * DAY_MS + 5250, RetentionConfig::default())
        .await
        .expect("expire old claims");
    let claims = get_state_history(&store, SESSION_ID, 20).expect("retained claims");
    assert_eq!(
        claims.iter().map(|claim| claim.at).collect::<Vec<_>>(),
        [5500]
    );
    let page = get_session_timeline(&store, &params).expect("page after claim retention");
    assert_eq!(event_times(&page), [6000]);
    assert!(page.has_more);
    assert_eq!(
        get_state_transitions(&store, SESSION_ID, 20)
            .expect("retained transitions")
            .len(),
        3,
    );

    store
        .writer()
        .run_retention(30 * DAY_MS + 6500, RetentionConfig::default())
        .await
        .expect("expire old timeline events and transitions");
    let page = get_session_timeline(&store, &params).expect("page after timeline retention");
    assert_eq!(page.events.len(), 0, "events: {:?}", page.events);
    assert!(!page.has_more);
    assert_eq!(
        get_state_history(&store, SESSION_ID, 20)
            .expect("retained claims")
            .len(),
        0
    );
    assert_eq!(
        get_state_transitions(&store, SESSION_ID, 20)
            .expect("retained transitions")
            .len(),
        0
    );
    let remaining =
        get_session_timeline(&store, &session_timeline_params()).expect("retained timeline");
    assert_eq!(event_times(&remaining), [7000]);
    assert_eq!(remaining.events[0].event_id, newest.events[0].event_id);
    store.writer().shutdown().await.expect("close writer");
}
