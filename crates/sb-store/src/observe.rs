//! Footprint baselines and checks (`11 §6`) and inventory snapshots (`11 §3`).
//!
//! Baselines hold only hashes, sizes and mtimes of watched files; checks hold the change list.
//! Inventory snapshots hold the already-filtered item list (`11 §3.2`).

use rusqlite::{Connection, OptionalExtension, params};
use sb_protocol::{AgentId, FootprintResult, InventorySnapshot};
use serde::Serialize;

use crate::StoreError;

/// One watched path in a footprint baseline. `sha256` is `None` when the file was absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaselineRow {
    pub path: String,
    pub sha256: Option<String>,
    pub size: Option<i64>,
    pub mtime: Option<i64>,
}

fn enum_text(value: impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub(crate) fn replace_baseline(
    conn: &Connection,
    profile_id: &str,
    taken_at: i64,
    rows: &[BaselineRow],
) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM footprint_baselines WHERE profile_id = ?1",
        [profile_id],
    )?;
    let mut stmt = conn.prepare_cached(
        "INSERT INTO footprint_baselines (profile_id, path, sha256, size, mtime, taken_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for row in rows {
        stmt.execute(params![
            profile_id, row.path, row.sha256, row.size, row.mtime, taken_at
        ])?;
    }
    Ok(())
}

/// The profile's baseline and when it was taken (`None` when there is no baseline).
///
/// # Errors
/// Returns a SQLite error if the query fails.
pub fn baseline(
    conn: &Connection,
    profile_id: &str,
) -> Result<Option<(i64, Vec<BaselineRow>)>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT path, sha256, size, mtime, taken_at FROM footprint_baselines
         WHERE profile_id = ?1 ORDER BY path",
    )?;
    let mut taken = None;
    let rows = stmt
        .query_map([profile_id], |row| {
            Ok((
                BaselineRow {
                    path: row.get(0)?,
                    sha256: row.get(1)?,
                    size: row.get(2)?,
                    mtime: row.get(3)?,
                },
                row.get::<_, i64>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let rows = rows
        .into_iter()
        .map(|(row, at)| {
            taken = Some(taken.map_or(at, |t: i64| t.max(at)));
            row
        })
        .collect::<Vec<_>>();
    Ok(taken.map(|at| (at, rows)))
}

/// Whether any profile has a baseline yet (`startup` trigger, `11 §6.2`).
///
/// # Errors
/// Returns a SQLite error if the query fails.
pub fn any_baseline(conn: &Connection) -> Result<bool, StoreError> {
    Ok(conn
        .query_row("SELECT 1 FROM footprint_baselines LIMIT 1", [], |_| Ok(()))
        .optional()?
        .is_some())
}

pub(crate) fn insert_check(
    conn: &Connection,
    result: &FootprintResult,
    trigger: &str,
    run_id: Option<&str>,
) -> Result<(), StoreError> {
    let changes = serde_json::to_string(&result.changes).map_err(StoreError::Json)?;
    conn.execute(
        "INSERT INTO footprint_checks (check_id, profile_id, trigger, run_id, at, baseline_at, verdict,
         files_checked, changes_json)
         VALUES (?1, ?2, ?3, (SELECT run_id FROM runs WHERE run_id = ?4), ?5, ?6, ?7, ?8, ?9)",
        params![
            result.check_id,
            result.profile_id,
            trigger,
            run_id,
            result.at,
            (result.baseline_at > 0).then_some(result.baseline_at),
            enum_text(result.verdict),
            result.files_checked,
            changes,
        ],
    )?;
    Ok(())
}

/// Most recent footprint checks, newest first.
///
/// # Errors
/// Returns a SQLite error if the query fails.
pub fn list_checks(conn: &Connection, limit: u32) -> Result<Vec<FootprintResult>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT check_id, profile_id, at, baseline_at, verdict, files_checked, changes_json
         FROM footprint_checks ORDER BY at DESC, check_id DESC LIMIT ?1",
    )?;
    let rows = stmt
        .query_map([limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, u32>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(
            |(check_id, profile_id, at, baseline_at, verdict, files, changes)| {
                Ok(FootprintResult {
                    check_id,
                    profile_id,
                    at,
                    baseline_at: baseline_at.unwrap_or(0),
                    verdict: serde_json::from_value(serde_json::Value::String(verdict))
                        .map_err(StoreError::Json)?,
                    files_checked: files,
                    changes: serde_json::from_str(&changes).map_err(StoreError::Json)?,
                })
            },
        )
        .collect()
}

/// Hook ports recorded for the profile's runs (footprint fingerprints, `11 §6.2`).
///
/// # Errors
/// Returns a SQLite error if the query fails.
pub fn hook_ports(conn: &Connection, profile_id: &str) -> Result<Vec<u16>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT DISTINCT r.hook_port FROM runs r JOIN sessions s ON s.session_id = r.session_id
         WHERE s.profile_id = ?1 AND r.hook_port IS NOT NULL",
    )?;
    let ports = stmt
        .query_map([profile_id], |row| row.get::<_, u16>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ports)
}

/// Folders of the profile's sessions (repo root, else cwd), for the repo watch set.
///
/// # Errors
/// Returns a SQLite error if the query fails.
pub fn session_folders(conn: &Connection, profile_id: &str) -> Result<Vec<String>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT DISTINCT COALESCE(worktree_path, repo_root, cwd) FROM sessions
         WHERE profile_id = ?1 ORDER BY 1",
    )?;
    let folders = stmt
        .query_map([profile_id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(folders)
}

pub(crate) fn insert_snapshot(
    conn: &Connection,
    snapshot: &InventorySnapshot,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO inventory_snapshots (snapshot_id, agent, profile_id, repo_path, taken_at, items_json,
         errors_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            snapshot.snapshot_id,
            enum_text(snapshot.agent),
            snapshot.profile_id,
            snapshot.repo_path,
            snapshot.taken_at,
            serde_json::to_string(&snapshot.items).map_err(StoreError::Json)?,
            serde_json::to_string(&snapshot.errors).map_err(StoreError::Json)?,
        ],
    )?;
    Ok(())
}

/// The newest snapshot per (agent, profile, repo), filtered by the given keys.
///
/// # Errors
/// Returns a SQLite or JSON error if the query fails.
pub fn latest_snapshots(
    conn: &Connection,
    agent: Option<AgentId>,
    profile_id: Option<&str>,
    repo_path: Option<&str>,
) -> Result<Vec<InventorySnapshot>, StoreError> {
    let agent = agent.map(enum_text);
    let mut stmt = conn.prepare_cached(
        "SELECT snapshot_id, agent, profile_id, repo_path, taken_at, items_json, errors_json
         FROM inventory_snapshots s
         WHERE (?1 IS NULL OR agent = ?1) AND (?2 IS NULL OR profile_id = ?2)
           AND (?3 IS NULL OR repo_path = ?3)
           AND taken_at = (SELECT MAX(taken_at) FROM inventory_snapshots t
                           WHERE t.agent = s.agent AND t.profile_id = s.profile_id
                             AND t.repo_path IS s.repo_path)
         ORDER BY agent, profile_id, repo_path",
    )?;
    let rows = stmt
        .query_map(params![agent, profile_id, repo_path], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(
            |(snapshot_id, agent, profile_id, repo_path, taken_at, items, errors)| {
                Ok(InventorySnapshot {
                    snapshot_id,
                    agent: serde_json::from_value(serde_json::Value::String(agent))
                        .map_err(StoreError::Json)?,
                    profile_id,
                    repo_path,
                    taken_at,
                    items: serde_json::from_str(&items).map_err(StoreError::Json)?,
                    errors: serde_json::from_str(&errors).map_err(StoreError::Json)?,
                })
            },
        )
        .collect()
}
