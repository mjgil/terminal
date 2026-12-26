//! egui front-end: renders the terminal-core grid and forwards keyboard input
//! to the shell's PTY.

use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use eframe::egui;
use terminal_core::Terminal;

use crate::session::Session;

const ROWS: usize = 24;
const COLS: usize = 80;
const FONT_SIZE: f32 = 14.0;
const LINE_HEIGHT: f32 = 17.0;
const CHAR_WIDTH: f32 = 8.4;
const PADDING: f32 = 8.0;

pub struct TerminalApp {
    terminal: Terminal,
    rx: Receiver<Vec<u8>>,
    session: Session,
}

impl TerminalApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let (tx, rx) = mpsc::channel();
        let session =
            Session::spawn(ROWS as u16, COLS as u16, tx).expect("failed to spawn shell in a PTY");
        Self {
            terminal: Terminal::new(ROWS, COLS),
            rx,
            session,
        }
    }

    fn drain_output(&mut self) {
        while let Ok(chunk) = self.rx.try_recv() {
            self.terminal.feed_bytes(&chunk);
        }
    }

    fn forward_input(&mut self, ctx: &egui::Context) {
        let mut bytes = Vec::new();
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
                            egui::Key::ArrowUp => bytes.extend_from_slice(b"\x1b[A"),
                            egui::Key::ArrowDown => bytes.extend_from_slice(b"\x1b[B"),
                            egui::Key::ArrowRight => bytes.extend_from_slice(b"\x1b[C"),
                            egui::Key::ArrowLeft => bytes.extend_from_slice(b"\x1b[D"),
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
            self.session.write(&bytes);
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let (rect, _response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        self.sync_grid_size(rect);
        let painter = ui.painter_at(rect);
        let font = egui::FontId::monospace(FONT_SIZE);
        let color = egui::Color32::from_gray(220);

        for (row, line) in self.terminal.screen_lines().iter().enumerate() {
            let pos = egui::pos2(
                rect.left() + PADDING,
                rect.top() + PADDING + row as f32 * LINE_HEIGHT,
            );
            painter.text(pos, egui::Align2::LEFT_TOP, line, font.clone(), color);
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
        self.session.resize(rows as u16, cols as u16);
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
