// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Selection, copy/paste helper state and OSC 52 clipboard policy (task 14,
//! MP-9/§3.7 of `docs/spec-multipane.md`, `docs/security-privacy.md`).
//!
//! Selection is confined to one pane at a time; plain-text extraction trims
//! trailing spaces and is bounded by [`COPY_MAX_BYTES`] (≤ `clipboard_max_bytes`).
//! Copy writes go through a [`ClipboardSink`] so system and primary-selection
//! writes are testable without a windowing system.

use terminal_core::{ScrollbackRing, Terminal};

/// Maximum size of the copy buffer (MP-9: ≤ `clipboard_max_bytes`, default
/// 1 MiB).
pub const COPY_MAX_BYTES: usize = 1024 * 1024;

/// Selection granularity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionKind {
    /// Arbitrary cell range.
    Cell,
    /// Word at the double-clicked cell (expanded around it).
    Word,
    /// Whole line at the triple-clicked row.
    Line,
}

/// A selection confined to one pane, anchored in cell coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub pane: u64,
    pub kind: SelectionKind,
    pub anchor: (usize, usize),
    pub head: (usize, usize),
}

impl Selection {
    /// Normalized `(start, end)` in reading order (row-major).
    pub fn normalized(&self) -> ((usize, usize), (usize, usize)) {
        if (self.anchor.0, self.anchor.1) <= (self.head.0, self.head.1) {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    /// Whether `(row, col)` lies inside the selection.
    pub fn contains(&self, row: usize, col: usize) -> bool {
        let (start, end) = self.normalized();
        (row, col) >= start && (row, col) <= end
    }
}

/// Selection state machine for one pane's viewport.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectionState {
    current: Option<Selection>,
    dragging: bool,
}

impl SelectionState {
    /// Current selection, if any.
    pub fn current(&self) -> Option<&Selection> {
        self.current.as_ref()
    }

    /// Whether a drag is in progress.
    pub fn dragging(&self) -> bool {
        self.dragging
    }

    /// Start a selection: `clicks` is 1 for drag, 2 for word, 3 for line.
    pub fn begin(&mut self, pane: u64, row: usize, col: usize, clicks: u8) {
        let kind = match clicks {
            2 => SelectionKind::Word,
            3 => SelectionKind::Line,
            _ => SelectionKind::Cell,
        };
        self.current = Some(Selection {
            pane,
            kind,
            anchor: (row, col),
            head: (row, col),
        });
        self.dragging = kind == SelectionKind::Cell;
    }

    /// Extend the current cell selection to `(row, col)` while dragging.
    pub fn drag_to(&mut self, row: usize, col: usize) {
        if !self.dragging {
            return;
        }
        if let Some(sel) = self.current.as_mut() {
            sel.head = (row, col);
        }
    }

    /// Finish a drag.
    pub fn end_drag(&mut self) {
        self.dragging = false;
    }

    /// Clear the selection (click without a drag, Escape).
    pub fn clear(&mut self) {
        self.current = None;
        self.dragging = false;
    }

    /// Clear any selection belonging to a pane that just closed.
    pub fn on_pane_closed(&mut self, pane: u64) {
        if self.current.as_ref().map(|sel| sel.pane) == Some(pane) {
            self.clear();
        }
    }

    /// Resize invalidates the selection (coordinates may no longer apply).
    pub fn on_resize(&mut self) {
        self.clear();
    }

    /// Selection clear on a plain click outside any drag.
    pub fn on_click(&mut self) {
        self.clear();
    }
}

/// Sink receiving clipboard writes (system clipboard and, on Linux, primary
/// selection).
pub trait ClipboardSink {
    /// Store text in the system clipboard.
    fn set_system(&mut self, text: &str);
    /// Store text in the primary selection (no-op on non-X11 platforms).
    fn set_primary(&mut self, text: &str);
}

/// In-memory sink used by tests.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MemoryClipboard {
    pub system: Option<String>,
    pub primary: Option<String>,
    pub writes: usize,
}

impl ClipboardSink for MemoryClipboard {
    fn set_system(&mut self, text: &str) {
        self.system = Some(text.to_string());
        self.writes += 1;
    }

    fn set_primary(&mut self, text: &str) {
        self.primary = Some(text.to_string());
    }
}

/// Bound the copy buffer to [`COPY_MAX_BYTES`] without splitting a character.
pub fn bound_copy(text: &str) -> String {
    if text.len() <= COPY_MAX_BYTES {
        return text.to_string();
    }
    let mut end = COPY_MAX_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// Copy the selected text to the clipboard sink; returns the bounded text.
pub fn copy_selection(
    terminal: &Terminal,
    selection: &Selection,
    sink: &mut dyn ClipboardSink,
    primary: bool,
) -> Option<String> {
    let text = selected_text(terminal, selection)?;
    let bounded = bound_copy(&text);
    sink.set_system(&bounded);
    if primary {
        sink.set_primary(&bounded);
    }
    Some(bounded)
}

/// Word at `(row, col)` in the live grid: maximal run of word characters
/// (`alphanumeric` or `_`), or a single-cell span for punctuation/space.
pub fn word_at(terminal: &Terminal, row: usize, col: usize) -> (usize, usize) {
    let Some(_cell) = terminal.cell(row, col) else {
        return (col, col);
    };
    let line: Vec<char> = terminal.line_text(row).chars().collect();
    if col >= line.len() {
        return (col, col);
    }
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    if !is_word(line[col]) {
        return (col, col);
    }
    let mut start = col;
    while start > 0 && is_word(line[start - 1]) {
        start -= 1;
    }
    let mut end = col;
    while end + 1 < line.len() && is_word(line[end + 1]) {
        end += 1;
    }
    (start, end)
}

/// Inclusive cell spans `(row, first_col, last_col)` covered by a selection,
/// clipped to the terminal grid. Shared by selection rendering so the
/// highlight matches the text that [`selected_text`] extracts.
pub fn selection_spans(terminal: &Terminal, selection: &Selection) -> Vec<(usize, usize, usize)> {
    let rows = terminal.rows();
    let cols = terminal.cols();
    if rows == 0 || cols == 0 {
        return Vec::new();
    }
    let (start, end) = selection.normalized();
    let start_row = start.0.min(rows - 1);
    let end_row = end.0.min(rows - 1);
    let mut spans = Vec::new();
    for row in start_row..=end_row {
        match selection.kind {
            SelectionKind::Line => spans.push((row, 0, cols - 1)),
            SelectionKind::Cell => {
                let first = if row == start_row { start.1 } else { 0 }.min(cols - 1);
                let last = if row == end_row { end.1 } else { cols - 1 }.min(cols - 1);
                if first <= last {
                    spans.push((row, first, last));
                }
            }
            SelectionKind::Word => {
                let col = if row == start_row && start.1 < cols {
                    start.1
                } else {
                    0
                };
                let (first, last) = word_at(terminal, row, col);
                let first = first.min(cols - 1);
                let last = last.min(cols - 1);
                if first <= last {
                    spans.push((row, first, last));
                }
            }
        }
    }
    spans
}

/// Extract plain text for a selection from the live grid: rows joined with
/// `\n`, trailing spaces trimmed per row, cells outside the selection
/// excluded, wide-character continuation cells skipped.
pub fn selected_text(terminal: &Terminal, selection: &Selection) -> Option<String> {
    let rows = terminal.rows();
    if rows == 0 {
        return None;
    }
    let (start, end) = selection.normalized();
    let start_row = start.0.min(rows - 1);
    let end_row = end.0.min(rows - 1);
    let mut lines = Vec::new();
    for row in start_row..=end_row {
        let line = match selection.kind {
            SelectionKind::Line => terminal.line_text(row),
            SelectionKind::Cell => {
                let first = if row == start.0 { start.1 } else { 0 };
                let last = if row == end.0 {
                    end.1
                } else {
                    terminal.cols().saturating_sub(1)
                };
                let text = terminal.line_text(row);
                let chars: Vec<char> = text.chars().collect();
                if first >= chars.len() {
                    String::new()
                } else {
                    let last = last.min(chars.len().saturating_sub(1));
                    chars[first..=last].iter().collect::<String>()
                }
            }
            SelectionKind::Word => {
                let line = terminal.line_text(row);
                let chars: Vec<char> = line.chars().collect();
                let col = if row == start.0 { start.1 } else { 0 };
                if col >= chars.len() {
                    String::new()
                } else {
                    let (ws, we) = word_at(terminal, row, col);
                    let we = we.min(chars.len().saturating_sub(1));
                    chars[ws..=we].iter().collect::<String>()
                }
            }
        };
        lines.push(line.trim_end().to_string());
    }
    while lines.last().map(|line| line.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    Some(lines.join("\n"))
}

/// Extract selected text from the scrollback ring window between two line
/// indices (inclusive), used when the viewport is scrolled.
pub fn scrollback_selection_text(ring: &ScrollbackRing, first: usize, last: usize) -> String {
    let mut out = Vec::new();
    for index in first..=last {
        if let Some(line) = ring.line(index) {
            out.push(line.text.trim_end().to_string());
        }
    }
    out.join("\n")
}

/// OSC 52 clipboard policy configuration (MP-9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Osc52Config {
    /// Allow OSC 52 writes (`clipboard.osc52_write = "allow"` default).
    pub write_allowed: bool,
    /// Allow OSC 52 read queries (`clipboard.osc52_read = "deny"` default).
    pub read_allowed: bool,
}

impl Default for Osc52Config {
    fn default() -> Self {
        Self {
            write_allowed: true,
            read_allowed: false,
        }
    }
}

/// Counters/log for OSC 52 clipboard decisions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Osc52Stats {
    pub writes_allowed: u64,
    pub writes_denied: u64,
    pub reads_denied: u64,
}

/// Apply the policy to an OSC 52 write payload. Returns the payload to put on
/// the clipboard when allowed and within `clipboard_max_bytes`.
pub fn osc52_write(
    config: Osc52Config,
    stats: &mut Osc52Stats,
    payload: &str,
    clipboard_max_bytes: usize,
) -> Option<String> {
    if !config.write_allowed || payload.len() > clipboard_max_bytes {
        stats.writes_denied += 1;
        return None;
    }
    stats.writes_allowed += 1;
    Some(payload.to_string())
}

/// Decide whether an OSC 52 read query may be surfaced (denied by default).
pub fn osc52_read(config: Osc52Config, stats: &mut Osc52Stats) -> bool {
    if config.read_allowed {
        true
    } else {
        stats.reads_denied += 1;
        false
    }
}
