// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! egui front-end: renders the terminal-core grid and forwards keyboard input
//! to the shell's PTY.

use std::time::Duration;

use eframe::egui;
use terminal_core::{ArrowKey, Color, Terminal};

use terminal::session_manager::{SessionManager, FRAME_DRAIN_BYTES};

const ROWS: usize = 24;
const COLS: usize = 80;
const FONT_SIZE: f32 = 14.0;
const LINE_HEIGHT: f32 = 17.0;
const CHAR_WIDTH: f32 = 8.4;
const PADDING: f32 = 8.0;

pub struct TerminalApp {
    terminal: Terminal,
    sessions: SessionManager,
}

impl TerminalApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut sessions = SessionManager::new();
        sessions
            .spawn_pane(ROWS as u16, COLS as u16)
            .expect("failed to spawn shell in a PTY");
        Self {
            terminal: Terminal::new(ROWS, COLS),
            sessions,
        }
    }

    fn drain_output(&mut self) {
        // Bounded per-frame drain (task 8): at most FRAME_DRAIN_BYTES per pane
        // per frame, round-robin across panes so no pane starves another.
        let mut chunks = Vec::new();
        self.sessions.drain_frame(&mut chunks);
        for (_pane_id, chunk) in chunks {
            self.terminal.feed_bytes(&chunk);
            if chunk.len() >= FRAME_DRAIN_BYTES {
                // More is queued: ask for another frame promptly.
                // (request_repaint_after in update() already polls at ~60 Hz.)
            }
        }
        // DSR/CPR replies (CSI 5n / 6n) are queued by the core; write them
        // back to the PTY so full-screen apps get their cursor reports.
        let replies = self.terminal.take_replies();
        if !replies.is_empty() {
            if let Some(pane) = self.sessions.pane_mut(0) {
                pane.write(&replies);
            }
        }
    }

    fn forward_input(&mut self, ctx: &egui::Context) {
        let mut bytes = Vec::new();
        let up = self.terminal.arrow_key(ArrowKey::Up);
        let down = self.terminal.arrow_key(ArrowKey::Down);
        let right = self.terminal.arrow_key(ArrowKey::Right);
        let left = self.terminal.arrow_key(ArrowKey::Left);
        ctx.input(|input| {
            for event in &input.events {
                match event {
                    egui::Event::Text(text) => bytes.extend_from_slice(text.as_bytes()),
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => {
                        if modifiers.ctrl && !modifiers.command && !modifiers.alt {
                            if let Some(byte) = ctrl_byte(*key) {
                                bytes.push(byte);
                                continue;
                            }
                        }
                        match key {
                            egui::Key::Enter => bytes.push(b'\r'),
                            egui::Key::Backspace => bytes.push(0x7f),
                            egui::Key::Tab => bytes.push(b'\t'),
                            egui::Key::Escape => bytes.push(0x1b),
                            egui::Key::ArrowUp => bytes.extend_from_slice(up),
                            egui::Key::ArrowDown => bytes.extend_from_slice(down),
                            egui::Key::ArrowRight => bytes.extend_from_slice(right),
                            egui::Key::ArrowLeft => bytes.extend_from_slice(left),
                            egui::Key::Home => bytes.extend_from_slice(b"\x1b[H"),
                            egui::Key::End => bytes.extend_from_slice(b"\x1b[F"),
                            egui::Key::Delete => bytes.extend_from_slice(b"\x1b[3~"),
                            egui::Key::PageUp => bytes.extend_from_slice(b"\x1b[5~"),
                            egui::Key::PageDown => bytes.extend_from_slice(b"\x1b[6~"),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        });
        if !bytes.is_empty() {
            if let Some(pane) = self.sessions.pane_mut(0) {
                pane.write(&bytes);
            }
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let (rect, _response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        self.sync_grid_size(rect);
        let painter = ui.painter_at(rect);
        let font = egui::FontId::monospace(FONT_SIZE);

        for row in 0..self.terminal.rows() {
            for col in 0..self.terminal.cols() {
                let Some(cell) = self.terminal.cell(row, col) else {
                    continue;
                };
                let at = egui::pos2(
                    rect.left() + PADDING + col as f32 * CHAR_WIDTH,
                    rect.top() + PADDING + row as f32 * LINE_HEIGHT,
                );
                let glyph_rect = egui::Rect::from_min_size(at, egui::vec2(CHAR_WIDTH, LINE_HEIGHT));

                let attrs = cell.attrs;
                let fg = resolve_color(cell.fg, DEFAULT_FG, attrs.bold);
                let bg = resolve_color(cell.bg, DEFAULT_BG, false);

                // Reverse video swaps foreground and background.
                let (fg, bg) = if attrs.reverse { (bg, fg) } else { (fg, bg) };
                if bg != DEFAULT_BG || attrs.reverse {
                    painter.rect_filled(glyph_rect, 0.0, bg);
                }
                if cell.ch == ' ' || attrs.hidden {
                    continue;
                }
                painter.text(at, egui::Align2::LEFT_TOP, cell.ch, font.clone(), fg);

                if attrs.underline {
                    let y = glyph_rect.bottom() - 1.0;
                    painter.line_segment(
                        [
                            egui::pos2(glyph_rect.left(), y),
                            egui::pos2(glyph_rect.right(), y),
                        ],
                        egui::Stroke::new(1.0, fg),
                    );
                }
                if attrs.strike {
                    let y = glyph_rect.center().y;
                    painter.line_segment(
                        [
                            egui::pos2(glyph_rect.left(), y),
                            egui::pos2(glyph_rect.right(), y),
                        ],
                        egui::Stroke::new(1.0, fg),
                    );
                }
            }
        }

        let (row, col) = self.terminal.cursor();
        let cursor = egui::Rect::from_min_size(
            egui::pos2(
                rect.left() + PADDING + col as f32 * CHAR_WIDTH,
                rect.top() + PADDING + row as f32 * LINE_HEIGHT,
            ),
            egui::vec2(CHAR_WIDTH, LINE_HEIGHT),
        );
        painter.rect_filled(
            cursor,
            0.0,
            egui::Color32::from_rgba_unmultiplied(200, 220, 255, 90),
        );
    }

    /// Fit the terminal grid and the PTY window to the available pixel area.
    fn sync_grid_size(&mut self, rect: egui::Rect) {
        let usable = (rect.size() - egui::vec2(PADDING * 2.0, PADDING * 2.0)).max(egui::Vec2::ZERO);
        let rows = ((usable.y / LINE_HEIGHT).floor() as usize).max(1);
        let cols = ((usable.x / CHAR_WIDTH).floor() as usize).max(1);
        if rows == self.terminal.rows() && cols == self.terminal.cols() {
            return;
        }
        self.terminal.resize(rows, cols);
        if let Some(pane) = self.sessions.pane_mut(0) {
            pane.resize(rows as u16, cols as u16);
        }
    }
}

const DEFAULT_FG: egui::Color32 = egui::Color32::from_rgb(220, 220, 220);
const DEFAULT_BG: egui::Color32 = egui::Color32::from_rgb(18, 20, 24);

/// xterm's 16 ANSI colours, the 6x6x6 colour cube (16-231) and the 24-step
/// grayscale ramp (232-255).
fn ansi_color(index: u8) -> egui::Color32 {
    const ANIS: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 0, 0),
        (0, 205, 0),
        (205, 205, 0),
        (0, 0, 238),
        (205, 0, 205),
        (0, 205, 205),
        (229, 229, 229),
        (127, 127, 127),
        (255, 0, 0),
        (0, 255, 0),
        (255, 255, 0),
        (92, 92, 255),
        (255, 0, 255),
        (0, 255, 255),
        (255, 255, 255),
    ];
    match index {
        0..=15 => {
            let (r, g, b) = ANIS[index as usize];
            egui::Color32::from_rgb(r, g, b)
        }
        16..=231 => {
            let i = index - 16;
            let steps = [0u8, 95, 135, 175, 215, 255];
            let r = steps[(i / 36) as usize];
            let g = steps[((i / 6) % 6) as usize];
            let b = steps[(i % 6) as usize];
            egui::Color32::from_rgb(r, g, b)
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            egui::Color32::from_gray(level)
        }
    }
}

fn resolve_color(color: Color, default: egui::Color32, bold: bool) -> egui::Color32 {
    match color {
        Color::Default => default,
        Color::Indexed(index) => {
            // Bold brightens the 8 base colours, like most terminals.
            let index = if bold && index < 8 { index + 8 } else { index };
            ansi_color(index)
        }
        Color::Rgb(r, g, b) => egui::Color32::from_rgb(r, g, b),
    }
}

impl eframe::App for TerminalApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_output();
        self.forward_input(ctx);

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, egui::Color32::from_rgb(18, 20, 24));
            self.draw(ui);
        });

        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

fn ctrl_byte(key: egui::Key) -> Option<u8> {
    use egui::Key::*;
    Some(match key {
        A => 0x01,
        B => 0x02,
        C => 0x03,
        D => 0x04,
        E => 0x05,
        F => 0x06,
        G => 0x07,
        H => 0x08,
        I => 0x09,
        J => 0x0a,
        K => 0x0b,
        L => 0x0c,
        M => 0x0d,
        N => 0x0e,
        O => 0x0f,
        P => 0x10,
        Q => 0x11,
        R => 0x12,
        S => 0x13,
        T => 0x14,
        U => 0x15,
        V => 0x16,
        W => 0x17,
        X => 0x18,
        Y => 0x19,
        Z => 0x1a,
        _ => return None,
    })
}
