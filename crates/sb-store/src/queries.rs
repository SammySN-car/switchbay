//! Read-only SQLite query helpers for timeline events, state claims, and state transitions (`C-19`).

use std::collections::BTreeMap;

use rusqlite::{Connection, types::Value as SqlValue};
use sb_protocol::{
    Approval, ApprovalHistoryParams, NeedsYouKind, SessionTimelineParams, SessionTimelineResult,
    Source, StateClaimRecord, StateName, TimelineEvent,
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

/// A `profiles` row (`10 §3`). `keep_env` holds credential variable **names** only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProfile {
    pub profile_id: String,
    pub name: String,
    pub claude_config_dir: Option<String>,
    pub codex_home: Option<String>,
    pub gemini_cli_home: Option<String>,
    pub agy_adc_file: Option<String>,
    pub gemini_share_trust: bool,
    pub env: BTreeMap<String, String>,
    pub keep_env: Vec<String>,
    pub is_default: bool,
}

/// Lists saved profile labels and config directory locations (03 §6.22).
///
/// # Errors
/// Returns an error if the query fails.
pub fn list_profiles(conn: &Connection) -> Result<Vec<sb_protocol::Profile>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT profile_id, name, color, claude_config_dir, codex_home, gemini_cli_home,
                is_default, created_at, keep_env_json, agy_adc_file FROM profiles ORDER BY is_default DESC, name, profile_id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(sb_protocol::Profile {
            profile_id: row.get(0)?,
            name: row.get(1)?,
            color: row.get(2)?,
            claude_config_dir: row.get(3)?,
            codex_home: row.get(4)?,
            gemini_cli_home: row.get(5)?,
            is_default: row.get(6)?,
            created_at: row.get(7)?,
            keep_env: serde_json::from_str::<Vec<String>>(&row.get::<_, String>(8)?)
                .ok()
                .map(|names| {
                    names
                        .into_iter()
                        .filter(|name| {
                            !name.is_empty()
                                && name.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
                        })
                        .collect::<Vec<_>>()
                })
                .filter(|names| !names.is_empty()),
            claude_login_storage: None,
            gemini_login_storage: None,
            agy_adc_file: row.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Returns whether saved sessions or handoffs still reference the profile.
///
/// # Errors
/// Returns a store error if SQLite cannot query the references.
pub fn profile_referenced(conn: &Connection, profile_id: &str) -> Result<bool, StoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE profile_id = ?1 AND removed = 0
                       UNION ALL SELECT 1 FROM handoffs WHERE target_profile_id = ?1)",
        [profile_id],
        |row| row.get(0),
    )?)
}

/// Reads one profile (`session.launch` `profileId`, `03 §6.6`).
///
/// # Errors
/// Returns [`StoreError`] on SQL or JSON decode failure.
pub fn query_profile(
    conn: &Connection,
    profile_id: &str,
) -> Result<Option<StoredProfile>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT profile_id, name, claude_config_dir, codex_home, gemini_cli_home,
                gemini_share_trust, env_json, keep_env_json, is_default, agy_adc_file
         FROM profiles WHERE profile_id = ?1",
    )?;
    let mut rows = stmt.query(rusqlite::params![profile_id])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let env_json: String = row.get(6)?;
    let keep_json: String = row.get(7)?;
    let decode = |e: serde_json::Error| {
        StoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            e.to_string(),
        ))
    };
    Ok(Some(StoredProfile {
        profile_id: row.get(0)?,
        name: row.get(1)?,
        claude_config_dir: row.get(2)?,
        codex_home: row.get(3)?,
        gemini_cli_home: row.get(4)?,
        gemini_share_trust: row.get::<_, i64>(5)? != 0,
        env: serde_json::from_str(&env_json).map_err(decode)?,
        keep_env: serde_json::from_str(&keep_json).map_err(decode)?,
        is_default: row.get::<_, i64>(8)? != 0,
        agy_adc_file: row.get(9)?,
    }))
}

/// A `sessions` row that is not removed, with its latest run (`10 §3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSession {
    pub session_id: String,
    pub name: String,
    pub agent: String,
    pub preset_id: Option<String>,
    pub profile_id: String,
    pub cwd: String,
    pub repo_root: Option<String>,
    pub worktree_path: Option<String>,
    pub worktree_name: Option<String>,
    pub worktree_created_by_agent: bool,
    pub agent_session_id: Option<String>,
    pub launch_options_json: String,
    pub state_json: String,
    pub live: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_activity_at: Option<i64>,
    pub run: Option<StoredRun>,
}

/// The latest `runs` row of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRun {
    pub run_id: String,
    pub agent_version: Option<String>,
    pub pid: Option<i64>,
    pub ended_at: Option<i64>,
    pub exit_code: Option<i64>,
    pub end_reason: Option<String>,
    pub capabilities_json: String,
}

/// Reads every session with `removed = 0`, oldest first, each with its latest run.
///
/// # Errors
/// Returns [`StoreError`] on SQL failure.
pub fn query_sessions(conn: &Connection) -> Result<Vec<StoredSession>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT s.session_id, s.name, s.agent, s.preset_id, s.profile_id, s.cwd, s.repo_root,
                s.worktree_path, s.worktree_name, s.agent_session_id, s.launch_options,
                s.state_json, s.live, s.created_at, s.updated_at, s.last_activity_at,
                r.run_id, r.agent_version, r.pid, r.ended_at, r.exit_code, r.end_reason,
                r.capabilities_json, s.worktree_created_by_agent
         FROM sessions s
         LEFT JOIN runs r ON r.run_id = (
             SELECT run_id FROM runs WHERE session_id = s.session_id
             ORDER BY started_at DESC, rowid DESC LIMIT 1)
         WHERE s.removed = 0
         ORDER BY s.created_at, s.session_id",
    )?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let run_id: Option<String> = row.get(16)?;
        let run = match run_id {
            Some(run_id) => Some(StoredRun {
                run_id,
                agent_version: row.get(17)?,
                pid: row.get(18)?,
                ended_at: row.get(19)?,
                exit_code: row.get(20)?,
                end_reason: row.get(21)?,
                capabilities_json: row.get(22)?,
            }),
            None => None,
        };
        out.push(StoredSession {
            session_id: row.get(0)?,
            name: row.get(1)?,
            agent: row.get(2)?,
            preset_id: row.get(3)?,
            profile_id: row.get(4)?,
            cwd: row.get(5)?,
            repo_root: row.get(6)?,
            worktree_path: row.get(7)?,
            worktree_name: row.get(8)?,
            worktree_created_by_agent: row.get(23)?,
            agent_session_id: row.get(9)?,
            launch_options_json: row.get(10)?,
            state_json: row.get(11)?,
            live: row.get::<_, i64>(12)? != 0,
            created_at: row.get(13)?,
            updated_at: row.get(14)?,
            last_activity_at: row.get(15)?,
            run,
        });
    }
    Ok(out)
}

// Approval history holds redacted values only. The created event retains the options shown.
const APPROVAL_JSON: &str = "json_object(
    'approvalId',a.approval_id,'sessionId',a.session_id,'agent',a.agent,'channel',a.channel,
    'kind',a.kind,'toolName',a.tool_name,'input',json(a.input_json),'cwd',a.cwd,'reason',a.reason,
    'suggestions',json(a.suggestions_json),'options',json(COALESCE(
        (SELECT json_extract(e.data_json,'$.options') FROM approval_events e
         WHERE e.approval_id=a.approval_id AND e.event='created' ORDER BY e.id LIMIT 1),'[]')),
    'status',a.status,'createdAt',a.created_at,'expiresAt',a.expires_at,'resolvedAt',a.resolved_at,
    'resolvedBy',a.resolved_by,'message',a.message)";

/// Reads redacted approval history or looks up a specific card by ID.
///
/// # Errors
/// Returns a storage error if SQLite cannot read the history.
pub fn query_approvals(
    conn: &Connection,
    filter: &ApprovalHistoryParams,
    id: Option<&str>,
) -> Result<Vec<Approval>, StoreError> {
    let sql = format!(
        "SELECT {APPROVAL_JSON} FROM approvals a
        WHERE (?1 IS NULL OR a.session_id=?1) AND (?2 IS NULL OR a.created_at<?2)
          AND (?3 IS NULL OR a.approval_id=?3) AND a.status!='pending'
        ORDER BY a.created_at DESC, a.approval_id DESC LIMIT ?4"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(
        rusqlite::params![
            filter.session_id,
            filter.before_created_at,
            id,
            filter.limit.unwrap_or(100).clamp(1, 500)
        ],
        |row| row.get::<_, String>(0),
    )?;
    let mut result = Vec::new();
    for row in rows {
        if let Ok(card) = serde_json::from_str(&row?) {
            result.push(card);
        }
    }
    Ok(result)
}

/// `ui.state.get` (`03 §6.25`): the stored JSON text for `key`, if any.
///
/// # Errors
/// Returns [`StoreError`] on SQLite failure.
pub fn ui_state(conn: &Connection, key: &str) -> Result<Option<String>, StoreError> {
    use rusqlite::OptionalExtension as _;
    Ok(conn
        .query_row(
            "SELECT value_json FROM ui_state WHERE key = ?1",
            [key],
            |row| row.get(0),
        )
        .optional()?)
}
