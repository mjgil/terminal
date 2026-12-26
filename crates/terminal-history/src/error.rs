// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Custom error enum for the history store (no `anyhow`; the SQLite
//! connection stays on the writer thread).

use std::fmt;

/// Errors returned by `terminal-history` APIs.
#[derive(Debug)]
pub enum HistoryError {
    /// Underlying SQLite failure.
    Sqlite {
        /// SQLite error message.
        message: String,
    },
    /// Filesystem failure opening/renaming the database or its directory.
    Io {
        /// Underlying I/O error message.
        message: String,
    },
    /// The database schema version is newer than this build supports.
    NewerSchema {
        /// `PRAGMA user_version` found in the database.
        found: i64,
        /// Newest schema version this build understands.
        supported: i64,
    },
    /// The database was corrupt and has been moved aside (HIST-15).
    Corrupt {
        /// Path the corrupt database was renamed to.
        renamed_to: String,
    },
    /// The bounded writer queue is full and the entry was dropped (B5).
    QueueFull,
    /// The writer thread is gone (shutdown or panic).
    Closed,
    /// A search query could not be parsed or executed.
    Query {
        /// Human-readable reason.
        message: String,
    },
    /// The operation is not implemented in this scaffold yet.
    Unimplemented(&'static str),
}

impl fmt::Display for HistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite { message } => write!(f, "history database error: {message}"),
            Self::Io { message } => write!(f, "history I/O error: {message}"),
            Self::NewerSchema { found, supported } => write!(
                f,
                "history database schema {found} is newer than supported version {supported}"
            ),
            Self::Corrupt { renamed_to } => {
                write!(f, "corrupt history database moved to {renamed_to}")
            }
            Self::QueueFull => write!(f, "history writer queue is full"),
            Self::Closed => write!(f, "history writer is closed"),
            Self::Query { message } => write!(f, "invalid history query: {message}"),
            Self::Unimplemented(what) => write!(f, "{what} is not implemented yet"),
        }
    }
}

impl std::error::Error for HistoryError {}

impl From<rusqlite::Error> for HistoryError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite {
            message: error.to_string(),
        }
    }
}

impl From<std::io::Error> for HistoryError {
    fn from(error: std::io::Error) -> Self {
        Self::Io {
            message: error.to_string(),
        }
    }
}
