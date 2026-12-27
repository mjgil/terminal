// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Command-capture pipeline (task 21, HIST-1..HIST-6 of
//! `docs/spec-history-index.md`): OSC 133 shell-integration command windows
//! (`A`/`C`/`D;exit`) with a fallback for submitted lines, bounded 16 KiB
//! entries with a truncation marker, fixed-width UTC timestamps, normalized
//! SHA-256 hashes, exclude/redaction applied before hashing, and a disabled
//! switch that stores nothing.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::HistoryConfig;
use crate::entry::EntryKind;
use crate::{normalize_text, text_hash};

/// Marker appended when a command is truncated to `command_max_bytes`.
pub const TRUNCATION_MARKER: &str = "…";

/// Truncate `text` to `max_bytes` UTF-8 bytes with a `…` marker, never
/// splitting a code point.
pub fn truncate_with_marker(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    if max_bytes <= TRUNCATION_MARKER.len() {
        return TRUNCATION_MARKER.chars().take(max_bytes).collect();
    }
    let budget = max_bytes - TRUNCATION_MARKER.len();
    let mut end = budget;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end + TRUNCATION_MARKER.len());
    out.push_str(&text[..end]);
    out.push_str(TRUNCATION_MARKER);
    out
}

/// Format a Unix millisecond timestamp as fixed-width UTC RFC3339 with
/// milliseconds (`YYYY-MM-DDTHH:MM:SS.sssZ`, lexicographically sortable).
pub fn format_ts_utc(epoch_ms: u64) -> String {
    let secs = epoch_ms / 1000;
    let millis = epoch_ms % 1000;
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Current wall-clock time in Unix milliseconds.
pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// Exclude/redaction configuration applied **before** hashing and storage
/// (HIST-6). Patterns support a leading/trailing `*` wildcard; matching is
/// case-sensitive substring otherwise.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextPolicy {
    /// Commands matching any pattern are not stored.
    pub exclude_patterns: Vec<String>,
    /// `(literal, replacement)` pairs replaced in stored text before hashing.
    pub redactions: Vec<(String, String)>,
}

fn matches_pattern(text: &str, pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    let prefix_wild = pattern.starts_with('*');
    let suffix_wild = pattern.ends_with('*');
    let core = pattern.trim_matches('*');
    if core.is_empty() {
        return false;
    }
    match (prefix_wild, suffix_wild) {
        (true, true) => text.contains(core),
        (true, false) => text.ends_with(core),
        (false, true) => text.starts_with(core),
        (false, false) => text == core || text.contains(core),
    }
}

impl TextPolicy {
    /// Whether `command` matches an exclude pattern.
    pub fn is_excluded(&self, command: &str) -> bool {
        self.exclude_patterns
            .iter()
            .any(|pattern| matches_pattern(command, pattern))
    }

    /// Apply configured redactions to `text`.
    pub fn redact(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (needle, replacement) in &self.redactions {
            if !needle.is_empty() {
                out = out.replace(needle, replacement);
            }
        }
        out
    }
}

/// A prepared command entry ready for the writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRecord {
    pub pane_id: String,
    pub session_id: String,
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

impl CommandRecord {
    /// Kind of this record (`command`).
    pub fn kind(&self) -> EntryKind {
        EntryKind::Command
    }
}

/// OSC 133 mark observed for a pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptMarkKind {
    /// `A` prompt start.
    PromptStart,
    /// `B` prompt end.
    PromptEnd,
    /// `C` command start.
    CommandStart,
    /// `D;exit[;duration]` command end.
    CommandEnd {
        exit_code: Option<i64>,
        duration_ms: Option<i64>,
    },
}

/// Per-pane command capture state following OSC 133 marks with a fallback for
/// submitted lines (HIST-1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandCapture {
    pane_id: String,
    session_id: String,
    seq: i64,
    pending: Option<String>,
    saw_osc133: bool,
}

impl CommandCapture {
    /// New capture stream for one pane.
    pub fn new(pane_id: impl Into<String>, session_id: impl Into<String>) -> Self {
        Self {
            pane_id: pane_id.into(),
            session_id: session_id.into(),
            seq: 0,
            pending: None,
            saw_osc133: false,
        }
    }

    /// Whether OSC 133 shell integration has been seen on this pane.
    pub fn has_shell_integration(&self) -> bool {
        self.saw_osc133
    }

    /// Record an OSC 133 mark. `C` opens the command window; `D` closes it
    /// with the exit code/duration and returns the captured command text if
    /// the window contained one.
    pub fn on_mark(&mut self, kind: PromptMarkKind) -> Option<CapturedCommand> {
        self.saw_osc133 = true;
        match kind {
            PromptMarkKind::PromptStart => {
                self.pending = Some(String::new());
                None
            }
            PromptMarkKind::PromptEnd => None,
            PromptMarkKind::CommandStart => {
                if self.pending.is_none() {
                    self.pending = Some(String::new());
                }
                None
            }
            PromptMarkKind::CommandEnd {
                exit_code,
                duration_ms,
            } => {
                let text = self.pending.take().unwrap_or_default();
                let text = text.trim().to_string();
                if text.is_empty() {
                    None
                } else {
                    Some(CapturedCommand {
                        text,
                        exit_code,
                        duration_ms,
                    })
                }
            }
        }
    }

    /// Append editor/output bytes typed during the OSC 133 command window.
    pub fn push_typed(&mut self, text: &str) {
        if let Some(pending) = self.pending.as_mut() {
            pending.push_str(text);
        }
    }

    /// Fallback capture (no shell integration): the user submitted `line` by
    /// pressing Enter.
    pub fn on_submitted_line(&mut self, line: &str) -> Option<CapturedCommand> {
        if self.saw_osc133 {
            // OSC 133 already delimits the command window; ignore the echo.
            return None;
        }
        let text = line.trim().to_string();
        if text.is_empty() {
            None
        } else {
            Some(CapturedCommand {
                text,
                exit_code: None,
                duration_ms: None,
            })
        }
    }

    /// Allocate the next per-pane sequence number (HIST-3).
    pub fn next_seq(&mut self) -> i64 {
        let seq = self.seq;
        self.seq += 1;
        seq
    }
}

/// A captured command before policy/truncation/timestamping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedCommand {
    pub text: String,
    pub exit_code: Option<i64>,
    pub duration_ms: Option<i64>,
}

/// Context supplied by the app for one capture event.
#[derive(Debug, Clone, Default)]
pub struct CaptureContext {
    pub cwd: Option<String>,
    pub pane_title: Option<String>,
    pub now_epoch_ms: u64,
    pub ts_mono_ns: i64,
}

/// Apply policy + bounds and build a [`CommandRecord`]. Returns `None` when
/// capture is disabled (`history.enabled = false`), the command is empty, or
/// it matches an exclude pattern (HIST-6).
pub fn prepare_command(
    config: &HistoryConfig,
    policy: &TextPolicy,
    capture: &mut CommandCapture,
    command: &CapturedCommand,
    context: &CaptureContext,
) -> Option<CommandRecord> {
    if !config.enabled {
        return None;
    }
    // Exclude patterns apply to the original command so a secret that a
    // redaction would mask is still refused rather than stored partially.
    if policy.is_excluded(&command.text) {
        return None;
    }
    let redacted = policy.redact(&command.text);
    if policy.is_excluded(&redacted) {
        return None;
    }
    let text = truncate_with_marker(&redacted, config.command_max_bytes);
    if text.trim().is_empty() {
        return None;
    }
    let ts = format_ts_utc(context.now_epoch_ms);
    let hash = text_hash(&text);
    Some(CommandRecord {
        pane_id: capture.pane_id.clone(),
        session_id: capture.session_id.clone(),
        text,
        cwd: context.cwd.clone(),
        exit_code: command.exit_code,
        duration_ms: command.duration_ms,
        ts_utc: ts.clone(),
        first_ts_utc: ts,
        ts_mono_ns: context.ts_mono_ns,
        seq: capture.next_seq(),
        text_hash: hash,
    })
}

/// Hash a command after normalization (exposed for tests of HIST-5).
pub fn normalized_hash(text: &str) -> [u8; 32] {
    text_hash(normalize_text(text))
}
