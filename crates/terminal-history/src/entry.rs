// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! History entry model (`docs/spec-history-index.md` §3).

/// Kind of history entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    /// A command line entered by the user.
    Command,
    /// An opt-in completed logical output line.
    Output,
}

impl EntryKind {
    /// Database representation used by the `kind` CHECK constraint.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Output => "output",
        }
    }
}

/// One persisted history row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    /// Global monotonic row id.
    pub id: i64,
    /// Stable pane identifier (MP-1).
    pub pane_id: String,
    /// Tab/workspace session identifier.
    pub session_id: String,
    /// Optional window identifier.
    pub window_id: Option<String>,
    /// Entry kind.
    pub kind: EntryKind,
    /// Latest occurrence, fixed-width UTC RFC3339 with milliseconds.
    pub ts_utc: String,
    /// First occurrence for coalesced duplicates.
    pub first_ts_utc: String,
    /// Same-pane/process ordering only (never compared across panes).
    pub ts_mono_ns: i64,
    /// Per-pane monotonic sequence number.
    pub seq: i64,
    /// Entry text (redacted, bounded per kind).
    pub text: String,
    /// Working directory when known.
    pub cwd: Option<String>,
    /// Exit code for commands when known.
    pub exit_code: Option<i64>,
    /// Command duration in milliseconds when known.
    pub duration_ms: Option<i64>,
    /// 32-byte SHA-256 of the normalized text.
    pub text_hash: [u8; 32],
    /// Pane title when known.
    pub pane_title: Option<String>,
    /// Coalesced duplicate count.
    pub dup_count: u32,
    /// Pane close time, nullable.
    pub closed_at: Option<String>,
}
