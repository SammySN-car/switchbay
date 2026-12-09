//! Read-only SQLite query helpers for timeline events, state claims, and state transitions (`C-19`).

use std::collections::BTreeMap;

use rusqlite::{Connection, types::Value as SqlValue};
use sb_protocol::{
    NeedsYouKind, SessionTimelineParams, SessionTimelineResult, Source, StateClaimRecord,
    StateName, TimelineEvent,
};
use serde_json::Value;

use crate::StoreError;

/// Transition row returned by [`query_state_transitions`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTransition {
    pub transition_id: i64,
    pub session_id: String,
    pub run_id: String,
    pub at: i64,
    pub from_state: StateName,
    pub to_state: StateName,
    pub to_kind: Option<NeedsYouKind>,
    pub source: Source,
    pub reason: String,
}

fn parse_enum_str<T: serde::de::DeserializeOwned>(s: &str) -> Result<T, StoreError> {
    serde_json::from_value(Value::String(s.to_string())).map_err(|e| {
        StoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid stored enum value `{s}`: {e}"),
        ))
    })
}

/// Queries `timeline_events` matching `params` (`03 §6.12`).
///
/// # Errors
/// Returns [`StoreError`] on SQL or stored value decode failure.
pub fn query_timeline(
    conn: &Connection,
    params: &SessionTimelineParams,
) -> Result<SessionTimelineResult, StoreError> {
    let limit = usize::try_from(params.limit.unwrap_or(200).clamp(1, 1000)).unwrap_or(200);
    let mut sql = String::from(
        "SELECT event_id, session_id, run_id, at, kind, source, summary, data_json
         FROM timeline_events
         WHERE session_id = ?",
    );
    let mut bind: Vec<SqlValue> = vec![SqlValue::Text(params.session_id.clone())];

    if let Some(before) = params.before_event_id {
        sql.push_str(" AND event_id < ?");
        bind.push(SqlValue::Integer(before));
    }

    if let Some(ref kinds) = params.kinds
        && !kinds.is_empty()
    {
        sql.push_str(" AND kind IN (");
        for (idx, k) in kinds.iter().enumerate() {
            if idx > 0 {
                sql.push(',');
            }
            sql.push('?');
            bind.push(SqlValue::Text(k.clone()));
        }
        sql.push(')');
    }

    if let Some(ref text) = params.text
        && !text.is_empty()
    {
        sql.push_str(" AND summary LIKE ? ESCAPE '\\'");
        let escaped = text
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        bind.push(SqlValue::Text(format!("%{escaped}%")));
    }

    sql.push_str(" ORDER BY event_id DESC LIMIT ?");
    bind.push(SqlValue::Integer(i64::try_from(limit + 1).unwrap_or(1001)));

    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(bind.iter()))?;
    let mut events = Vec::with_capacity(limit + 1);

    while let Some(row) = rows.next()? {
        let kind_str: String = row.get(4)?;
        let src_str: String = row.get(5)?;
        let data_str: Option<String> = row.get(7)?;
        let data: Option<BTreeMap<String, Value>> = match data_str {
            Some(raw) => serde_json::from_str(&raw).ok(),
            None => None,
        };
        events.push(TimelineEvent {
            event_id: row.get(0)?,
            session_id: row.get(1)?,
            run_id: row.get(2)?,
            at: row.get(3)?,
            kind: parse_enum_str(&kind_str)?,
            source: parse_enum_str(&src_str)?,
            summary: row.get(6)?,
            data,
        });
    }

    let has_more = events.len() > limit;
    if has_more {
        events.truncate(limit);
    }
    Ok(SessionTimelineResult { events, has_more })
}

/// Queries the most recent `limit` provenance claims for `session_id` (`06 §7`: default 20).
///
/// # Errors
/// Returns [`StoreError`] on SQL or decode failure.
pub fn query_state_claims(
    conn: &Connection,
    session_id: &str,
    limit: usize,
) -> Result<Vec<StateClaimRecord>, StoreError> {
    let cap = limit.clamp(1, 200);
    let mut stmt = conn.prepare_cached(
        "SELECT state, kind, source, at, accepted, detail
         FROM state_claims
         WHERE session_id = ?1
         ORDER BY claim_id DESC
         LIMIT ?2",
    )?;
    let mut rows = stmt.query(rusqlite::params![
        session_id,
        i64::try_from(cap).unwrap_or(20)
    ])?;
    let mut out = Vec::with_capacity(cap);
    while let Some(row) = rows.next()? {
        let state_str: String = row.get(0)?;
        let kind_str: Option<String> = row.get(1)?;
        let src_str: String = row.get(2)?;
        let accepted_int: i64 = row.get(4)?;
        out.push(StateClaimRecord {
            state: parse_enum_str(&state_str)?,
            needs_you_kind: kind_str.as_deref().map(parse_enum_str).transpose()?,
            source: parse_enum_str(&src_str)?,
            at: row.get(3)?,
            accepted: accepted_int != 0,
            detail: row.get(5)?,
        });
    }
    Ok(out)
}

/// Queries recent `state_transitions` for `session_id`, newest first.
///
/// # Errors
/// Returns [`StoreError`] on SQL or decode failure.
pub fn query_state_transitions(
    conn: &Connection,
    session_id: &str,
    limit: usize,
) -> Result<Vec<StoredTransition>, StoreError> {
    let cap = limit.clamp(1, 500);
    let mut stmt = conn.prepare_cached(
        "SELECT transition_id, session_id, run_id, at, from_state, to_state, to_kind, source, reason
         FROM state_transitions
         WHERE session_id = ?1
         ORDER BY transition_id DESC
         LIMIT ?2",
    )?;
    let mut rows = stmt.query(rusqlite::params![
        session_id,
        i64::try_from(cap).unwrap_or(50)
    ])?;
    let mut out = Vec::with_capacity(cap);
    while let Some(row) = rows.next()? {
        let from_str: String = row.get(4)?;
        let to_str: String = row.get(5)?;
        let kind_str: Option<String> = row.get(6)?;
        let src_str: String = row.get(7)?;
        out.push(StoredTransition {
            transition_id: row.get(0)?,
            session_id: row.get(1)?,
            run_id: row.get(2)?,
            at: row.get(3)?,
            from_state: parse_enum_str(&from_str)?,
            to_state: parse_enum_str(&to_str)?,
            to_kind: kind_str.as_deref().map(parse_enum_str).transpose()?,
            source: parse_enum_str(&src_str)?,
            reason: row.get(8)?,
        });
    }
    Ok(out)
}
