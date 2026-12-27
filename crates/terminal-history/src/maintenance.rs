// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! SQLite memory discipline (task 42; B7/MEM-8 of
//! `docs/spec-memory-budget.md`): bounded WAL via periodic truncate
//! checkpoints, batched backfill with checkpoints between chunks and
//! `PRAGMA shrink_memory` release after checkpoints. All database access stays
//! on the writer thread.

use std::path::Path;

use rusqlite::Connection;

use crate::config::HistoryConfig;
use crate::error::HistoryError;
use crate::output::{write_entry, NewEntry};

/// WAL size threshold above which a truncate checkpoint runs (B7 ~2 MiB).
pub const WAL_CHECKPOINT_THRESHOLD_BYTES: u64 = 2 * 1024 * 1024;

fn wal_path(db_path: &Path) -> std::path::PathBuf {
    let mut path = db_path.as_os_str().to_os_string();
    path.push("-wal");
    std::path::PathBuf::from(path)
}

/// Current `-wal` file size in bytes (0 when absent).
pub fn wal_size_bytes(db_path: &Path) -> u64 {
    std::fs::metadata(wal_path(db_path))
        .map(|m| m.len())
        .unwrap_or(0)
}

/// Truncate-checkpoint the WAL and return its size before and after.
pub fn checkpoint_truncate(conn: &Connection, db_path: &Path) -> Result<(u64, u64), HistoryError> {
    let before = wal_size_bytes(db_path);
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(|error| HistoryError::Sqlite {
            message: error.to_string(),
        })?;
    let after = wal_size_bytes(db_path);
    Ok((before, after))
}

/// Release SQLite page-cache memory after a checkpoint (`PRAGMA
/// shrink_memory`).
pub fn release_memory(conn: &Connection) -> Result<(), HistoryError> {
    conn.execute_batch("PRAGMA shrink_memory;")
        .map_err(|error| HistoryError::Sqlite {
            message: error.to_string(),
        })
}

/// Report from one maintenance pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MaintenanceReport {
    pub checkpointed: bool,
    pub released: bool,
    pub wal_before: u64,
    pub wal_after: u64,
}

/// Periodic maintenance: when the WAL exceeds `threshold_bytes`, run a
/// truncate checkpoint and release SQLite memory. Returns what was done.
pub fn periodic_maintenance(
    conn: &Connection,
    db_path: &Path,
    threshold_bytes: u64,
) -> Result<MaintenanceReport, HistoryError> {
    let before = wal_size_bytes(db_path);
    if before < threshold_bytes {
        return Ok(MaintenanceReport {
            checkpointed: false,
            released: false,
            wal_before: before,
            wal_after: before,
        });
    }
    let (_, after) = checkpoint_truncate(conn, db_path)?;
    release_memory(conn)?;
    Ok(MaintenanceReport {
        checkpointed: true,
        released: true,
        wal_before: before,
        wal_after: after,
    })
}

/// Stats from a batched backfill.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BackfillStats {
    pub inserted: u64,
    pub coalesced: u64,
    pub batches: u64,
    pub checkpoints: u64,
    pub peak_wal_bytes: u64,
}

/// Insert `entries` in transactions of `batch_size` rows, running a WAL
/// truncate checkpoint between batches whenever the WAL reaches the
/// configured threshold (B7 bounded WAL, HIST-15 chunked writes). Returns the
/// backfill stats including the peak WAL size observed.
pub fn backfill_batched(
    conn: &Connection,
    db_path: &Path,
    config: &HistoryConfig,
    entries: &[NewEntry],
    wal_threshold_bytes: u64,
) -> Result<BackfillStats, HistoryError> {
    let batch_size = config.batch_entries.max(1);
    let mut stats = BackfillStats::default();
    let mut last_by_pane: std::collections::HashMap<
        String,
        (i64, crate::EntryKind, [u8; 32], i64),
    > = std::collections::HashMap::new();
    for chunk in entries.chunks(batch_size) {
        conn.execute_batch("BEGIN IMMEDIATE;")
            .map_err(|error| HistoryError::Sqlite {
                message: error.to_string(),
            })?;
        for entry in chunk {
            let last = last_by_pane.get(&entry.pane_id).copied();
            match write_entry(conn, config, entry, last) {
                Ok((outcome, id, kind, hash, mono)) => {
                    match outcome {
                        crate::InsertOutcome::Inserted(_) => stats.inserted += 1,
                        crate::InsertOutcome::Coalesced(..) => stats.coalesced += 1,
                    }
                    last_by_pane.insert(entry.pane_id.clone(), (id, kind, hash, mono));
                }
                Err(error) => {
                    let _ = conn.execute_batch("ROLLBACK;");
                    return Err(error);
                }
            }
        }
        conn.execute_batch("COMMIT;")
            .map_err(|error| HistoryError::Sqlite {
                message: error.to_string(),
            })?;
        stats.batches += 1;
        let wal = wal_size_bytes(db_path);
        stats.peak_wal_bytes = stats.peak_wal_bytes.max(wal);
        if wal >= wal_threshold_bytes {
            let _ = checkpoint_truncate(conn, db_path)?;
            let _ = release_memory(conn);
            stats.checkpoints += 1;
        }
    }
    let wal = wal_size_bytes(db_path);
    stats.peak_wal_bytes = stats.peak_wal_bytes.max(wal);
    Ok(stats)
}
