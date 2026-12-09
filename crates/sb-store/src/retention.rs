use rusqlite::{Connection, params};
use sb_config::RetentionConfig;

use crate::StoreError;

const MS_PER_DAY: i64 = 86_400_000;
const BATCH_LIMIT: i64 = 5_000;

/// Executes bounded batch retention deletes per [`10 §5`](../../../docs/10-data-model.md#5-retention).
///
/// # Errors
/// Returns [`StoreError::Sqlite`] if any delete fails.
pub fn run_retention(
    conn: &mut Connection,
    now_ms: i64,
    cfg: &RetentionConfig,
) -> Result<usize, StoreError> {
    let mut total_deleted = 0usize;
    let tx = conn.transaction()?;

    total_deleted += delete_older_than(
        &tx,
        "timeline_events",
        "event_id",
        "at",
        cutoff(now_ms, cfg.timeline_days),
    )?;
    total_deleted += delete_older_than(
        &tx,
        "state_claims",
        "claim_id",
        "at",
        cutoff(now_ms, cfg.claims_days),
    )?;
    total_deleted += delete_older_than(
        &tx,
        "state_transitions",
        "transition_id",
        "at",
        cutoff(now_ms, cfg.transitions_days),
    )?;
    total_deleted += delete_older_than(
        &tx,
        "approvals",
        "approval_id",
        "created_at",
        cutoff(now_ms, cfg.approvals_days),
    )?;
    total_deleted += delete_older_than(
        &tx,
        "footprint_checks",
        "check_id",
        "at",
        cutoff(now_ms, cfg.footprint_days),
    )?;

    let quota_cutoff = cutoff(now_ms, cfg.quota_days);
    total_deleted += delete_old_quota_samples(&tx, quota_cutoff)?;

    let inv_keep = i64::from(cfg.inventory_keep);
    total_deleted += delete_excess_inventory(&tx, inv_keep)?;

    let removed_cutoff = cutoff(now_ms, cfg.removed_sessions_days);
    total_deleted += delete_removed_sessions(&tx, removed_cutoff)?;

    tx.commit()?;
    Ok(total_deleted)
}

fn delete_old_quota_samples(conn: &Connection, quota_cutoff: i64) -> Result<usize, StoreError> {
    let mut total_deleted = 0usize;
    loop {
        let deleted = conn.execute(
            "DELETE FROM quota_samples
             WHERE id IN (
               SELECT q.id FROM quota_samples q
               WHERE q.at < ?1
                 AND q.id != (
                   SELECT q2.id FROM quota_samples q2
                   WHERE q2.agent = q.agent
                     AND q2.profile_id = q.profile_id
                     AND q2.window_id = q.window_id
                   ORDER BY q2.at DESC, q2.id DESC
                   LIMIT 1
                 )
               LIMIT ?2
             )",
            params![quota_cutoff, BATCH_LIMIT],
        )?;
        total_deleted += deleted;
        if deleted < usize::try_from(BATCH_LIMIT).unwrap_or(5_000) {
            break;
        }
    }
    Ok(total_deleted)
}

fn delete_excess_inventory(conn: &Connection, inv_keep: i64) -> Result<usize, StoreError> {
    let mut total_deleted = 0usize;
    loop {
        let deleted = conn.execute(
            "DELETE FROM inventory_snapshots
             WHERE snapshot_id IN (
               SELECT snapshot_id FROM (
                 SELECT snapshot_id,
                        ROW_NUMBER() OVER (
                          PARTITION BY agent, profile_id, COALESCE(repo_path, '')
                          ORDER BY taken_at DESC, snapshot_id DESC
                        ) AS rn
                 FROM inventory_snapshots
               )
               WHERE rn > ?1
               LIMIT ?2
             )",
            params![inv_keep, BATCH_LIMIT],
        )?;
        total_deleted += deleted;
        if deleted < usize::try_from(BATCH_LIMIT).unwrap_or(5_000) {
            break;
        }
    }
    Ok(total_deleted)
}

fn delete_removed_sessions(conn: &Connection, removed_cutoff: i64) -> Result<usize, StoreError> {
    let mut total_deleted = 0usize;
    loop {
        let deleted = conn.execute(
            "DELETE FROM sessions
             WHERE session_id IN (
               SELECT session_id FROM sessions
               WHERE removed = 1 AND updated_at < ?1
               LIMIT ?2
             )",
            params![removed_cutoff, BATCH_LIMIT],
        )?;
        total_deleted += deleted;
        if deleted < usize::try_from(BATCH_LIMIT).unwrap_or(5_000) {
            break;
        }
    }
    Ok(total_deleted)
}

/// Clears history tables (`timeline_events`, `state_claims`, `state_transitions`, `approvals`,
/// `approval_events`, `quota_samples`) and runs `VACUUM` per `10 §5`.
///
/// # Errors
/// Returns [`StoreError::Sqlite`] if any SQL statement fails.
pub fn clear_history(conn: &mut Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "BEGIN;
         DELETE FROM approval_events;
         DELETE FROM approvals;
         DELETE FROM state_transitions;
         DELETE FROM state_claims;
         DELETE FROM timeline_events;
         DELETE FROM quota_samples;
         COMMIT;
         VACUUM;",
    )?;
    Ok(())
}

fn cutoff(now_ms: i64, days: u32) -> i64 {
    now_ms.saturating_sub(i64::from(days).saturating_mul(MS_PER_DAY))
}

fn delete_older_than(
    conn: &Connection,
    table: &str,
    pk_col: &str,
    time_col: &str,
    cutoff_ms: i64,
) -> Result<usize, StoreError> {
    let sql = format!(
        "DELETE FROM {table} WHERE {pk_col} IN (SELECT {pk_col} FROM {table} WHERE {time_col} < ?1 LIMIT ?2)"
    );
    let mut total = 0usize;
    loop {
        let deleted = conn.execute(&sql, params![cutoff_ms, BATCH_LIMIT])?;
        total += deleted;
        if deleted < usize::try_from(BATCH_LIMIT).unwrap_or(5_000) {
            break;
        }
    }
    Ok(total)
}
