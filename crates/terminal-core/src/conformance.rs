// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Core VT conformance slice A (task 4): alternate screen buffers, DECSTBM
//! scroll regions with region-relative scrolling/indexing, SM/RM mode state
//! (incl. DECCKM) and DSR/CPR replies. See `docs/protocol-coverage.md`.

use crate::{Cell, Modes, Terminal};

/// Saved state of the main screen while an alternate screen is active.
#[derive(Debug, Clone)]
pub(crate) struct ScreenState {
    pub(crate) cells: Vec<Cell>,
    pub(crate) cursor_row: usize,
    pub(crate) cursor_col: usize,
    pub(crate) saved_cursor: (usize, usize),
    pub(crate) saved_pen: (crate::Color, crate::Color, crate::Attrs),
}

impl Terminal {
    /// Current mode state (queryable by the app: `app_cursor_keys`,
    /// `autowrap`, `cursor_visible`, `alt_screen`).
    pub fn modes(&self) -> Modes {
        self.modes
    }

    /// Whether the alternate screen buffer is active.
    pub fn alt_screen(&self) -> bool {
        self.modes.alt_screen
    }

    /// Current scroll region as zero-based inclusive `(top, bottom)` rows.
    pub fn scroll_region(&self) -> (usize, usize) {
        (self.scroll_top, self.scroll_bottom)
    }

    /// Take any reply bytes the parser queued (DSR/CPR: `CSI 5n` ->
    /// `ESC[0n`, `CSI 6n` -> `ESC[<row>;<col>R`). The app writes these to the
    /// PTY; the core never writes I/O itself.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.replies)
    }

    /// Pending reply bytes without taking them.
    pub fn pending_replies(&self) -> &[u8] {
        &self.replies
    }

    /// Encode a cursor key for the PTY honoring DECCKM (`?1`): application
    /// mode sends `ESC O A/B/C/D`, normal mode sends `ESC [ A/B/C/D`.
    pub fn arrow_key(&self, direction: ArrowKey) -> &'static [u8] {
        match (self.modes.app_cursor_keys, direction) {
            (false, ArrowKey::Up) => b"\x1b[A",
            (false, ArrowKey::Down) => b"\x1b[B",
            (false, ArrowKey::Right) => b"\x1b[C",
            (false, ArrowKey::Left) => b"\x1b[D",
            (true, ArrowKey::Up) => b"\x1bOA",
            (true, ArrowKey::Down) => b"\x1bOB",
            (true, ArrowKey::Right) => b"\x1bOC",
            (true, ArrowKey::Left) => b"\x1bOD",
        }
    }

    /// DSR (`CSI n`, `CSI ? n`): `5n` replies `ESC[0n` (status OK), `6n`
    /// replies `ESC[<row>;<col>R` with the 1-based cursor position. Other
    /// parameters are ignored.
    pub(crate) fn handle_dsr(&mut self, params: &[usize]) {
        match params.first().copied().unwrap_or(0) {
            5 => self.replies.extend_from_slice(b"\x1b[0n"),
            6 => {
                let reply = format!("\x1b[{};{}R", self.cursor_row + 1, self.cursor_col + 1);
                self.replies.extend_from_slice(reply.as_bytes());
            }
            _ => {}
        }
    }

    /// SM/RM (`CSI h`/`CSI l`): track supported modes; unknown modes are
    /// counted in `Modes::unknown_modes`.
    pub(crate) fn handle_modes(&mut self, private: bool, params: &[usize], enabled: bool) {
        for &mode in params {
            if private {
                match mode {
                    47 => {
                        if enabled {
                            self.enter_alt_screen(false);
                        } else {
                            self.leave_alt_screen(false);
                        }
                    }
                    1047 => {
                        if enabled {
                            self.enter_alt_screen(false);
                        } else {
                            self.leave_alt_screen(true);
                        }
                    }
                    1049 => {
                        if enabled {
                            self.enter_alt_screen(true);
                        } else {
                            self.leave_alt_screen(true);
                        }
                    }
                    _ => {
                        self.modes.unknown_modes += self.modes.set_private(mode, enabled);
                    }
                }
            } else {
                self.modes.unknown_modes += self.modes.set_ansi(mode, enabled);
            }
        }
    }

    /// DECSTBM (`CSI r`): set the scroll region to rows `top..=bottom`
    /// (1-based parameters, clamped to the screen). No parameters resets the
    /// region to the full screen and homes the cursor.
    pub(crate) fn handle_scroll_region(&mut self, params: &[usize]) {
        let top = params.first().copied().unwrap_or(1).max(1);
        let bottom = params
            .get(1)
            .copied()
            .unwrap_or(self.rows)
            .min(self.rows)
            .max(1);
        let top = (top - 1).min(self.rows - 1);
        let bottom = (bottom - 1).min(self.rows - 1);
        if top < bottom {
            self.scroll_top = top;
            self.scroll_bottom = bottom;
        } else {
            self.scroll_top = 0;
            self.scroll_bottom = self.rows - 1;
        }
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.pending_wrap = false;
    }

    /// Scroll the region up by `count` lines (content moves upward).
    pub(crate) fn scroll_region_up(&mut self, count: usize) {
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if top > bottom {
            return;
        }
        let height = bottom - top + 1;
        let count = count.min(height);
        if count == 0 {
            return;
        }
        self.combining.clear();
        let top_index = top * self.cols;
        let bottom_index = (bottom + 1) * self.cols;
        if count == height {
            // Capture the rows that scroll out before clearing them.
            for row in top..=bottom {
                self.capture_scrolled_line(row);
            }
            for cell in &mut self.cells[top_index..bottom_index] {
                *cell = Cell::default();
            }
            return;
        }
        if top == 0 {
            for offset in 0..count {
                self.capture_scrolled_line(offset);
            }
        }
        self.cells
            .copy_within(top_index + count * self.cols..bottom_index, top_index);
        let tail = bottom_index - count * self.cols;
        for cell in &mut self.cells[tail..bottom_index] {
            *cell = Cell::default();
        }
    }

    /// Scroll the region down by `count` lines (content moves downward).
    pub(crate) fn scroll_region_down(&mut self, count: usize) {
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if top > bottom {
            return;
        }
        let height = bottom - top + 1;
        let count = count.min(height);
        if count == 0 {
            return;
        }
        self.combining.clear();
        let top_index = top * self.cols;
        let bottom_index = (bottom + 1) * self.cols;
        if count == height {
            for cell in &mut self.cells[top_index..bottom_index] {
                *cell = Cell::default();
            }
            return;
        }
        self.cells.copy_within(
            top_index..bottom_index - count * self.cols,
            top_index + count * self.cols,
        );
        for cell in &mut self.cells[top_index..top_index + count * self.cols] {
            *cell = Cell::default();
        }
    }

    /// Enter the alternate screen. `save_cursor` is true for `?1049`; the
    /// main screen (grid + cursor + saved cursor/pen) is stashed.
    pub(crate) fn enter_alt_screen(&mut self, save_cursor: bool) {
        if self.modes.alt_screen {
            return;
        }
        self.clear_hyperlink_spans();
        self.main_screen = Some(Box::new(ScreenState {
            cells: std::mem::replace(
                &mut self.cells,
                vec![Cell::default(); self.rows * self.cols],
            ),
            cursor_row: self.cursor_row,
            cursor_col: self.cursor_col,
            saved_cursor: self.saved_cursor,
            saved_pen: self.saved_pen,
        }));
        self.modes.alt_screen = true;
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.pending_wrap = false;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        let _ = save_cursor;
    }

    /// Leave the alternate screen, restoring the main screen. `clear_alt`
    /// clears/discards the alternate grid (true for `?1047`/`?1049`).
    pub(crate) fn leave_alt_screen(&mut self, clear_alt: bool) {
        if !self.modes.alt_screen {
            return;
        }
        self.clear_hyperlink_spans();
        self.modes.alt_screen = false;
        if let Some(state) = self.main_screen.take() {
            self.cells = state.cells;
            self.cursor_row = state.cursor_row.min(self.rows - 1);
            self.cursor_col = state.cursor_col.min(self.cols - 1);
            self.saved_cursor = state.saved_cursor;
            self.saved_pen = state.saved_pen;
        }
        if clear_alt {
            // Alternate grid was replaced by main; nothing else to clear.
        }
        self.pending_wrap = false;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
    }
}

/// Arrow key direction for [`Terminal::arrow_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowKey {
    Up,
    Down,
    Right,
    Left,
}
