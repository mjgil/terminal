// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Per-pane scrollback viewport state (task 11, MP-8 of
//! `docs/spec-multipane.md`): an independent scroll offset per pane, wheel /
//! PageUp / PageDown / keyboard scrolling, follow-tail on bottom/typing/output,
//! a scroll-indicator fraction and a viewport window over the compact
//! `ScrollbackRing`. Scrolling only mutates this view state: it never writes
//! to the PTY and never resizes the pane/grid.

use terminal_core::{ScrollbackLine, ScrollbackRing, Terminal};

/// Lines moved by one wheel notch (default).
pub const WHEEL_LINES: usize = 3;
/// Lines moved by one PageUp/PageDown press (default).
pub const PAGE_LINES: usize = 12;
/// Scroll points per line used to convert egui's smoothed wheel delta into
/// notches: egui multiplies a line wheel by its `line_scroll_speed` (50
/// points per line by default) to produce `smooth_scroll_delta`.
pub const WHEEL_POINTS_PER_LINE: f32 = 50.0;
/// Accumulated-row slack so four quarter-row deltas add up to a whole row.
const ROW_EPSILON: f32 = 1e-4;

/// Scrollback viewport configuration (per app; defaults per MP-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollbackViewConfig {
    pub wheel_lines: usize,
    pub page_lines: usize,
    /// Resume follow-tail when the user reaches the bottom.
    pub follow_on_bottom: bool,
    /// Resume follow-tail when new output arrives while at the tail.
    pub follow_on_output: bool,
    /// Typing (input to the pane) returns to the live tail.
    pub follow_on_typing: bool,
}

impl Default for ScrollbackViewConfig {
    fn default() -> Self {
        Self {
            wheel_lines: WHEEL_LINES,
            page_lines: PAGE_LINES,
            follow_on_bottom: true,
            follow_on_output: true,
            follow_on_typing: true,
        }
    }
}

/// Inert result of a scroll operation: scroll handling must never write to
/// the PTY or resize the pane (MP-8). Present so tests can assert the zero
/// counts explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScrollEffect {
    pub pty_writes: u32,
    pub resizes: u32,
}

impl ScrollEffect {
    /// True when the effect touched neither the PTY nor the grid size.
    pub fn is_inert(self) -> bool {
        self.pty_writes == 0 && self.resizes == 0
    }
}

/// Per-pane scrollback viewport state.
#[derive(Debug, Clone, PartialEq)]
pub struct ScrollbackView {
    offset: usize,
    /// Number of retained ring lines observed at the last output/resize, so
    /// evictions can shift a pinned offset without jumping.
    seen_lines: usize,
    /// Fractional scroll rows not yet applied (accumulated across frames).
    pending_rows: f32,
    config: ScrollbackViewConfig,
}

impl Default for ScrollbackView {
    fn default() -> Self {
        Self::new(ScrollbackViewConfig::default())
    }
}

impl ScrollbackView {
    /// New view pinned to the live tail.
    pub fn new(config: ScrollbackViewConfig) -> Self {
        Self {
            offset: 0,
            seen_lines: 0,
            pending_rows: 0.0,
            config,
        }
    }

    /// Current viewport offset (0 = live tail).
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// Move the viewport to `offset`; an explicit jump supersedes any
    /// partially accumulated wheel gesture.
    fn set_offset(&mut self, offset: usize) {
        self.offset = offset;
        self.pending_rows = 0.0;
    }

    /// True when the viewport is at the live tail.
    pub fn is_following(&self) -> bool {
        self.offset == 0
    }

    /// Scroll up (towards older lines) by `lines`, clamped to `max_offset`
    /// (the number of retained lines).
    pub fn scroll_up(&mut self, lines: usize, total_lines: usize) -> ScrollEffect {
        self.offset = (self.offset + lines).min(total_lines);
        ScrollEffect::default()
    }

    /// Scroll down (towards newer lines) by `lines`; reaching 0 resumes
    /// follow-tail when configured.
    pub fn scroll_down(&mut self, lines: usize, total_lines: usize) -> ScrollEffect {
        let next = self.offset.saturating_sub(lines);
        self.offset = if next == 0 && self.config.follow_on_bottom {
            0
        } else {
            next.min(total_lines)
        };
        ScrollEffect::default()
    }

    /// Wheel scrolling: positive delta scrolls towards older lines.
    ///
    /// `delta_lines` is egui's *smoothed* scroll delta in points, which is
    /// fractional and arrives a few points at a time over many frames. It is
    /// accumulated as rows in `pending_rows` and applied one row at a time;
    /// the fractional remainder is kept for the next frame. Rounding a small
    /// delta up to a whole notch (and dropping the remainder) made the
    /// viewport jump back and forth while scrolling.
    pub fn wheel(&mut self, delta_lines: f32, total_lines: usize) -> ScrollEffect {
        if !delta_lines.is_finite() || delta_lines == 0.0 {
            return ScrollEffect::default();
        }
        self.pending_rows += delta_lines / WHEEL_POINTS_PER_LINE;
        let mut effect = ScrollEffect::default();
        while self.pending_rows >= 1.0 - ROW_EPSILON {
            effect = self.scroll_up(1, total_lines);
            self.pending_rows -= 1.0;
        }
        while self.pending_rows <= -1.0 + ROW_EPSILON {
            effect = self.scroll_down(1, total_lines);
            self.pending_rows += 1.0;
        }
        if self.pending_rows.abs() < ROW_EPSILON {
            self.pending_rows = 0.0;
        }
        effect
    }

    /// True while part of a smooth wheel gesture is still unapplied; the app
    /// keeps repainting frames until it is consumed.
    pub fn is_mid_scroll(&self) -> bool {
        self.pending_rows != 0.0
    }

    /// PageUp: scroll one page towards older lines.
    pub fn page_up(&mut self, total_lines: usize) -> ScrollEffect {
        self.scroll_up(self.config.page_lines, total_lines)
    }

    /// PageDown: scroll one page towards newer lines.
    pub fn page_down(&mut self, total_lines: usize) -> ScrollEffect {
        self.scroll_down(self.config.page_lines, total_lines)
    }

    /// Jump to the oldest retained line.
    pub fn scroll_home(&mut self, total_lines: usize) -> ScrollEffect {
        self.set_offset(total_lines);
        ScrollEffect::default()
    }

    /// Jump back to the live tail (End / typing).
    pub fn scroll_end(&mut self) -> ScrollEffect {
        self.set_offset(0);
        ScrollEffect::default()
    }

    /// Typing into the pane returns to the live tail when configured.
    pub fn on_typing(&mut self) -> ScrollEffect {
        if self.config.follow_on_typing {
            self.set_offset(0);
        }
        ScrollEffect::default()
    }

    /// New output arrived; `total_lines` is the ring length after the push.
    /// When the viewport is pinned (offset > 0), the offset is adjusted for
    /// evicted lines so the viewed content does not jump; when following the
    /// tail with `follow_on_output`, the offset stays 0.
    pub fn on_output(&mut self, total_lines: usize) -> ScrollEffect {
        if self.offset > 0 {
            // Account for lines evicted from the front of the ring.
            if total_lines < self.seen_lines {
                let evicted = self.seen_lines - total_lines;
                self.offset = self.offset.saturating_sub(evicted);
            }
            self.offset = self.offset.min(total_lines);
        } else if self.config.follow_on_output {
            self.offset = 0;
        }
        self.seen_lines = total_lines;
        ScrollEffect::default()
    }

    /// Resize bounds the offset to the retained line count (MP-8).
    pub fn on_resize(&mut self, total_lines: usize) -> ScrollEffect {
        self.offset = self.offset.min(total_lines);
        ScrollEffect::default()
    }

    /// Scroll indicator fraction in `0.0..=1.0`: 0 at the live tail, 1 at the
    /// oldest line (0 when there is nothing to scroll).
    pub fn indicator(&self, total_lines: usize) -> f32 {
        if total_lines == 0 {
            return 0.0;
        }
        (self.offset as f32 / total_lines as f32).clamp(0.0, 1.0)
    }

    /// Viewport window over the compact ring: returns the ring lines visible
    /// at the current offset for a `height`-row viewport.
    pub fn window<'a>(&self, ring: &'a ScrollbackRing, height: usize) -> Vec<&'a ScrollbackLine> {
        viewport_window(ring, self.offset, height)
    }
}

/// Window over the ring ending `offset` lines before the tail (offset 0 is the
/// live tail). Pure function so the renderer and tests share one definition.
pub fn viewport_window(
    ring: &ScrollbackRing,
    offset: usize,
    height: usize,
) -> Vec<&ScrollbackLine> {
    if height == 0 {
        return Vec::new();
    }
    let total = ring.len();
    let offset = offset.min(total);
    let end = total - offset;
    let start = end.saturating_sub(height);
    (start..end).filter_map(|index| ring.line(index)).collect()
}

/// Row to display in the viewport: either a scrollback line (when scrolled) or
/// a live screen row (at the tail). Text is borrowed from the ring/grid, so
/// rendering never clones the compact line.
pub enum ViewportRow<'a> {
    Scrollback(&'a ScrollbackLine),
    Live(String),
}

/// Build the rows to render for a pane: when `offset == 0` the live screen
/// rows are used; otherwise the compact scrollback ring window is returned.
pub fn viewport_rows<'a>(
    terminal: &'a Terminal,
    view: &ScrollbackView,
    height: usize,
) -> Vec<ViewportRow<'a>> {
    let ring = terminal.scrollback();
    let offset = view.offset().min(ring.len());
    if offset == 0 {
        return (0..height.min(terminal.rows()))
            .map(|row| ViewportRow::Live(terminal.line_text(row)))
            .collect();
    }
    viewport_window(ring, offset, height)
        .into_iter()
        .map(ViewportRow::Scrollback)
        .collect()
}

/// Whether the viewport is scrolled away from the live tail (renderer uses
/// this to decide between ring rows and the live grid).
pub fn is_scrolled(view: &ScrollbackView, ring: &ScrollbackRing) -> bool {
    view.offset() > 0 && view.offset() <= ring.len().max(1)
}
