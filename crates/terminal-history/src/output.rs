// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Opt-in output capture and write-time coalescing (task 22, HIST-2/HIST-5/
//! HIST-6 of `docs/spec-history-index.md`).
//!
//! Output capture defaults **off** (`HistoryConfig::store_output = false`).
//! When enabled, only finalized LF-terminated logical lines commit an
//! `output` entry (with a bounded partial-line snapshot on idle/close), the
//! echoed command line and the OSC 133 command window are suppressed, CR
//! progress rewrites collapse into one entry, and alternate-screen output is
//! ignored. History entries are truncated to `output_line_max_bytes` (64 KiB)
//! with a marker; the display grid/scrollback are never truncated.
//!
//! Write-time coalescing: when a new entry has the same
//! `(pane_id, kind, text_hash)` as the *last* entry for that pane within
//! `dedup_window_ms` (default 1000 ms), the existing row is updated instead of
//! inserting a new row (`ts_utc`/`ts_mono_ns` to the latest occurrence,
//! `dup_count += 1`, `first_ts_utc` and `seq` kept).

use crate::capture::{format_ts_utc, truncate_with_marker, TextPolicy};
use crate::config::HistoryConfig;
use crate::entry::EntryKind;
use crate::{normalize_text, text_hash};

/// Output-capture state for one pane.
#[derive(Debug, Clone, Default)]
pub struct OutputCapture {
    /// Current unfinished logical line (CR rewrites replace it).
    line: String,
    /// Last submitted command text for echo suppression.
    last_command: Option<String>,
    /// Command window opened by OSC 133 `C` and closed by `D`.
    in_command_window: bool,
    /// Pane is on the alternate screen (no output capture there).
    alt_screen: bool,
}

impl OutputCapture {
    /// New capture state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Remember the last submitted command for echo suppression.
    pub fn set_last_command(&mut self, command: Option<&str>) {
        self.last_command = command.map(str::to_string);
    }

    /// OSC 133 `C`: the next output is the command echo; suppress it.
    pub fn command_window_started(&mut self) {
        self.in_command_window = true;
    }

    /// OSC 133 `D`: the command window is over.
    pub fn command_window_ended(&mut self) {
        self.in_command_window = false;
    }

    /// Alternate-screen switch (`?47`/`?1047`/`?1049`): output capture is
    /// disabled while active (HIST-2).
    pub fn set_alt_screen(&mut self, active: bool) {
        self.alt_screen = active;
        if active {
            self.line.clear();
        }
    }

    /// Feed one completed logical line (already finalized by LF). Returns the
    /// line to store, or `None` when suppressed (echo, command window, or
    /// alternate screen).
    pub fn finalized_line(&mut self, line: &str) -> Option<String> {
        if self.alt_screen || self.in_command_window {
            return None;
        }
        let candidate = line.trim_end_matches(['\r', '\n']).to_string();
        if candidate.trim().is_empty() {
            return None;
        }
        // Suppress the echoed command line that duplicates the last submitted
        // command (HIST-2).
        if let Some(command) = &self.last_command {
            if normalize_text(&candidate) == normalize_text(command) {
                return None;
            }
        }
        Some(candidate)
    }

    /// CR progress/prompt rewrite: replace the unfinished line rather than
    /// emitting one entry per redraw.
    pub fn rewrite_line(&mut self, segment: &str) {
        self.line.clear();
        self.line.push_str(segment.trim_end_matches(['\r', '\n']));
    }

    /// Append text to the unfinished line.
    pub fn append(&mut self, text: &str) {
        self.line.push_str(text);
    }

    /// Bounded partial-line snapshot on pane idle/close (HIST-2): returns the
    /// unfinished line, truncated to `output_line_max_bytes` with a marker.
    pub fn partial_snapshot(&mut self, config: &HistoryConfig) -> Option<String> {
        if self.alt_screen || self.in_command_window {
            return None;
        }
        let text = self.line.trim_end().to_string();
        if text.is_empty() {
            return None;
        }
        self.line.clear();
        Some(truncate_with_marker(&text, config.output_line_max_bytes))
    }

    /// Whether output capture would store anything for this pane.
    pub fn is_capturing(&self) -> bool {
        !self.alt_screen && !self.in_command_window
    }
}

/// Prepare an output history entry (no storage). Returns `None` when capture
/// is disabled or the line is excluded.
pub fn prepare_output(
    config: &HistoryConfig,
    policy: &TextPolicy,
    line: &str,
) -> Option<(String, [u8; 32])> {
    if !config.enabled || !config.store_output {
        return None;
    }
    let redacted = policy.redact(line);
    if policy.is_excluded(&redacted) {
        return None;
    }
    // The 64 KiB cap applies to the history entry only; the display grid is
    // never truncated by it.
    let text = truncate_with_marker(&redacted, config.output_line_max_bytes);
    if text.trim().is_empty() {
        return None;
    }
    let hash = text_hash(&text);
    Some((text, hash))
}

/// A record ready for the writer (command or output).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    pub pane_id: String,
    pub session_id: String,
    pub kind: EntryKind,
    pub text: String,
    pub cwd: Option<String>,
    pub exit_code: Option<i64>,
    pub duration_ms: Option<i64>,
    pub ts_utc: String,
    pub first_ts_utc: String,
    pub ts_mono_ns: i64,
    pub seq: i64,
    pub text_hash: [u8; 32],
}

/// Result of a writer insert with coalescing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertOutcome {
    /// A new row was inserted (row id).
    Inserted(i64),
    /// Coalesced into the existing last row (row id, new dup_count).
    Coalesced(i64, u32),
}

/// Whether a new entry should coalesce into `last` (HIST-5): same pane, kind
/// and text hash, and within `dedup_window_ms` using same-pane `ts_mono_ns`
/// (falling back to wall clock when monotonic deltas are unavailable).
pub fn should_coalesce(
    last: &(EntryKind, [u8; 32], i64),
    entry: &NewEntry,
    dedup_window_ms: u64,
) -> bool {
    if last.0 != entry.kind || last.1 != entry.text_hash {
        return false;
    }
    let delta_ns = entry.ts_mono_ns.saturating_sub(last.2);
    if delta_ns < 0 {
        // Clock went backwards: treat as outside the window.
        return false;
    }
    (delta_ns as u64) / 1_000_000 <= dedup_window_ms
}

/// Apply write-time coalescing or insert into the store (HIST-5).
/// `last` is the last row for the pane as `(kind, text_hash, ts_mono_ns)` with
/// its row id; callers pass the result of the previous insert/query.
pub fn write_entry(
    conn: &rusqlite::Connection,
    config: &HistoryConfig,
    entry: &NewEntry,
    last: Option<(i64, EntryKind, [u8; 32], i64)>,
) -> Result<(InsertOutcome, i64, EntryKind, [u8; 32], i64), crate::HistoryError> {
    let sqlite = |error: rusqlite::Error| crate::HistoryError::Sqlite {
        message: error.to_string(),
    };
    if let Some((row_id, kind, hash, mono)) = last {
        if should_coalesce(&(kind, hash, mono), entry, config.dedup_window_ms) {
            conn.execute(
                "UPDATE history_entries SET ts_utc = ?1, ts_mono_ns = ?2, dup_count = dup_count + 1 WHERE id = ?3",
                rusqlite::params![entry.ts_utc, entry.ts_mono_ns, row_id],
            )
            .map_err(sqlite)?;
            let dup: u32 = conn
                .query_row(
                    "SELECT dup_count FROM history_entries WHERE id = ?1",
                    [row_id],
                    |row| row.get(0),
                )
                .map_err(sqlite)?;
            return Ok((
                InsertOutcome::Coalesced(row_id, dup),
                row_id,
                kind,
                hash,
                entry.ts_mono_ns,
            ));
        }
    }
    conn.execute(
        "INSERT INTO history_entries(
            pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq,
            text, cwd, exit_code, duration_ms, text_hash, pane_title, dup_count)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, 1)",
        rusqlite::params![
            entry.pane_id,
            entry.session_id,
            entry.kind.as_str(),
            entry.ts_utc,
            entry.first_ts_utc,
            entry.ts_mono_ns,
            entry.seq,
            entry.text,
            entry.cwd,
            entry.exit_code,
            entry.duration_ms,
            &entry.text_hash[..],
        ],
    )
    .map_err(sqlite)?;
    let row_id = conn.last_insert_rowid();
    Ok((
        InsertOutcome::Inserted(row_id),
        row_id,
        entry.kind,
        entry.text_hash,
        entry.ts_mono_ns,
    ))
}

/// Build an output `NewEntry` for the writer (sequence assigned by caller).
pub fn output_entry(
    pane_id: &str,
    session_id: &str,
    seq: i64,
    text: &str,
    cwd: Option<&str>,
    now_epoch_ms: u64,
    ts_mono_ns: i64,
) -> NewEntry {
    let ts = format_ts_utc(now_epoch_ms);
    NewEntry {
        pane_id: pane_id.to_string(),
        session_id: session_id.to_string(),
        kind: EntryKind::Output,
        text: text.to_string(),
        cwd: cwd.map(str::to_string),
        exit_code: None,
        duration_ms: None,
        ts_utc: ts.clone(),
        first_ts_utc: ts,
        ts_mono_ns,
        seq,
        text_hash: text_hash(text),
    }
}
