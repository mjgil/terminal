// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Wide/CJK/grapheme cell handling (task 5): `Terminal::put_char_wide`,
//! continuation-cell bookkeeping, bounded combining marks and cell erase
//! helpers that keep wide pairs consistent.

use crate::width::{char_width, CONTINUATION, MAX_COMBINING_PER_CELL};
use crate::{Cell, Terminal};

impl Terminal {
    /// Erase one cell, clearing the paired half of a wide character.
    pub(crate) fn clear_cell_at(&mut self, row: usize, col: usize) {
        if row >= self.rows || col >= self.cols {
            return;
        }
        let index = row * self.cols + col;
        if index >= self.cells.len() {
            return;
        }
        let ch = self.cells[index].ch;
        if ch == CONTINUATION && col > 0 {
            self.cells[row * self.cols + col - 1] = Cell::default();
        } else if char_width(ch) == 2 && col + 1 < self.cols {
            let next = row * self.cols + col + 1;
            if self.cells[next].ch == CONTINUATION {
                self.cells[next] = Cell::default();
            }
        }
        self.cells[index] = Cell::default();
        self.remove_combining(index);
    }

    /// Clear a contiguous cell range on one row (already validated/ordered).
    pub(crate) fn clear_range(&mut self, from_index: usize, to_index: usize) {
        if to_index <= from_index || self.cols == 0 {
            return;
        }
        let first_row = from_index / self.cols;
        let last_row = (to_index - 1) / self.cols;
        for row in first_row..=last_row {
            let row_start = row * self.cols;
            let start = from_index.max(row_start) - row_start;
            let end = to_index.min(row_start + self.cols) - row_start;
            for col in start..end {
                self.clear_cell_at(row, col);
            }
        }
    }

    /// Remove all combining marks anchored at `index`.
    pub(crate) fn remove_combining(&mut self, index: usize) {
        self.combining.retain(|(at, _)| *at != index);
    }

    /// Number of combining marks anchored at `index`.
    pub(crate) fn combining_at(&self, index: usize) -> usize {
        self.combining.iter().filter(|(at, _)| *at == index).count()
    }

    /// Append a bounded combining mark to the previous cell.
    fn attach_combining(&mut self, ch: char) {
        let (row, col) = if self.cursor_col == 0 && !self.pending_wrap {
            // Anchor to the cell immediately before the cursor if possible.
            if self.cursor_row == 0 {
                return;
            }
            (self.cursor_row - 1, self.cols - 1)
        } else {
            let col = if self.cursor_col == 0 {
                self.cols - 1
            } else {
                self.cursor_col - 1
            };
            (self.cursor_row, col)
        };
        let mut index = row * self.cols + col;
        // If the previous cell is a continuation, anchor on its base cell.
        if self.cells[index].ch == CONTINUATION && col > 0 {
            index -= 1;
        }
        if self.cells[index].ch == ' ' || self.cells[index].ch == CONTINUATION {
            return;
        }
        if self.combining_at(index) >= MAX_COMBINING_PER_CELL {
            return;
        }
        self.combining.push((index, ch));
    }

    /// Write a printable character honoring char width: combining marks attach
    /// to the previous cell (bounded), width-2 characters occupy the cell plus
    /// a `CONTINUATION` cell and wrap together when only one column is left.
    pub(crate) fn put_char_wide(&mut self, ch: char) {
        let width = char_width(ch);
        if width == 0 {
            self.attach_combining(ch);
            return;
        }
        if self.pending_wrap {
            self.cursor_col = 0;
            self.line_feed();
            self.pending_wrap = false;
        }
        if width == 2 && self.cols >= 2 && self.cursor_col + 2 > self.cols {
            // A wide char will not fit in the last single column: wrap first.
            self.cursor_col = self.cols - 1;
            self.pending_wrap = true;
            self.cursor_col = 0;
            self.line_feed();
            self.pending_wrap = false;
        }
        if width == 2 && self.cols >= 2 {
            let index = self.cursor_row * self.cols + self.cursor_col;
            self.clear_cell_at(self.cursor_row, self.cursor_col);
            if self.cursor_col + 1 < self.cols {
                self.clear_cell_at(self.cursor_row, self.cursor_col + 1);
            }
            let style = self.pen_cell(ch);
            self.cells[index] = style;
            let cont = self.pen_cell(CONTINUATION);
            self.cells[index + 1] = cont;
            self.record_hyperlink_cell(self.cursor_row, self.cursor_col, 2);
            if self.cursor_col + 2 >= self.cols {
                self.cursor_col = self.cols - 1;
                self.pending_wrap = true;
            } else {
                self.cursor_col += 2;
            }
            return;
        }
        let index = self.cursor_row * self.cols + self.cursor_col;
        if index >= self.cells.len() || self.cursor_row >= self.rows || self.cursor_col >= self.cols
        {
            return;
        }
        self.clear_cell_at(self.cursor_row, self.cursor_col);
        self.cells[index] = self.pen_cell(ch);
        self.record_hyperlink_cell(self.cursor_row, self.cursor_col, 1);
        if self.cursor_col + 1 >= self.cols {
            self.cursor_col = self.cols - 1;
            self.pending_wrap = true;
        } else {
            self.cursor_col += 1;
        }
    }

    pub(crate) fn pen_cell(&self, ch: char) -> Cell {
        Cell {
            ch,
            fg: self.pen_fg,
            bg: self.pen_bg,
            attrs: self.pen_attrs,
        }
    }

    /// Text of one cell including its bounded combining marks (empty for a
    /// continuation cell).
    pub(crate) fn cell_text_at(&self, index: usize) -> String {
        let cell = self.cells[index];
        if cell.ch == CONTINUATION {
            return String::new();
        }
        let mut text = String::new();
        text.push(cell.ch);
        for (at, ch) in &self.combining {
            if *at == index {
                text.push(*ch);
            }
        }
        text
    }
}
