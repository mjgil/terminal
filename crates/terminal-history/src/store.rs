// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! `HistoryStore` handle and its bounded writer queue types.
//!
//! Task 2 only scaffolds the handle; the writer thread, schema creation and
//! query execution are implemented by the history tasks.

use std::path::{Path, PathBuf};

use crate::config::HistoryConfig;
use crate::error::HistoryError;

/// Handle to the local history store. Database work runs on its writer thread;
/// callers interact through a bounded channel.
#[derive(Debug)]
pub struct HistoryStore {
    path: PathBuf,
    config: HistoryConfig,
    conn: rusqlite::Connection,
    /// Set when a corrupt database was quarantined at open (HIST-15).
    pub recovered_from: Option<PathBuf>,
}

impl HistoryStore {
    /// Open or create the history store at `path` with `config`, applying the
    /// schema v1 pragmas, migrations, startup WAL truncate and corrupt-DB
    /// quarantine (task 20).
    pub fn open(path: impl AsRef<Path>, config: HistoryConfig) -> Result<Self, HistoryError> {
        let path = path.as_ref().to_path_buf();
        let (conn, recovered_from) = crate::schema::open_with_recovery(&path)?;
        Ok(Self {
            path,
            config,
            conn,
            recovered_from,
        })
    }

    /// Borrow the SQLite connection (writer-side tests and future tasks).
    pub fn connection(&self) -> &rusqlite::Connection {
        &self.conn
    }

    /// Mutable connection access for writer-side insert/query tasks.
    pub fn connection_mut(&mut self) -> &mut rusqlite::Connection {
        &mut self.conn
    }

    /// Path of the SQLite database file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Effective configuration.
    pub fn config(&self) -> &HistoryConfig {
        &self.config
    }
}
