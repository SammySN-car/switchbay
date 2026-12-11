//! Handoff history and package identity. Prompt text lives only in the daemon draft.

use rusqlite::{Connection, OptionalExtension, params};
use sb_protocol::Handoff;
use serde::Serialize;
use serde_json::json;

use crate::StoreError;

fn enum_text(value: impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub(crate) fn save(
    conn: &Connection,
    h: &Handoff,
    hash: Option<&str>,
    at: i64,
) -> Result<(), StoreError> {
    let previous: Option<String> = conn
        .query_row(
            "SELECT status FROM handoffs WHERE handoff_id = ?1",
            [&h.handoff_id],
            |row| row.get(0),
        )
        .optional()?;
    let status = enum_text(h.status);
    conn.execute(
        "INSERT INTO handoffs (handoff_id, parent_handoff_id, source_session_id, source_agent,
         source_agent_session_id, target_agent, target_preset_id, target_profile_id, target_session_id,
         reason, status, worktree_path, branch, head_commit, dirty_count, package_dir, launch_prompt,
         summary_requested, summary_captured, created_at, launched_at, completed_at, error, meta_sha256)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,'',?17,?18,?19,?20,?21,?22,?23)
         ON CONFLICT(handoff_id) DO UPDATE SET target_agent=excluded.target_agent,
         target_preset_id=excluded.target_preset_id, target_profile_id=excluded.target_profile_id,
         target_session_id=excluded.target_session_id, status=excluded.status, branch=excluded.branch,
         head_commit=excluded.head_commit, dirty_count=excluded.dirty_count,
         summary_requested=excluded.summary_requested, summary_captured=excluded.summary_captured,
         launched_at=excluded.launched_at, completed_at=excluded.completed_at, error=excluded.error,
         launch_prompt='', meta_sha256=excluded.meta_sha256",
        params![h.handoff_id, h.parent_handoff_id, h.source_session_id, enum_text(h.source_agent),
            h.source_agent_session_id, enum_text(h.target_agent), h.target_preset_id, h.target_profile_id,
            h.target_session_id, enum_text(h.reason), status, h.worktree_path, h.branch, h.head_commit,
            h.dirty_count, h.package_dir, h.summary_requested, h.summary_captured, h.created_at,
            h.launched_at, h.completed_at, h.error, hash],
    )?;
    if previous.as_deref() != Some(status.as_str()) {
        conn.execute(
            "INSERT INTO handoff_events (handoff_id, at, from_status, to_status) VALUES (?1,?2,?3,?4)",
            params![h.handoff_id, at, previous, status],
        )?;
    }
    Ok(())
}

/// Reads persisted handoff records, newest first.
///
/// # Errors
/// Returns an error for an invalid persisted row or failed query.
pub fn list(conn: &Connection) -> Result<Vec<(Handoff, Option<String>)>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT handoff_id, parent_handoff_id, source_session_id, source_agent, source_agent_session_id,
                target_agent, target_preset_id, target_profile_id, target_session_id, reason, status,
                worktree_path, branch, head_commit, dirty_count, package_dir, summary_requested,
                summary_captured, created_at, launched_at, completed_at, error, meta_sha256
           FROM handoffs ORDER BY created_at DESC, handoff_id DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        let value = json!({
            "handoffId": row.get::<_, String>(0)?, "parentHandoffId": row.get::<_, Option<String>>(1)?,
            "sourceSessionId": row.get::<_, String>(2)?, "sourceAgent": row.get::<_, String>(3)?,
            "sourceAgentSessionId": row.get::<_, Option<String>>(4)?, "targetAgent": row.get::<_, String>(5)?,
            "targetPresetId": row.get::<_, Option<String>>(6)?, "targetProfileId": row.get::<_, String>(7)?,
            "targetSessionId": row.get::<_, Option<String>>(8)?, "reason": row.get::<_, String>(9)?,
            "status": row.get::<_, String>(10)?, "worktreePath": row.get::<_, String>(11)?,
            "branch": row.get::<_, Option<String>>(12)?, "headCommit": row.get::<_, Option<String>>(13)?,
            "dirtyCount": row.get::<_, u32>(14)?, "packageDir": row.get::<_, String>(15)?,
            "launchPrompt": "", "summaryRequested": row.get::<_, bool>(16)?,
            "summaryCaptured": row.get::<_, bool>(17)?, "createdAt": row.get::<_, i64>(18)?,
            "launchedAt": row.get::<_, Option<i64>>(19)?, "completedAt": row.get::<_, Option<i64>>(20)?,
            "error": row.get::<_, Option<String>>(21)?,
        });
        Ok((value, row.get::<_, Option<String>>(22)?))
    })?;
    rows.map(|row| {
        let (value, hash) = row?;
        let handoff = serde_json::from_value(value).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?;
        Ok((handoff, hash))
    })
    .collect()
}
