#![forbid(unsafe_code)]

//! SQLite persistence, migrations, batched writer, retention, and secret redaction.

pub mod handoffs;
pub mod migrate;
pub mod observe;
pub mod queries;
pub mod redact;
pub mod retention;
pub mod writer;

use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OpenFlags};
use thiserror::Error;

use crate::migrate::{configure_connection, run_migrations};
use crate::redact::Redactor;
pub use crate::writer::{StoreWriter, WriteOp};

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] rusqlite_migration::Error),
    #[error("database is from a newer Switchbay (version {found}, supported {max_supported})")]
    NewerSchema { found: i64, max_supported: u32 },
    #[error("store writer channel closed")]
    ChannelClosed,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("redaction regex error: {0}")]
    Regex(#[from] regex::Error),
    #[error("JSON error: {0}")]
    Json(serde_json::Error),
}

/// Pooled read-only connection wrapper returned by [`Store::read_conn`].
pub struct ReadConn {
    conn: Option<Connection>,
    pool: Arc<Mutex<Vec<Connection>>>,
}

impl std::ops::Deref for ReadConn {
    type Target = Connection;
    fn deref(&self) -> &Self::Target {
        self.conn.as_ref().expect("connection present until drop")
    }
}

impl Drop for ReadConn {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take()
            && let Ok(mut guard) = self.pool.lock()
        {
            guard.push(conn);
        }
    }
}

/// Switchbay SQLite store: one batched writer thread + two read-only connections.
pub struct Store {
    writer: StoreWriter,
    read_pool: Arc<Mutex<Vec<Connection>>>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl Store {
    /// Opens (or creates) `db_path`, applies WAL PRAGMAs, runs migrations, and starts the writer.
    ///
    /// # Errors
    /// Returns [`StoreError`] if opening, configuring, or migrating the database fails.
    pub fn open(db_path: &Path) -> Result<Self, StoreError> {
        Self::open_with_patterns(db_path, &[])
    }

    /// Opens `db_path` with custom user redaction regex patterns.
    ///
    /// # Errors
    /// Returns [`StoreError`] if opening, migrating, or compiling regexes fails.
    pub fn open_with_patterns(
        db_path: &Path,
        user_redact_patterns: &[String],
    ) -> Result<Self, StoreError> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let redactor = Redactor::new(user_redact_patterns)?;
        let mut write_conn = Connection::open(db_path)?;
        configure_connection(&write_conn, false)?;
        run_migrations(&mut write_conn, Some(db_path))?;

        let mut ro_conns = Vec::with_capacity(2);
        for _ in 0..2 {
            let ro = Connection::open_with_flags(
                db_path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            configure_connection(&ro, true)?;
            ro_conns.push(ro);
        }

        let writer = StoreWriter::spawn(write_conn, redactor);
        Ok(Self {
            writer,
            read_pool: Arc::new(Mutex::new(ro_conns)),
        })
    }

    /// Returns a cloneable async handle to the batched writer.
    #[must_use]
    pub fn writer(&self) -> StoreWriter {
        self.writer.clone()
    }

    /// Checks out a read-only SQLite connection from the pool.
    ///
    /// # Errors
    /// Returns [`StoreError::ChannelClosed`] if the pool lock is poisoned or empty.
    pub fn read_conn(&self) -> Result<ReadConn, StoreError> {
        let mut guard = self
            .read_pool
            .lock()
            .map_err(|_| StoreError::ChannelClosed)?;
        let conn = guard.pop().ok_or(StoreError::ChannelClosed)?;
        Ok(ReadConn {
            conn: Some(conn),
            pool: Arc::clone(&self.read_pool),
        })
    }
}
