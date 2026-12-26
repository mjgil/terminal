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
}

impl HistoryStore {
    /// Open or create the history store at `path` with `config`.
    pub fn open(path: impl AsRef<Path>, config: HistoryConfig) -> Result<Self, HistoryError> {
        let path = path.as_ref().to_path_buf();
        Ok(Self { path, config })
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
