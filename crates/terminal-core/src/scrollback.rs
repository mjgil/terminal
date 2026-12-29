// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Compact scrollback ring (task 7). Freezes the B3 representation from
//! `docs/spec-memory-budget.md`: each line is UTF-8 text plus run-length
//! encoded style runs and a width/wrap marker — never a dense `Cell` grid.
//!
//! Byte accounting is `text.len() + 12 * style_runs.len() + LINE_OVERHEAD`
//! per line, enforced against `max_bytes` (default 2 MiB) and `max_lines`
//! (default 5000), whichever trips first. The displayed grid remains a dense
//! `Cell` grid sized to the viewport only.

use std::collections::VecDeque;

use crate::{Attrs, Cell, Color, Terminal, CONTINUATION};

/// Default scrollback line ceiling (B3).
pub const SCROLLBACK_MAX_LINES: usize = 5000;
/// Default scrollback byte ceiling (B3, 2 MiB actual encoded bytes).
pub const SCROLLBACK_MAX_BYTES: usize = 2 * 1024 * 1024;
/// Fixed per-line overhead accounted in the byte budget: String + Vec + width
/// + wrap marker headers (`len/ptr/cap` of String and Vec plus width/wrapped).
pub const LINE_OVERHEAD: usize = 72;
/// Bytes charged per style run. The frozen B3 formula in
/// `docs/spec-memory-budget.md` names 12 bytes per run as the nominal cost;
/// the real [`StyleRun`] is 18 bytes (Color 4 + two Colors + 8 bool Attrs +
/// u16 len with padding), so accounting charges the true `size_of::<StyleRun>()`
/// (via `20` reserved below, asserted >= size) to keep the 2 MiB cap an upper
/// bound on real memory. See `docs/architecture.md` scrollback notes.
pub const STYLE_RUN_BYTES: usize = 20;

/// One run-length-encoded style span over `len` cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleRun {
    /// Number of cells covered by this run.
    pub len: u16,
    pub fg: Color,
    pub bg: Color,
    pub attrs: Attrs,
}

// The byte accounting constant covers the real struct size.
const _: () = assert!(std::mem::size_of::<StyleRun>() <= STYLE_RUN_BYTES);

/// A compact scrollback line (B3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrollbackLine {
    /// UTF-8 text without continuation cells; combining marks stay attached
    /// to their base character.
    pub text: String,
    /// Run-length style runs covering every base glyph of the line, in step
    /// with `text` (one run unit per glyph).
    pub runs: Vec<StyleRun>,
    /// Visual column width of the line.
    pub width: u16,
    /// True when the logical line wrapped onto the next screen row.
    pub wrapped: bool,
}

/// Append `len` glyphs of one style to `runs`, merging with the previous run
/// when the style matches.
fn push_run(runs: &mut Vec<StyleRun>, len: u16, fg: Color, bg: Color, attrs: Attrs) {
    match runs.last_mut() {
        Some(run) if run.fg == fg && run.bg == bg && run.attrs == attrs => {
            run.len = run.len.saturating_add(len);
        }
        _ => runs.push(StyleRun { len, fg, bg, attrs }),
    }
}

impl ScrollbackLine {
    /// Encoded byte cost used against the B3 cap:
    /// `text.len() + STYLE_RUN_BYTES * style_runs.len() + LINE_OVERHEAD`.
    pub fn encoded_bytes(&self) -> usize {
        self.text.len() + STYLE_RUN_BYTES * self.runs.len() + LINE_OVERHEAD
    }
}

/// Scrollback caps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollbackLimits {
    pub max_lines: usize,
    pub max_bytes: usize,
}

impl Default for ScrollbackLimits {
    fn default() -> Self {
        Self {
            max_lines: SCROLLBACK_MAX_LINES,
            max_bytes: SCROLLBACK_MAX_BYTES,
        }
    }
}

/// Events produced as lines leave the top of the grid, for history capture
/// (HIST-2/HIST-18). The ring itself is bounded; event delivery is opt-in via
/// `Terminal::take_scrollback_events`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScrollbackEvent {
    /// A completed line scrolled off the top of the main screen.
    CompletedLine(ScrollbackLine),
}

/// Bounded scrollback ring with byte accounting and viewport offset.
#[derive(Debug, Clone)]
pub struct ScrollbackRing {
    lines: VecDeque<ScrollbackLine>,
    pub(crate) limits: ScrollbackLimits,
    retained_bytes: usize,
    /// Lines dropped because of the line or byte cap.
    pub evicted_lines: u64,
    /// Lines discarded because a single line alone exceeded `max_bytes`.
    pub oversized_dropped: u64,
    /// Viewport scroll offset (0 = live tail).
    offset: usize,
}

impl ScrollbackRing {
    /// New ring with the given limits.
    pub fn new(limits: ScrollbackLimits) -> Self {
        Self {
            lines: VecDeque::new(),
            limits,
            retained_bytes: 0,
            evicted_lines: 0,
            oversized_dropped: 0,
            offset: 0,
        }
    }

    /// Current limits.
    pub fn limits(&self) -> ScrollbackLimits {
        self.limits
    }

    /// Push a completed line, evicting oldest lines until both caps hold.
    /// A single line larger than `max_bytes` is dropped and counted.
    ///
    /// `StyleRun` is `Copy`; the Vec allocation is charged at
    /// `std::mem::size_of::<StyleRun>()` bytes per run via `STYLE_RUN_BYTES`.
    pub fn push(&mut self, line: ScrollbackLine) {
        let cost = line.encoded_bytes();
        if cost > self.limits.max_bytes {
            self.oversized_dropped += 1;
            return;
        }
        while self.lines.len() >= self.limits.max_lines
            || self.retained_bytes + cost > self.limits.max_bytes
        {
            let Some(old) = self.lines.pop_front() else {
                break;
            };
            self.retained_bytes = self.retained_bytes.saturating_sub(old.encoded_bytes());
            self.evicted_lines += 1;
        }
        self.retained_bytes += cost;
        self.lines.push_back(line);
        self.clamp_offset();
    }

    /// Number of retained lines.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether the ring is empty.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Retained bytes per the B3 accounting formula.
    pub fn retained_bytes(&self) -> usize {
        self.retained_bytes
    }

    /// Lines in chronological order (oldest first).
    pub fn lines(&self) -> impl Iterator<Item = &ScrollbackLine> {
        self.lines.iter()
    }

    /// One line by index (0 = oldest retained).
    pub fn line(&self, index: usize) -> Option<&ScrollbackLine> {
        self.lines.get(index)
    }

    /// Current viewport offset (0 = live tail).
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// Set the viewport offset, clamped to the retained line count so that
    /// evicting lines never leaves the viewport past the oldest line.
    pub fn set_offset(&mut self, offset: usize) {
        self.offset = offset.min(self.lines.len());
    }

    fn clamp_offset(&mut self) {
        self.offset = self.offset.min(self.lines.len());
    }

    /// Lines in the ring in chronological order as a slice-like iterator.
    pub fn iter_lines(&self) -> impl Iterator<Item = &ScrollbackLine> {
        self.lines.iter()
    }

    /// Number of visible rows at the current offset for `height` rows
    /// (oldest-to-newest window ending at the tail when offset is 0).
    pub fn viewport(&self, height: usize) -> Vec<&ScrollbackLine> {
        if height == 0 || self.lines.is_empty() {
            return Vec::new();
        }
        let end = self.lines.len().saturating_sub(self.offset);
        let start = end.saturating_sub(height);
        self.lines.iter().skip(start).take(end - start).collect()
    }

    /// Drop all lines and reset the byte counter to zero.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.retained_bytes = 0;
        self.offset = 0;
    }

    /// Resize handling: the v1 ring does not reflow; the viewport offset is
    /// clamped so it never points past the retained lines.
    pub fn resize(&mut self, _rows: usize, _cols: usize) {
        self.clamp_offset();
    }
}

/// Size guard for the dense screen cell (mem-budget documentation requirement):
/// the viewport grid stays compact but is not used for scrollback storage.
const _: () = assert!(std::mem::size_of::<Cell>() <= 32);

impl Terminal {
    /// The scrollback ring for lines scrolled off the top of the main screen.
    pub fn scrollback(&self) -> &ScrollbackRing {
        &self.scrollback
    }

    /// Mutable scrollback access (viewport offset, tests).
    pub fn scrollback_mut(&mut self) -> &mut ScrollbackRing {
        &mut self.scrollback
    }

    /// Replace scrollback limits.
    pub fn set_scrollback_limits(&mut self, limits: ScrollbackLimits) {
        self.scrollback.limits = limits;
    }

    /// Take queued scrollback capture events (completed lines that left the
    /// top of the screen).
    pub fn take_scrollback_events(&mut self) -> Vec<ScrollbackEvent> {
        std::mem::take(&mut self.scrollback_events)
    }

    /// Build a compact [`ScrollbackLine`] from one screen row.
    ///
    /// `text` holds one glyph string per base cell (continuation cells and
    /// trailing blanks contribute nothing) and `runs` keeps one length unit
    /// per base cell as well, so the two stay in step by character count;
    /// the renderer derives visual columns from each glyph's width. `width`
    /// is the captured visual column width of the row.
    pub(crate) fn compact_line_from_row(&self, row: usize) -> Option<ScrollbackLine> {
        if row >= self.rows {
            return None;
        }
        let start = row * self.cols;
        let mut text = String::new();
        let mut runs: Vec<StyleRun> = Vec::new();
        let mut width = 0u16;
        let mut last_col = 0usize;
        for col in 0..self.cols {
            let cell = self.cells[start + col];
            if cell.ch == CONTINUATION {
                continue;
            }
            let piece = self.cell_text_at(start + col);
            if piece == " " || piece.is_empty() {
                if !text.is_empty() {
                    last_col = col + 1;
                }
            } else {
                last_col = col + 1;
            }
            text.push_str(&piece);
            width = width.saturating_add(if cell.ch == CONTINUATION { 0 } else { 1 });
            push_run(&mut runs, 1, cell.fg, cell.bg, cell.attrs);
        }
        // Trim trailing blank columns from text and runs.
        let trimmed_len = text.trim_end_matches(' ').len();
        text.truncate(trimmed_len);
        let mut covered = 0u16;
        let kept_cols = last_col as u16;
        let mut trimmed_runs = Vec::new();
        for run in runs {
            if covered >= kept_cols {
                break;
            }
            let take = run.len.min(kept_cols - covered);
            trimmed_runs.push(StyleRun { len: take, ..run });
            covered += take;
        }
        let width = trimmed_runs.iter().map(|run| run.len).sum::<u16>();
        Some(ScrollbackLine {
            text,
            runs: trimmed_runs,
            width,
            wrapped: width as usize >= self.cols,
        })
    }

    /// Record a line that scrolled off the top of the main screen: push it
    /// into the bounded ring and queue a completion event.
    pub(crate) fn capture_scrolled_line(&mut self, row: usize) {
        if let Some(line) = self.compact_line_from_row(row) {
            if line.text.is_empty() {
                return;
            }
            self.scrollback.push(line.clone());
            self.scrollback_events
                .push(ScrollbackEvent::CompletedLine(line));
        }
    }
}
