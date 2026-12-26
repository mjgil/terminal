// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! History configuration and bounds (privacy defaults per
//! `docs/spec-history-index.md` and B5/B6/B7 of `docs/spec-memory-budget.md`).

/// Configuration for the history store.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryConfig {
    /// Master switch; when false nothing is captured or queried.
    pub enabled: bool,
    /// Output capture is opt-in and defaults to **off** (HIST-2).
    pub store_output: bool,
    /// Command lines are truncated to this many bytes with a marker (HIST-1).
    pub command_max_bytes: usize,
    /// Output history entries are truncated to this many bytes with a marker;
    /// the display grid is never truncated (HIST-2).
    pub output_line_max_bytes: usize,
    /// Write-time dedup window for `(pane_id, kind, text_hash)` (HIST-5).
    pub dedup_window_ms: u64,
    /// Per-pane entry cap (HIST-16).
    pub max_entries_per_pane: usize,
    /// Per-pane byte cap on UTF-8 text (HIST-16).
    pub max_bytes_per_pane: usize,
    /// Global database target in bytes (B6, HIST-17).
    pub max_db_bytes: u64,
    /// Prune output rows before command rows for the same pane (HIST-16).
    pub keep_commands: bool,
    /// Optional age-based pruning for closed/inactive panes; 0 = off (HIST-19).
    pub max_age_days: u32,
    /// Bounded writer queue entry count (B5).
    pub queue_max_entries: usize,
    /// Bounded writer queue byte budget (B5).
    pub queue_max_bytes: usize,
    /// SQLite page cache in KiB (B7: 8 MiB page cache).
    pub cache_kib: i64,
    /// Batch size for writer transactions (HIST-15).
    pub batch_entries: usize,
    /// Flush interval in milliseconds (HIST-15).
    pub flush_ms: u64,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            store_output: false,
            command_max_bytes: 16 * 1024,
            output_line_max_bytes: 64 * 1024,
            dedup_window_ms: 1_000,
            max_entries_per_pane: 50_000,
            max_bytes_per_pane: 8 * 1024 * 1024,
            max_db_bytes: 128 * 1024 * 1024,
            keep_commands: true,
            max_age_days: 0,
            queue_max_entries: 4_096,
            queue_max_bytes: 2 * 1024 * 1024,
            cache_kib: 8 * 1024,
            batch_entries: 256,
            flush_ms: 250,
        }
    }
}
