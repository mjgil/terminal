// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! `terminal-history` owns the local SQLite (WAL + FTS5) history index for
//! per-pane and global command/output history, as specified in
//! `docs/spec-history-index.md` and `docs/spec-memory-budget.md`.
//!
//! Privacy default: command capture is on (redacted, local-only) and output
//! capture is **off** (`HistoryConfig::store_output = false`). All database
//! work runs on the writer thread owned by `HistoryStore`; callers hold only a
//! bounded sender.
//!
//! This module tree is the scaffolding delivered by task 2. Dedup/time-stamp
//! hashing, schema/migrations, tiered queries, retention, recovery and the
//! bounded writer queue are filled in by the history tasks (see
//! `docs/task-list-2026-12-26-r2.md`).

mod capture;
mod config;
mod entry;
mod error;
mod maintenance;
mod ordering;
mod output;
mod privacy;
mod query;
mod retention;
mod schema;
mod search;
mod store;
mod writer;

pub use capture::{
    format_ts_utc, normalized_hash, now_epoch_ms, prepare_command, truncate_with_marker,
    CaptureContext, CapturedCommand, CommandCapture, CommandRecord, PromptMarkKind, TextPolicy,
    TRUNCATION_MARKER,
};
pub use config::HistoryConfig;
pub use entry::{EntryKind, HistoryEntry};
pub use error::HistoryError;
pub use maintenance::{
    backfill_batched, checkpoint_truncate, periodic_maintenance, release_memory, wal_size_bytes,
    BackfillStats, MaintenanceReport, WAL_CHECKPOINT_THRESHOLD_BYTES,
};
pub use ordering::{count_entries, fts_query, latest_entry_id, run_query, Cursor, Tier};
pub use output::{
    output_entry, prepare_output, should_coalesce, write_entry, InsertOutcome, NewEntry,
    OutputCapture,
};
pub use privacy::{
    clear_history, default_exclude_patterns, default_policy, default_private_config,
    default_redactions, error_mentions_text, unix_mode, HistoryDiagnostics,
};
pub use query::{HistoryPage, HistoryQuery, HistoryScope};
pub use retention::{
    prune_aged, prune_global, prune_orphans, prune_pane, retention_after_write, run_retention,
    RetentionStats, RETENTION_CHUNK_ROWS, SHUTDOWN_FLUSH_MS,
};
pub use schema::{
    apply_pragmas, default_config_dir, default_db_path, default_db_path_under, ensure_schema,
    open_with_recovery, quarantine_corrupt, truncate_wal, SCHEMA_V1, SCHEMA_VERSION,
};
pub use search::{
    like_pattern, sanitize_fts_query, search_now, SearchResponse, SearchWorker, SEARCH_BUDGET_MS,
    SEARCH_DEBOUNCE_MS, SEARCH_RESULT_LIMIT,
};
pub use store::HistoryStore;
pub use writer::{
    HistoryWriter, QueueCounters, QueuedEntry, WriterQueue, QUEUE_MAX_BYTES, QUEUE_MAX_ENTRIES,
};

/// Normalize history text for hashing and dedup (HIST-5): strip trailing
/// `\r`, spaces and tabs, keeping internal whitespace and case.
pub fn normalize_text(text: &str) -> &str {
    text.trim_end_matches(['\r', ' ', '\t'])
}

/// 32-byte SHA-256 of the normalized UTF-8 text (HIST-5).
pub fn text_hash(text: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(normalize_text(text).as_bytes());
    hasher.finalize().into()
}
