// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Retention, pruning and the DB cap (task 26; HIST-16..HIST-20 of
//! `docs/spec-history-index.md`, B6/MEM-8/MEM-9 of
//! `docs/spec-memory-budget.md`).
//!
//! Deletes always follow the FK-safe order entries → orphan panes → orphan
//! sessions under `ON DELETE RESTRICT`, run in ~10k-row chunks with a
//! `wal_checkpoint(PASSIVE)` between chunks, and never run on the UI thread
//! (the app calls this from the writer/idle path). The active pane is
//! protected from global/age pruning unless its own per-pane cap forces it.

use std::path::Path;

use rusqlite::Connection;

use crate::config::HistoryConfig;
use crate::error::HistoryError;

/// Number of rows deleted per retention chunk before a checkpoint (HIST-15).
pub const RETENTION_CHUNK_ROWS: usize = 10_000;

/// Maximum time spent flushing queued entries at shutdown (HIST-15).
pub const SHUTDOWN_FLUSH_MS: u64 = 500;

/// Counters produced by a retention pass (MEM-9/MEM-10).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RetentionStats {
    pub pruned_entries: u64,
    pub pruned_panes: u64,
    pub pruned_sessions: u64,
    pub chunks: u64,
}

impl RetentionStats {
    /// Whether anything was pruned.
    pub fn pruned_anything(&self) -> bool {
        self.pruned_entries > 0 || self.pruned_panes > 0 || self.pruned_sessions > 0
    }
}

fn sqlite(error: rusqlite::Error) -> HistoryError {
    HistoryError::Sqlite {
        message: error.to_string(),
    }
}

fn checkpoint(conn: &Connection) {
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
}

/// Delete up to `limit` oldest row ids matching `sql`, in chunks with a
/// checkpoint between chunks. Adds the deleted row count to `stats`.
fn delete_in_chunks(
    conn: &Connection,
    sql: &str,
    bind: &str,
    limit: usize,
    stats: &mut RetentionStats,
) -> Result<usize, HistoryError> {
    let mut deleted = 0usize;
    let mut remaining = limit;
    while remaining > 0 {
        let take = remaining.min(RETENTION_CHUNK_ROWS);
        let statement = format!(
            "DELETE FROM history_entries WHERE id IN (SELECT id FROM history_entries WHERE {sql} ORDER BY ts_utc ASC, id ASC LIMIT ?2)"
        );
        let changed = conn
            .execute(&statement, rusqlite::params![bind, take as i64])
            .map_err(sqlite)?;
        stats.chunks += 1;
        deleted += changed;
        remaining = remaining.saturating_sub(changed);
        checkpoint(conn);
        if changed == 0 {
            break;
        }
    }
    stats.pruned_entries += deleted as u64;
    Ok(deleted)
}

fn count_where(conn: &Connection, sql: &str, bind: &str) -> Result<usize, HistoryError> {
    let count: i64 = conn
        .query_row(sql, [bind], |row| row.get(0))
        .map_err(sqlite)?;
    Ok(count.max(0) as usize)
}

/// HIST-16: per-pane retention (entries or text bytes, whichever first).
/// When `keep_commands` is true, output rows are pruned before command rows.
pub fn prune_pane(
    conn: &Connection,
    pane_id: &str,
    max_entries: usize,
    max_bytes: usize,
    keep_commands: bool,
    stats: &mut RetentionStats,
) -> Result<usize, HistoryError> {
    let mut total_deleted = 0usize;
    // Enforce the byte cap: sum(length(text)) over the pane.
    let bytes: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(length(CAST(text AS BLOB))), 0) FROM history_entries WHERE pane_id = ?1",
            [pane_id],
            |row| row.get(0),
        )
        .map_err(sqlite)?;
    let count = count_where(
        conn,
        "SELECT COUNT(*) FROM history_entries WHERE pane_id = ?1",
        pane_id,
    )?;
    let mut excess_rows = count.saturating_sub(max_entries);
    let excess_bytes = (bytes as usize).saturating_sub(max_bytes);
    if excess_rows == 0 && excess_bytes == 0 {
        return Ok(0);
    }
    if excess_bytes > 0 {
        // Delete oldest rows until the byte sum is within the cap.
        let mut deleted_bytes = 0usize;
        let mut stmt = conn
            .prepare(
                "SELECT id, length(CAST(text AS BLOB)), kind FROM history_entries WHERE pane_id = ?1 ORDER BY ts_utc ASC, id ASC",
            )
            .map_err(sqlite)?;
        let rows: Vec<(i64, i64, String)> = stmt
            .query_map([pane_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(sqlite)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sqlite)?;
        // Prefer deleting output rows first when keep_commands.
        let order: Vec<&(i64, i64, String)> = if keep_commands {
            rows.iter()
                .filter(|(_, _, kind)| kind == "output")
                .chain(rows.iter().filter(|(_, _, kind)| kind == "command"))
                .collect()
        } else {
            rows.iter().collect()
        };
        for (id, len, _) in order {
            if deleted_bytes >= excess_bytes {
                break;
            }
            let changed = conn
                .execute("DELETE FROM history_entries WHERE id = ?1", [id])
                .map_err(sqlite)?;
            if changed > 0 {
                deleted_bytes += *len as usize;
                total_deleted += 1;
                excess_rows = excess_rows.saturating_sub(1);
            }
        }
        stats.pruned_entries += total_deleted as u64;
        checkpoint(conn);
    }
    if excess_rows > 0 {
        // Row-count cap: delete the oldest entries; when keep_commands is set,
        // output rows go first.
        let sql = if keep_commands {
            "pane_id = ?1 AND kind = 'output'"
        } else {
            "pane_id = ?1"
        };
        let deleted = delete_in_chunks(conn, sql, pane_id, excess_rows, stats)?;
        total_deleted += deleted;
        let remaining_excess = excess_rows.saturating_sub(deleted);
        if remaining_excess > 0 && keep_commands {
            let deleted_commands = delete_in_chunks(
                conn,
                "pane_id = ?1 AND kind = 'command'",
                pane_id,
                remaining_excess,
                stats,
            )?;
            total_deleted += deleted_commands;
        }
    }
    let _ = excess_bytes;
    Ok(total_deleted)
}

/// Delete up to `limit` oldest entries belonging to closed panes (active pane
/// excluded), in chunks with a checkpoint.
fn delete_closed_pane_chunk(
    conn: &Connection,
    active_pane: &str,
    limit: usize,
    stats: &mut RetentionStats,
) -> Result<usize, HistoryError> {
    let changed = conn
        .execute(
            "DELETE FROM history_entries WHERE id IN (SELECT id FROM history_entries WHERE pane_id IN (SELECT pane_id FROM panes WHERE closed_at IS NOT NULL) AND pane_id <> ?1 ORDER BY ts_utc ASC, id ASC LIMIT ?2)",
            rusqlite::params![active_pane, limit as i64],
        )
        .map_err(sqlite)?;
    stats.chunks += 1;
    stats.pruned_entries += changed as u64;
    if changed > 0 {
        checkpoint(conn);
    }
    Ok(changed)
}

/// Delete up to `limit` oldest entries belonging to inactive sessions
/// (`session_id <> active_session`).
fn delete_session_chunk(
    conn: &Connection,
    active_session: &str,
    limit: usize,
    stats: &mut RetentionStats,
) -> Result<usize, HistoryError> {
    let changed = conn
        .execute(
            "DELETE FROM history_entries WHERE id IN (SELECT id FROM history_entries WHERE session_id <> ?1 ORDER BY ts_utc ASC, id ASC LIMIT ?2)",
            rusqlite::params![active_session, limit as i64],
        )
        .map_err(sqlite)?;
    stats.chunks += 1;
    stats.pruned_entries += changed as u64;
    if changed > 0 {
        checkpoint(conn);
    }
    Ok(changed)
}

/// Delete orphan panes (no remaining entries, closed) and then orphan
/// sessions (no remaining panes), in the FK-safe order (HIST-12).
pub fn prune_orphans(conn: &Connection, stats: &mut RetentionStats) -> Result<(), HistoryError> {
    let panes = conn
        .execute(
            "DELETE FROM panes WHERE closed_at IS NOT NULL AND NOT EXISTS (SELECT 1 FROM history_entries WHERE history_entries.pane_id = panes.pane_id)",
            [],
        )
        .map_err(sqlite)?;
    stats.pruned_panes += panes as u64;
    let sessions = conn
        .execute(
            "DELETE FROM sessions WHERE closed_at IS NOT NULL AND NOT EXISTS (SELECT 1 FROM panes WHERE panes.session_id = sessions.session_id)",
            [],
        )
        .map_err(sqlite)?;
    stats.pruned_sessions += sessions as u64;
    Ok(())
}

fn database_size(db_path: &Path) -> u64 {
    let mut total = std::fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    for suffix in ["-wal", "-shm"] {
        let mut side = db_path.as_os_str().to_os_string();
        side.push(suffix);
        total += std::fs::metadata(std::path::PathBuf::from(side))
            .map(|m| m.len())
            .unwrap_or(0);
    }
    total
}

/// HIST-17: global DB cap. When the on-disk database (DB + WAL) exceeds
/// `max_db_bytes`, delete the oldest entries from closed panes first, then
/// from inactive sessions, never from the active pane, then prune orphans.
/// Returns the number of entries deleted.
pub fn prune_global(
    conn: &Connection,
    db_path: &Path,
    max_db_bytes: u64,
    active_pane: &str,
    active_session: &str,
    stats: &mut RetentionStats,
) -> Result<usize, HistoryError> {
    let mut total = 0usize;
    let mut guard = 0;
    while database_size(db_path) > max_db_bytes && guard < 1_000 {
        guard += 1;
        // Closed panes first (oldest entries, active pane protected).
        let deleted = delete_closed_pane_chunk(conn, active_pane, RETENTION_CHUNK_ROWS, stats)?;
        total += deleted;
        if deleted > 0 {
            prune_orphans(conn, stats)?;
            let _ = active_session;
            continue;
        }
        // Then inactive sessions (not the current session).
        let inactive = delete_session_chunk(conn, active_session, RETENTION_CHUNK_ROWS, stats)?;
        total += inactive;
        if inactive > 0 {
            prune_orphans(conn, stats)?;
            continue;
        }
        break;
    }
    Ok(total)
}

/// HIST-19: optional age-based pruning for closed/inactive panes. Entries
/// older than `cutoff_ts_utc` (fixed-width UTC) are deleted; the active pane
/// is protected.
pub fn prune_aged(
    conn: &Connection,
    cutoff_ts_utc: &str,
    active_pane: &str,
    stats: &mut RetentionStats,
) -> Result<usize, HistoryError> {
    let mut total = 0usize;
    loop {
        let changed = conn
            .execute(
                "DELETE FROM history_entries WHERE id IN (SELECT id FROM history_entries WHERE ts_utc < ?1 AND pane_id <> ?2 ORDER BY ts_utc ASC, id ASC LIMIT ?3)",
                rusqlite::params![cutoff_ts_utc, active_pane, RETENTION_CHUNK_ROWS as i64],
            )
            .map_err(sqlite)?;
        stats.chunks += 1;
        stats.pruned_entries += changed as u64;
        total += changed;
        if changed > 0 {
            checkpoint(conn);
        }
        if changed < RETENTION_CHUNK_ROWS {
            break;
        }
    }
    if total > 0 {
        prune_orphans(conn, stats)?;
    }
    Ok(total)
}

/// Run all retention steps in order (HIST-16, HIST-17, HIST-19) for the
/// current active pane/session. Triggers are startup (= this call at open),
/// idle, and threshold crossings in the app loop.
pub fn run_retention(
    conn: &Connection,
    config: &HistoryConfig,
    db_path: &Path,
    active_pane: &str,
    active_session: &str,
    cutoff_ts_utc: Option<&str>,
) -> Result<RetentionStats, HistoryError> {
    let mut stats = RetentionStats::default();
    // Per-pane caps for every pane.
    let panes: Vec<String> = conn
        .prepare("SELECT pane_id FROM panes")
        .map_err(sqlite)?
        .query_map([], |row| row.get(0))
        .map_err(sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sqlite)?;
    for pane in panes {
        prune_pane(
            conn,
            &pane,
            config.max_entries_per_pane,
            config.max_bytes_per_pane,
            config.keep_commands,
            &mut stats,
        )?;
    }
    prune_global(
        conn,
        db_path,
        config.max_db_bytes,
        active_pane,
        active_session,
        &mut stats,
    )?;
    if config.max_age_days > 0 {
        if let Some(cutoff) = cutoff_ts_utc {
            prune_aged(conn, cutoff, active_pane, &mut stats)?;
        }
    }
    Ok(stats)
}

/// Retention triggered from the writer thread after a batch (idle/threshold
/// hook). Runs the same policy; callers pass the current context.
pub fn retention_after_write(
    conn: &Connection,
    config: &HistoryConfig,
    db_path: &Path,
    active_pane: &str,
    active_session: &str,
) -> Result<RetentionStats, HistoryError> {
    run_retention(conn, config, db_path, active_pane, active_session, None)
}
