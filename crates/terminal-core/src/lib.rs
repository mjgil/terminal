//! `terminal-core` is a small, dependency-free terminal emulator core.
//!
//! It owns the VT parser, screen grid, cursor, scrollback-less viewport and
//! text formatter. It has no UI, no PTY and no external dependencies so it can
//! be reused by the desktop app, tests, or headless automation.
//!
//! Scope of this first slice: printable Unicode text (single-cell width),
//! CR/LF/BS/TAB, escape sequences (`CSI H/f/A/B/C/D/G/d/J/K/m/s/u`), OSC
//! skipping, and vertical scrolling. Wide characters, attributes, alternate
//! screens, and the full conformance matrix are tracked in `docs/architecture.md`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    ch: char,
}

impl Default for Cell {
    fn default() -> Self {
        Self { ch: ' ' }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseState {
    Ground,
    Escape,
    Csi,
    Osc,
    OscEscape,
}

/// A terminal screen with a cursor and a byte-oriented VT parser.
#[derive(Debug, Clone)]
pub struct Terminal {
    rows: usize,
    cols: usize,
    cells: Vec<Cell>,
    cursor_row: usize,
    cursor_col: usize,
    pending_wrap: bool,
    saved_cursor: (usize, usize),
    state: ParseState,
    csi: String,
    utf8: Vec<u8>,
}

impl Terminal {
    /// Create a blank terminal of `rows` x `cols` cells (minimum 1x1).
    pub fn new(rows: usize, cols: usize) -> Self {
        let rows = rows.max(1);
        let cols = cols.max(1);
        Self {
            rows,
            cols,
            cells: vec![Cell::default(); rows * cols],
            cursor_row: 0,
            cursor_col: 0,
            pending_wrap: false,
            saved_cursor: (0, 0),
            state: ParseState::Ground,
            csi: String::new(),
            utf8: Vec::new(),
        }
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Cursor position as `(row, col)`, zero-based.
    pub fn cursor(&self) -> (usize, usize) {
        (self.cursor_row, self.cursor_col)
    }

    /// Feed UTF-8 text into the parser.
    pub fn feed(&mut self, text: &str) {
        self.feed_bytes(text.as_bytes());
    }

    /// Feed raw bytes from a PTY into the parser.
    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            match self.state {
                ParseState::Ground => self.ground_byte(byte),
                ParseState::Escape => self.escape_byte(byte),
                ParseState::Csi => self.csi_byte(byte),
                ParseState::Osc => self.osc_byte(byte),
                ParseState::OscEscape => {
                    if byte == b'\\' {
                        self.state = ParseState::Ground;
                    } else {
                        self.state = ParseState::Osc;
                    }
                }
            }
        }
    }

    /// One screen row with trailing blanks trimmed.
    pub fn line_text(&self, row: usize) -> String {
        if row >= self.rows {
            return String::new();
        }
        let start = row * self.cols;
        let mut line: String = self.cells[start..start + self.cols]
            .iter()
            .map(|cell| cell.ch)
            .collect();
        while line.ends_with(' ') {
            line.pop();
        }
        line
    }

    /// Every screen row with trailing blanks trimmed.
    pub fn screen_lines(&self) -> Vec<String> {
        (0..self.rows).map(|row| self.line_text(row)).collect()
    }

    /// The visible screen as text with trailing blank lines removed.
    pub fn screen_text(&self) -> String {
        let mut lines = self.screen_lines();
        while lines.last().map(|line| line.is_empty()).unwrap_or(false) {
            lines.pop();
        }
        lines.join("\n")
    }

    /// Resize the screen, preserving the top-left overlap and clamping the cursor.
    pub fn resize(&mut self, rows: usize, cols: usize) {
        let rows = rows.max(1);
        let cols = cols.max(1);
        let mut cells = vec![Cell::default(); rows * cols];
        let copy_rows = self.rows.min(rows);
        let copy_cols = self.cols.min(cols);
        for row in 0..copy_rows {
            for col in 0..copy_cols {
                cells[row * cols + col] = self.cells[row * self.cols + col];
            }
        }
        self.rows = rows;
        self.cols = cols;
        self.cells = cells;
        self.cursor_row = self.cursor_row.min(rows - 1);
        self.cursor_col = self.cursor_col.min(cols - 1);
        self.pending_wrap = false;
    }

    fn ground_byte(&mut self, byte: u8) {
        if byte >= 0x80 {
            self.push_utf8(byte);
            return;
        }
        if !self.utf8.is_empty() {
            self.utf8.clear();
        }
        match byte {
            0x1b => self.state = ParseState::Escape,
            b'\r' => {
                self.cursor_col = 0;
                self.pending_wrap = false;
            }
            b'\n' => self.line_feed(),
            b'\x08' => {
                self.cursor_col = self.cursor_col.saturating_sub(1);
                self.pending_wrap = false;
            }
            b'\t' => {
                let next = (self.cursor_col / 8 + 1) * 8;
                self.cursor_col = next.min(self.cols - 1);
                self.pending_wrap = false;
            }
            0x07 | 0x00 => {}
            byte if byte >= 0x20 && byte != 0x7f => self.put_char(byte as char),
            _ => {}
        }
    }

    fn escape_byte(&mut self, byte: u8) {
        match byte {
            b'[' => {
                self.csi.clear();
                self.state = ParseState::Csi;
            }
            b']' => self.state = ParseState::Osc,
            b'7' => {
                self.saved_cursor = (self.cursor_row, self.cursor_col);
                self.state = ParseState::Ground;
            }
            b'8' => {
                self.cursor_row = self.saved_cursor.0.min(self.rows - 1);
                self.cursor_col = self.saved_cursor.1.min(self.cols - 1);
                self.pending_wrap = false;
                self.state = ParseState::Ground;
            }
            b'c' => {
                *self = Self::new(self.rows, self.cols);
            }
            _ => self.state = ParseState::Ground,
        }
    }

    fn csi_byte(&mut self, byte: u8) {
        if (0x40..=0x7e).contains(&byte) {
            let params = self.parse_params();
            let final_byte = byte as char;
            self.state = ParseState::Ground;
            self.handle_csi(final_byte, &params);
        } else if (0x20..=0x3f).contains(&byte) {
            self.csi.push(byte as char);
        } else {
            self.state = ParseState::Ground;
        }
    }

    fn osc_byte(&mut self, byte: u8) {
        match byte {
            0x07 => self.state = ParseState::Ground,
            0x1b => self.state = ParseState::OscEscape,
            _ => {}
        }
    }

    fn push_utf8(&mut self, byte: u8) {
        self.utf8.push(byte);
        match std::str::from_utf8(&self.utf8) {
            Ok(text) => {
                if let Some(ch) = text.chars().next() {
                    self.put_char(ch);
                }
                self.utf8.clear();
            }
            Err(err) if err.error_len().is_some() => {
                self.utf8.clear();
            }
            Err(_) => {}
        }
    }

    fn put_char(&mut self, ch: char) {
        if self.pending_wrap {
            self.cursor_col = 0;
            self.line_feed();
            self.pending_wrap = false;
        }
        let index = self.cursor_row * self.cols + self.cursor_col;
        self.cells[index] = Cell { ch };
        if self.cursor_col + 1 >= self.cols {
            self.cursor_col = self.cols - 1;
            self.pending_wrap = true;
        } else {
            self.cursor_col += 1;
        }
    }

    fn line_feed(&mut self) {
        self.pending_wrap = false;
        if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        } else {
            self.scroll_up(1);
        }
    }

    fn scroll_up(&mut self, count: usize) {
        let count = count.min(self.rows);
        if count == 0 {
            return;
        }
        if count == self.rows {
            for cell in &mut self.cells {
                *cell = Cell::default();
            }
            return;
        }
        self.cells.copy_within(count * self.cols.., 0);
        let tail = self.rows * self.cols - count * self.cols;
        for cell in &mut self.cells[tail..] {
            *cell = Cell::default();
        }
    }

    fn parse_params(&self) -> Vec<usize> {
        if self.csi.is_empty() {
            return Vec::new();
        }
        self.csi
            .trim_start_matches('?')
            .split(';')
            .map(|part| part.parse::<usize>().unwrap_or(0))
            .collect()
    }

    fn param(params: &[usize], index: usize, default: usize) -> usize {
        match params.get(index) {
            Some(0) | None => default,
            Some(value) => *value,
        }
    }

    fn handle_csi(&mut self, final_byte: char, params: &[usize]) {
        match final_byte {
            'H' | 'f' => {
                let row = Self::param(params, 0, 1) - 1;
                let col = Self::param(params, 1, 1) - 1;
                self.cursor_row = row.min(self.rows - 1);
                self.cursor_col = col.min(self.cols - 1);
                self.pending_wrap = false;
            }
            'A' => {
                self.cursor_row = self.cursor_row.saturating_sub(Self::param(params, 0, 1));
                self.pending_wrap = false;
            }
            'B' => {
                let row = self.cursor_row + Self::param(params, 0, 1);
                self.cursor_row = row.min(self.rows - 1);
                self.pending_wrap = false;
            }
            'C' => {
                let col = self.cursor_col + Self::param(params, 0, 1);
                self.cursor_col = col.min(self.cols - 1);
                self.pending_wrap = false;
            }
            'D' => {
                self.cursor_col = self.cursor_col.saturating_sub(Self::param(params, 0, 1));
                self.pending_wrap = false;
            }
            'G' => {
                let col = Self::param(params, 0, 1) - 1;
                self.cursor_col = col.min(self.cols - 1);
                self.pending_wrap = false;
            }
            'd' => {
                let row = Self::param(params, 0, 1) - 1;
                self.cursor_row = row.min(self.rows - 1);
                self.pending_wrap = false;
            }
            'E' => {
                let row = self.cursor_row + Self::param(params, 0, 1);
                self.cursor_row = row.min(self.rows - 1);
                self.cursor_col = 0;
                self.pending_wrap = false;
            }
            'F' => {
                self.cursor_row = self.cursor_row.saturating_sub(Self::param(params, 0, 1));
                self.cursor_col = 0;
                self.pending_wrap = false;
            }
            'J' => self.erase_display(params.first().copied().unwrap_or(0)),
            'K' => self.erase_line(params.first().copied().unwrap_or(0)),
            's' => self.saved_cursor = (self.cursor_row, self.cursor_col),
            'u' => {
                self.cursor_row = self.saved_cursor.0.min(self.rows - 1);
                self.cursor_col = self.saved_cursor.1.min(self.cols - 1);
                self.pending_wrap = false;
            }
            // SGR (m), modes (h/l), scroll regions (r) and others are accepted
            // and ignored until attributes/modes land in the next slice.
            _ => {}
        }
    }

    fn erase_line(&mut self, mode: usize) {
        let row_start = self.cursor_row * self.cols;
        let (from, to) = match mode {
            0 => (row_start + self.cursor_col, row_start + self.cols),
            1 => (row_start, row_start + self.cursor_col + 1),
            2 => (row_start, row_start + self.cols),
            _ => return,
        };
        for cell in &mut self.cells[from..to] {
            *cell = Cell::default();
        }
        if mode == 0 || mode == 2 {
            self.pending_wrap = false;
        }
    }

    fn erase_display(&mut self, mode: usize) {
        match mode {
            0 => {
                self.erase_line(0);
                let next_row = (self.cursor_row + 1) * self.cols;
                for cell in &mut self.cells[next_row..] {
                    *cell = Cell::default();
                }
            }
            1 => {
                self.erase_line(1);
                let row_start = self.cursor_row * self.cols;
                for cell in &mut self.cells[..row_start] {
                    *cell = Cell::default();
                }
            }
            2 | 3 => {
                for cell in &mut self.cells {
                    *cell = Cell::default();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_terminal_has_no_text() {
        let terminal = Terminal::new(4, 10);
        assert_eq!(terminal.screen_text(), "");
        assert_eq!(terminal.cursor(), (0, 0));
    }

    #[test]
    fn resize_preserves_overlap() {
        let mut terminal = Terminal::new(3, 5);
        terminal.feed("abcde\r\nfghij");
        terminal.resize(2, 3);
        assert_eq!(terminal.screen_text(), "abc\nfgh");
        assert_eq!(terminal.rows(), 2);
        assert_eq!(terminal.cols(), 3);
    }
}
