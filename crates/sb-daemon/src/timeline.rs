//! Timeline event & state provenance persistence + IPC query facade (`FR-301`, `03 §6.12`, `06 §7`, `C-19`).

use std::collections::BTreeMap;

use sb_protocol::{
    NeedsYouKind, SessionTimelineParams, SessionTimelineResult, Source, StateClaimRecord,
    StateName, TimelineEventKind,
};
use sb_state::{ClaimInput, StateTransitionRecord};
use sb_store::queries::{
    StoredTransition, query_state_claims, query_state_transitions, query_timeline,
};
use sb_store::{Store, StoreError, WriteOp};
use serde::Serialize;
use serde_json::Value;

fn enum_str<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(Value::String(s)) => s,
        _ => String::new(),
    }
}

/// Persists a structured/hint state claim into `state_claims` for provenance tooltips (`06 §7`).
///
/// # Errors
/// Returns [`StoreError`] if the writer channel is full or closed.
pub fn persist_state_claim(
    store: &Store,
    session_id: &str,
    run_id: &str,
    at: i64,
    claim: &ClaimInput,
    accepted: bool,
) -> Result<(), StoreError> {
    store.writer().try_send(WriteOp::InsertStateClaim {
        session_id: session_id.to_string(),
        run_id: run_id.to_string(),
        at,
        source: enum_str(&claim.source),
        state: enum_str(&claim.state),
        kind: claim.needs_you_kind.as_ref().map(enum_str),
        detail: claim.detail.clone(),
        lock_id: claim.lock.clone(),
        expires_at: None,
        accepted,
    })
}

/// Persists a state transition into `state_transitions` AND appends a `state` timeline entry (`C-19`).
///
/// # Errors
/// Returns [`StoreError`] if the writer channel fails.
pub fn persist_state_transition(
    store: &Store,
    session_id: &str,
    run_id: &str,
    record: &StateTransitionRecord,
    to_kind: Option<NeedsYouKind>,
) -> Result<(), StoreError> {
    let from_state = enum_str(&record.from);
    let to_state = enum_str(&record.to);
    let to_kind_str = to_kind.as_ref().map(enum_str);
    let source_str = enum_str(&record.source);

    store.writer().try_send(WriteOp::InsertStateTransition {
        session_id: session_id.to_string(),
        run_id: run_id.to_string(),
        at: record.at,
        from_state: from_state.clone(),
        to_state: to_state.clone(),
        to_kind: to_kind_str,
        source: source_str.clone(),
        reason: record.reason.clone(),
    })?;

    let summary = format!("State {from_state} -> {to_state} ({})", record.reason);
    let data = serde_json::json!({
        "from": record.from,
        "to": record.to,
        "reason": record.reason,
        "kind": to_kind,
    });
    store.writer().try_send(WriteOp::AppendTimeline {
        session_id: session_id.to_string(),
        run_id: Some(run_id.to_string()),
        at: record.at,
        kind: TimelineEventKind::State,
        source: source_str,
        summary,
        data_json: Some(data.to_string()),
    })
}

/// Parameters for appending a timeline event (`FR-301`).
#[derive(Debug, Clone, Copy)]
pub struct NewTimelineEvent<'a> {
    pub session_id: &'a str,
    pub run_id: Option<&'a str>,
    pub at: i64,
    pub kind: TimelineEventKind,
    pub source: Source,
    pub summary: &'a str,
    pub data: Option<&'a BTreeMap<String, Value>>,
}

/// Appends a generic timeline event (automatically secret-redacted in `sb-store`) (`FR-301`).
///
/// # Errors
/// Returns [`StoreError`] if the writer channel fails.
pub fn append_timeline_event(store: &Store, event: NewTimelineEvent<'_>) -> Result<(), StoreError> {
    let data_json = event.data.and_then(|d| serde_json::to_string(d).ok());
    store.writer().try_send(WriteOp::AppendTimeline {
        session_id: event.session_id.to_string(),
        run_id: event.run_id.map(str::to_string),
        at: event.at,
        kind: event.kind,
        source: enum_str(&event.source),
        summary: event.summary.to_string(),
        data_json,
    })
}

/// Queries persisted timeline events with cursor pagination, kind filter, and text search (`03 §6.12`).
///
/// # Errors
/// Returns [`StoreError`] on SQL or decode error.
pub fn get_session_timeline(
    store: &Store,
    params: &SessionTimelineParams,
) -> Result<SessionTimelineResult, StoreError> {
    let conn = store.read_conn()?;
    query_timeline(&conn, params)
}

/// Queries the last `limit` (typically `20`) state claims for provenance tooltips (`03 §6.8`, `06 §7`).
///
/// # Errors
/// Returns [`StoreError`] on SQL or decode error.
pub fn get_state_history(
    store: &Store,
    session_id: &str,
    limit: usize,
) -> Result<Vec<StateClaimRecord>, StoreError> {
    let conn = store.read_conn()?;
    query_state_claims(&conn, session_id, limit)
}

/// Queries persisted state transitions for `session_id`.
///
/// # Errors
/// Returns [`StoreError`] on SQL or decode error.
pub fn get_state_transitions(
    store: &Store,
    session_id: &str,
    limit: usize,
) -> Result<Vec<StoredTransition>, StoreError> {
    let conn = store.read_conn()?;
    query_state_transitions(&conn, session_id, limit)
}

/// Parses a `StateName` from `s`.
#[must_use]
pub fn parse_state_name(s: &str) -> Option<StateName> {
    serde_json::from_value(Value::String(s.to_string())).ok()
}
