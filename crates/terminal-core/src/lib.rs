// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! `terminal-core` is a small, dependency-free terminal emulator core.
//!
//! It owns the VT parser, screen grid, cursor, scrollback-less viewport and
//! text formatter. It has no UI, no PTY and no external dependencies so it can
//! be reused by the desktop app, tests, or headless automation.
//!
//! Scope of this slice: printable Unicode text (single-cell width),
//! CR/LF/BS/TAB, SGR attributes and 16/256/24-bit colours, cursor movement
//! (`CSI H/f/A/B/C/D/E/F/G/d/a/e/s/u`), erase (`CSI J/K/X`), insert/delete
//! (`CSI @/P/L/M`), scroll (`CSI S/T`), OSC skipping, and vertical scrolling.
//! Wide characters, alternate screens, scroll regions and the full conformance
//! matrix are tracked in `docs/protocol-coverage.md` and `docs/architecture.md`.

mod bounds;
pub use bounds::{
    truncate_command, truncate_history_entry, truncate_output_line, DiscardCounters, OscPayload,
    ParserBounds, CSI_MAX_BYTES, HISTORY_COMMAND_MAX_BYTES, HISTORY_OUTPUT_LINE_MAX_BYTES,
    OSC52_CLIPBOARD_MAX_BYTES, OSC_SMALL_MAX_BYTES, OSC_UNKNOWN_MAX_BYTES, UTF8_MAX_BYTES,
};

/// A terminal colour: the default foreground/background, an ANSI palette index
/// (0-15 standard/bright, 16-231 6x6x6 cube, 232-255 grayscale), or RGB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// SGR text attributes carried by every cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Attrs {
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub blink: bool,
    pub reverse: bool,
    pub hidden: bool,
    pub strike: bool,
}

/// One screen cell: a character plus the pen it was written with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: Color,
    pub bg: Color,
    pub attrs: Attrs,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            fg: Color::Default,
            bg: Color::Default,
            attrs: Attrs::default(),
        }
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
    saved_pen: (Color, Color, Attrs),
    pen_fg: Color,
    pen_bg: Color,
    pen_attrs: Attrs,
    state: ParseState,
    csi: String,
    csi_overflow: bool,
    utf8: Vec<u8>,
    bounds: ParserBounds,
    osc: Vec<u8>,
    osc_overflow: bool,
    osc_overflow_selector: Option<u32>,
    discarded: DiscardCounters,
    last_osc: Option<OscPayload>,
    last_osc_superseded: u64,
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
            saved_pen: (Color::Default, Color::Default, Attrs::default()),
            pen_fg: Color::Default,
            pen_bg: Color::Default,
            pen_attrs: Attrs::default(),
            state: ParseState::Ground,
            csi: String::new(),
            csi_overflow: false,
            utf8: Vec::new(),
            bounds: ParserBounds::default(),
            osc: Vec::new(),
            osc_overflow: false,
            osc_overflow_selector: None,
            discarded: DiscardCounters::default(),
            last_osc: None,
            last_osc_superseded: 0,
        }
    }

    /// Replace the parser bounds (used to configure `clipboard_max_bytes`).
    pub fn set_bounds(&mut self, bounds: ParserBounds) {
        self.bounds = bounds;
    }

    /// Current parser bounds.
    pub fn bounds(&self) -> &ParserBounds {
        &self.bounds
    }

    /// Counters for input discarded because it exceeded a parser bound.
    pub fn discarded(&self) -> DiscardCounters {
        self.discarded
    }

    /// The most recent OSC payload that fit inside its class cap, if any.
    /// Consumers clear it with [`Terminal::take_osc`].
    pub fn last_osc(&self) -> Option<&OscPayload> {
        self.last_osc.as_ref()
    }

    /// Take the most recent bounded OSC payload, leaving `None` behind.
    pub fn take_osc(&mut self) -> Option<OscPayload> {
        self.last_osc.take()
    }

    /// Number of OSC payloads dropped because a newer one replaced them
    /// before the app consumed them (single-slot inbox).
    pub fn osc_superseded(&self) -> u64 {
        self.last_osc_superseded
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

    /// The cell at `(row, col)`, or `None` when the coordinates are off-screen.
    pub fn cell(&self, row: usize, col: usize) -> Option<Cell> {
        if row < self.rows && col < self.cols {
            Some(self.cells[row * self.cols + col])
        } else {
            None
        }
    }

    /// The current pen foreground colour.
    pub fn pen_fg(&self) -> Color {
        self.pen_fg
    }

    /// The current pen background colour.
    pub fn pen_bg(&self) -> Color {
        self.pen_bg
    }

    /// The current pen attributes.
    pub fn pen_attrs(&self) -> Attrs {
        self.pen_attrs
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
                        self.finish_osc(true);
                    } else {
                        self.state = ParseState::Osc;
                        self.osc_byte(byte);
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

    fn reset_pen(&mut self) {
        self.pen_fg = Color::Default;
        self.pen_bg = Color::Default;
        self.pen_attrs = Attrs::default();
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
                self.csi_overflow = false;
                self.state = ParseState::Csi;
            }
            b']' => {
                self.osc.clear();
                self.osc_overflow = false;
                self.osc_overflow_selector = None;
                self.state = ParseState::Osc;
            }
            b'7' => {
                self.saved_cursor = (self.cursor_row, self.cursor_col);
                self.saved_pen = (self.pen_fg, self.pen_bg, self.pen_attrs);
                self.state = ParseState::Ground;
            }
            b'8' => {
                self.cursor_row = self.saved_cursor.0.min(self.rows - 1);
                self.cursor_col = self.saved_cursor.1.min(self.cols - 1);
                (self.pen_fg, self.pen_bg, self.pen_attrs) = self.saved_pen;
                self.pending_wrap = false;
                self.state = ParseState::Ground;
            }
            b'c' => {
                let bounds = self.bounds.clone();
                *self = Self::new(self.rows, self.cols);
                self.bounds = bounds;
            }
            _ => self.state = ParseState::Ground,
        }
    }

    fn csi_byte(&mut self, byte: u8) {
        if (0x40..=0x7e).contains(&byte) {
            let final_byte = byte as char;
            self.state = ParseState::Ground;
            if self.csi_overflow {
                self.discarded.csi_over_cap += 1;
            } else {
                let params = self.parse_params();
                self.handle_csi(final_byte, &params);
            }
        } else if (0x20..=0x3f).contains(&byte) {
            if self.csi.len() >= self.bounds.csi_max_bytes {
                self.csi_overflow = true;
            } else if !self.csi_overflow {
                self.csi.push(byte as char);
            }
        } else {
            self.state = ParseState::Ground;
        }
    }

    fn osc_byte(&mut self, byte: u8) {
        match byte {
            0x07 => {
                self.state = ParseState::Ground;
                self.finish_osc(false);
            }
            0x1b => self.state = ParseState::OscEscape,
            _ => {
                let buffer_cap = self
                    .bounds
                    .clipboard_max_bytes
                    .max(self.bounds.osc_small_max_bytes);
                if !self.osc_overflow && self.osc.len() < buffer_cap {
                    self.osc.push(byte);
                } else {
                    if !self.osc_overflow {
                        self.osc_overflow_selector = Self::osc_selector(&self.osc);
                    }
                    self.osc_overflow = true;
                    self.osc.clear();
                }
            }
        }
    }

    /// Parse the numeric OSC selector (leading digits before `;`).
    fn osc_selector(prefix: &[u8]) -> Option<u32> {
        let mut value: u32 = 0;
        let mut digits = 0usize;
        for &byte in prefix {
            if byte.is_ascii_digit() {
                value = value
                    .saturating_mul(10)
                    .saturating_add(u32::from(byte - b'0'));
                digits += 1;
                if digits > 6 {
                    return None;
                }
            } else if byte == b';' {
                break;
            } else {
                return None;
            }
        }
        if digits == 0 {
            None
        } else {
            Some(value)
        }
    }

    /// Finish an OSC sequence: accept it only when it fit its class cap and
    /// the class policy allows it (OSC 52 read denied by default).
    fn finish_osc(&mut self, terminated_by_st: bool) {
        if self.osc_overflow {
            if self.osc_overflow_selector == Some(52) {
                self.discarded.osc_refused += 1;
            } else {
                self.discarded.osc_over_cap += 1;
            }
            self.osc.clear();
            self.osc_overflow = false;
            self.osc_overflow_selector = None;
            return;
        }
        let raw = String::from_utf8_lossy(&self.osc).into_owned();
        self.osc.clear();
        let selector = Self::osc_selector(raw.as_bytes());
        let cap = self.bounds.osc_cap(selector);
        if raw.len() > cap && selector != Some(52) {
            self.discarded.osc_over_cap += 1;
            return;
        }
        match selector {
            Some(52) => {
                // OSC 52 "<selection>;<payload>": payload "?" is a read query.
                let body = raw.split_once(';').map(|(_, body)| body).unwrap_or("");
                let payload = body.rsplit_once(';').map(|(_, p)| p).unwrap_or(body);
                if payload == "?" {
                    if !self.bounds.allow_clipboard_read {
                        self.discarded.osc_refused += 1;
                        return;
                    }
                } else if body.len() > self.bounds.clipboard_max_bytes {
                    self.discarded.osc_refused += 1;
                    return;
                }
            }
            Some(0) | Some(2) | Some(8) | Some(133) | Some(4) | Some(10) | Some(11) | Some(12)
            | Some(104) | Some(110) | Some(111) | Some(112) => {}
            _ => {
                self.discarded.osc_unknown += 1;
                return;
            }
        }
        if self.last_osc.is_some() {
            self.last_osc_superseded += 1;
        }
        self.discarded.osc_accepted += 1;
        let mut payload = OscPayload::parse(&raw);
        payload.terminated_by_st = terminated_by_st;
        self.last_osc = Some(payload);
    }

    fn push_utf8(&mut self, byte: u8) {
        if self.utf8.len() >= UTF8_MAX_BYTES {
            self.utf8.clear();
            self.discarded.utf8_invalid += 1;
        }
        self.utf8.push(byte);
        loop {
            match std::str::from_utf8(&self.utf8) {
                Ok(text) => {
                    if let Some(ch) = text.chars().next() {
                        self.put_char(ch);
                    }
                    self.utf8.clear();
                    return;
                }
                Err(err) if err.error_len().is_some() => {
                    // Drop the invalid prefix bytes and retry the remainder.
                    self.discarded.utf8_invalid += 1;
                    let valid = err.valid_up_to();
                    let skip = valid + err.error_len().unwrap_or(1);
                    self.utf8.drain(..skip.min(self.utf8.len()));
                    if self.utf8.is_empty() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    }

    fn put_char(&mut self, ch: char) {
        if self.pending_wrap {
            self.cursor_col = 0;
            self.line_feed();
            self.pending_wrap = false;
        }
        let index = self.cursor_row * self.cols + self.cursor_col;
        self.cells[index] = Cell {
            ch,
            fg: self.pen_fg,
            bg: self.pen_bg,
            attrs: self.pen_attrs,
        };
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

    fn scroll_down(&mut self, count: usize) {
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
        self.cells
            .copy_within(..(self.rows - count) * self.cols, count * self.cols);
        for cell in &mut self.cells[..count * self.cols] {
            *cell = Cell::default();
        }
    }

    fn parse_params(&self) -> Vec<usize> {
        if self.csi.is_empty() {
            return Vec::new();
        }
        self.csi
            .trim_start_matches(['?', '>', '!'])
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
            'C' | 'a' => {
                let col = self.cursor_col + Self::param(params, 0, 1);
                self.cursor_col = col.min(self.cols - 1);
                self.pending_wrap = false;
            }
            'D' => {
                self.cursor_col = self.cursor_col.saturating_sub(Self::param(params, 0, 1));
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
            'G' | '`' => {
                let col = Self::param(params, 0, 1) - 1;
                self.cursor_col = col.min(self.cols - 1);
                self.pending_wrap = false;
            }
            'd' => {
                let row = Self::param(params, 0, 1) - 1;
                self.cursor_row = row.min(self.rows - 1);
                self.pending_wrap = false;
            }
            'e' => {
                let row = self.cursor_row + Self::param(params, 0, 1);
                self.cursor_row = row.min(self.rows - 1);
                self.pending_wrap = false;
            }
            'J' => self.erase_display(params.first().copied().unwrap_or(0)),
            'K' => self.erase_line(params.first().copied().unwrap_or(0)),
            'X' => self.erase_chars(Self::param(params, 0, 1)),
            '@' => self.insert_chars(Self::param(params, 0, 1)),
            'P' => self.delete_chars(Self::param(params, 0, 1)),
            'L' => self.insert_lines(Self::param(params, 0, 1)),
            'M' => self.delete_lines(Self::param(params, 0, 1)),
            'S' => self.scroll_up(Self::param(params, 0, 1)),
            'T' => self.scroll_down(Self::param(params, 0, 1)),
            'm' => self.handle_sgr(params),
            's' => {
                self.saved_cursor = (self.cursor_row, self.cursor_col);
                self.saved_pen = (self.pen_fg, self.pen_bg, self.pen_attrs);
            }
            'u' => {
                self.cursor_row = self.saved_cursor.0.min(self.rows - 1);
                self.cursor_col = self.saved_cursor.1.min(self.cols - 1);
                self.pending_wrap = false;
            }
            // DSR ('n'), modes ('h'/'l'), scroll regions ('r') and others are
            // accepted and ignored until they land in a later slice.
            _ => {}
        }
    }

    fn handle_sgr(&mut self, params: &[usize]) {
        if params.is_empty() {
            self.reset_pen();
            return;
        }
        let mut index = 0;
        while index < params.len() {
            let code = params[index];
            match code {
                0 => self.reset_pen(),
                1 => self.pen_attrs.bold = true,
                2 => self.pen_attrs.dim = true,
                3 => self.pen_attrs.italic = true,
                4 => self.pen_attrs.underline = true,
                5 | 6 => self.pen_attrs.blink = true,
                7 => self.pen_attrs.reverse = true,
                8 => self.pen_attrs.hidden = true,
                9 => self.pen_attrs.strike = true,
                22 => {
                    self.pen_attrs.bold = false;
                    self.pen_attrs.dim = false;
                }
                23 => self.pen_attrs.italic = false,
                24 => self.pen_attrs.underline = false,
                25 => self.pen_attrs.blink = false,
                27 => self.pen_attrs.reverse = false,
                28 => self.pen_attrs.hidden = false,
                29 => self.pen_attrs.strike = false,
                30..=37 => self.pen_fg = Color::Indexed((code - 30) as u8),
                39 => self.pen_fg = Color::Default,
                40..=47 => self.pen_bg = Color::Indexed((code - 40) as u8),
                49 => self.pen_bg = Color::Default,
                90..=97 => self.pen_fg = Color::Indexed((code - 90 + 8) as u8),
                100..=107 => self.pen_bg = Color::Indexed((code - 100 + 8) as u8),
                38 | 48 => {
                    if let Some((color, used)) = Self::extended_color(&params[index..]) {
                        if code == 38 {
                            self.pen_fg = color;
                        } else {
                            self.pen_bg = color;
                        }
                        index += used;
                    }
                }
                _ => {}
            }
            index += 1;
        }
    }

    /// Parse `5;n` (256-colour) or `2;r;g;b` (24-bit) after a 38/48 code.
    /// Returns the colour and how many extra parameters were consumed.
    fn extended_color(rest: &[usize]) -> Option<(Color, usize)> {
        match rest.get(1)? {
            5 => {
                let index = (*rest.get(2)?).min(255) as u8;
                Some((Color::Indexed(index), 2))
            }
            2 => {
                let r = (*rest.get(2)?).min(255) as u8;
                let g = (*rest.get(3)?).min(255) as u8;
                let b = (*rest.get(4)?).min(255) as u8;
                Some((Color::Rgb(r, g, b), 4))
            }
            _ => None,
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

    fn erase_chars(&mut self, count: usize) {
        let row_start = self.cursor_row * self.cols;
        let from = row_start + self.cursor_col;
        let to = row_start + (self.cursor_col + count).min(self.cols);
        for cell in &mut self.cells[from..to] {
            *cell = Cell::default();
        }
    }

    fn insert_chars(&mut self, count: usize) {
        let count = count.min(self.cols - self.cursor_col);
        let row_start = self.cursor_row * self.cols;
        let col = self.cursor_col;
        for index in (col + count..self.cols).rev() {
            self.cells[row_start + index] = self.cells[row_start + index - count];
        }
        for index in col..col + count {
            self.cells[row_start + index] = Cell::default();
        }
        self.pending_wrap = false;
    }

    fn delete_chars(&mut self, count: usize) {
        let count = count.min(self.cols - self.cursor_col);
        let row_start = self.cursor_row * self.cols;
        let col = self.cursor_col;
        for index in col..self.cols - count {
            self.cells[row_start + index] = self.cells[row_start + index + count];
        }
        for index in self.cols - count..self.cols {
            self.cells[row_start + index] = Cell::default();
        }
        self.pending_wrap = false;
    }

    fn insert_lines(&mut self, count: usize) {
        let count = count.min(self.rows - self.cursor_row);
        let row_start = self.cursor_row * self.cols;
        for index in (row_start + count * self.cols..self.rows * self.cols).rev() {
            self.cells[index] = self.cells[index - count * self.cols];
        }
        for cell in &mut self.cells[row_start..row_start + count * self.cols] {
            *cell = Cell::default();
        }
        self.cursor_col = 0;
        self.pending_wrap = false;
    }

    fn delete_lines(&mut self, count: usize) {
        let count = count.min(self.rows - self.cursor_row);
        let row_start = self.cursor_row * self.cols;
        let tail = self.rows * self.cols;
        self.cells
            .copy_within(row_start + count * self.cols..tail, row_start);
        for cell in &mut self.cells[tail - count * self.cols..] {
            *cell = Cell::default();
        }
        self.cursor_col = 0;
        self.pending_wrap = false;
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

    #[test]
    fn sgr_sets_and_resets_pen() {
        let mut terminal = Terminal::new(2, 10);
        terminal.feed("\x1b[1;3;31;44mX");
        let cell = terminal.cell(0, 0).unwrap();
        assert_eq!(cell.ch, 'X');
        assert!(cell.attrs.bold);
        assert!(cell.attrs.italic);
        assert_eq!(cell.fg, Color::Indexed(1));
        assert_eq!(cell.bg, Color::Indexed(4));
        terminal.feed("\x1b[0mY");
        let cell = terminal.cell(0, 1).unwrap();
        assert_eq!(cell.fg, Color::Default);
        assert_eq!(cell.bg, Color::Default);
        assert_eq!(cell.attrs, Attrs::default());
    }

    #[test]
    fn sgr_extended_colours() {
        let mut terminal = Terminal::new(2, 10);
        terminal.feed("\x1b[38;5;196ma\x1b[48;2;1;2;3mb");
        assert_eq!(terminal.cell(0, 0).unwrap().fg, Color::Indexed(196));
        assert_eq!(terminal.cell(0, 0).unwrap().ch, 'a');
        assert_eq!(terminal.cell(0, 1).unwrap().bg, Color::Rgb(1, 2, 3));
        assert_eq!(terminal.cell(0, 1).unwrap().ch, 'b');
    }
}
