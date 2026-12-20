use std::path::Path;

use rusqlite::Connection;
use rusqlite_migration::{M, Migrations};

use crate::StoreError;

pub const KNOWN_SCHEMA_VERSION: u32 = 4;

fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(include_str!("../migrations/0001_init.sql")),
        M::up(include_str!("../migrations/0002_handoff_meta_hash.sql")),
        M::up(include_str!("../migrations/0003_quota_gemini_screen.sql")),
        M::up(include_str!("../migrations/0004_profile_agy_adc.sql")),
    ])
}

/// Applies connection PRAGMAs specified in [`10 §2`](../../../docs/10-data-model.md#2-connection-settings).
///
/// # Errors
/// Returns [`StoreError::Sqlite`] if any PRAGMA fails.
pub fn configure_connection(conn: &Connection, read_only: bool) -> Result<(), StoreError> {
    if !read_only {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA wal_autocheckpoint = 1000;",
        )?;
    }
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 2000;
         PRAGMA temp_store = MEMORY;",
    )?;
    Ok(())
}

/// Checks `PRAGMA user_version`, backs up before upgrades, and applies forward-only migrations.
///
/// # Errors
/// Returns [`StoreError::NewerSchema`] if `user_version > KNOWN_SCHEMA_VERSION`, or [`StoreError::Migrate`].
pub fn run_migrations(conn: &mut Connection, db_path: Option<&Path>) -> Result<(), StoreError> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if current > i64::from(KNOWN_SCHEMA_VERSION) {
        return Err(StoreError::NewerSchema {
            found: current,
            max_supported: KNOWN_SCHEMA_VERSION,
        });
    }

    if current > 0
        && current < i64::from(KNOWN_SCHEMA_VERSION)
        && let Some(path) = db_path
        && path.exists()
    {
        backup_before_migration(path, current)?;
    }

    migrations().to_latest(conn)?;
    Ok(())
}

fn backup_before_migration(db_path: &Path, old_version: i64) -> Result<(), StoreError> {
    let base_name = db_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("switchbay.db");
    let backup_path = db_path.with_file_name(format!("{base_name}.bak-{old_version}"));
    std::fs::copy(db_path, &backup_path)?;

    if let Some(parent) = db_path.parent() {
        let prefix = format!("{base_name}.bak-");
        let mut backups: Vec<_> = std::fs::read_dir(parent)?
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
            .collect();
        backups.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
        while backups.len() > 2 {
            let oldest = backups.remove(0);
            let _ = std::fs::remove_file(oldest.path());
        }
    }
    Ok(())
}
