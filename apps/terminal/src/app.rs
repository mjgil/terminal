// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! egui front-end: multi-pane rendering (task 10) — tab bar, split rects from
//! the layout tree, focus visuals and per-pane grid painting of the pane's
//! cells without cloning full grids, then forwards keyboard input to the
//! focused pane's PTY.

use std::collections::BTreeMap;
use std::time::Duration;

use eframe::egui;
use terminal_core::{ArrowKey, Terminal};

use terminal::pane_render::{
    paint_pane, paint_tab_bar, pane_header, pane_rects, tab_rect, CellMetrics, TabItem,
    TAB_BAR_HEIGHT,
};
use terminal::pane_tree::{IdGen, PaneId, SplitAction, SplitAxis, TabTree};
use terminal::session_manager::SessionManager;

const ROWS: usize = 24;
const COLS: usize = 80;

struct PaneView {
    terminal: Terminal,
    session: usize,
}

struct TabState {
    title: String,
    tree: TabTree,
    panes: BTreeMap<PaneId, PaneView>,
}

pub struct TerminalApp {
    tabs: Vec<TabState>,
    active_tab: usize,
    ids: IdGen,
    sessions: SessionManager,
    metrics: CellMetrics,
}

impl TerminalApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut sessions = SessionManager::new();
        let mut ids = IdGen::new();
        let pane = ids.next_pane();
        let session = sessions
            .spawn_pane(ROWS as u16, COLS as u16)
            .expect("failed to spawn shell in a PTY");
        let mut panes = BTreeMap::new();
        panes.insert(
            pane,
            PaneView {
                terminal: Terminal::new(ROWS, COLS),
                session,
            },
        );
        let tab = TabState {
            title: "shell".to_string(),
            tree: TabTree::new(pane),
            panes,
        };
        Self {
            tabs: vec![tab],
            active_tab: 0,
            ids,
            sessions,
            metrics: CellMetrics::default(),
        }
    }

    /// Drain bounded per-frame output for every pane in every tab.
    fn drain_output(&mut self) {
        let mut chunks = Vec::new();
        self.sessions.drain_frame(&mut chunks);
        for (session_index, chunk) in chunks {
            for tab in &mut self.tabs {
                if let Some(view) = tab
                    .panes
                    .values_mut()
                    .find(|view| view.session == session_index)
                {
                    view.terminal.feed_bytes(&chunk);
                    let replies = view.terminal.take_replies();
                    if !replies.is_empty() {
                        if let Some(pane) = self.sessions.pane_mut(session_index) {
                            pane.write(&replies);
                        }
                    }
                }
            }
        }
    }

    /// Split the focused pane of the active tab along `action`.
    pub fn split_focused(&mut self, action: SplitAction) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let new_pane = self.ids.next_pane();
        let axis = SplitAxis::from_action(action);
        if !tab.tree.split_focused(axis, new_pane) {
            return;
        }
        if let Ok(session) = self.sessions.spawn_pane(ROWS as u16, COLS as u16) {
            tab.panes.insert(
                new_pane,
                PaneView {
                    terminal: Terminal::new(ROWS, COLS),
                    session,
                },
            );
        }
    }

    /// Close the focused pane; the last pane closes its tab.
    pub fn close_focused(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let target = tab.tree.focused;
        match tab.tree.close(target) {
            None => {
                if let Some(view) = tab.panes.remove(&target) {
                    self.sessions.close_pane(view.session);
                }
                self.tabs.remove(self.active_tab);
                self.active_tab = self.active_tab.min(self.tabs.len().saturating_sub(1));
            }
            Some((root, focused)) => {
                tab.tree.root = root;
                tab.tree.focused = focused;
                if let Some(view) = tab.panes.remove(&target) {
                    self.sessions.close_pane(view.session);
                }
            }
        }
    }

    /// Open a new single-pane tab.
    pub fn new_tab(&mut self) {
        let pane = self.ids.next_pane();
        if let Ok(session) = self.sessions.spawn_pane(ROWS as u16, COLS as u16) {
            let mut panes = BTreeMap::new();
            panes.insert(
                pane,
                PaneView {
                    terminal: Terminal::new(ROWS, COLS),
                    session,
                },
            );
            self.tabs.push(TabState {
                title: "shell".to_string(),
                tree: TabTree::new(pane),
                panes,
            });
            self.active_tab = self.tabs.len() - 1;
        }
    }

    /// Switch to tab `index` if valid.
    pub fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active_tab = index;
        }
    }

    fn menu_actions(&mut self, ui: &mut egui::Ui) {
        let mut chosen: Option<&'static str> = None;
        ui.horizontal(|ui| {
            if ui.button("+ Tab").clicked() {
                chosen = Some("tab");
            }
            if ui.button("Split Right").clicked() {
                chosen = Some("right");
            }
            if ui.button("Split Down").clicked() {
                chosen = Some("down");
            }
            if ui.button("Close Pane").clicked() {
                chosen = Some("close");
            }
        });
        match chosen {
            Some("tab") => self.new_tab(),
            Some("right") => self.split_focused(SplitAction::Right),
            Some("down") => self.split_focused(SplitAction::Down),
            Some("close") => self.close_focused(),
            _ => {}
        }
    }

    fn forward_input(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let focused = tab.tree.focused;
        let Some(view) = tab.panes.get(&focused) else {
            return;
        };
        let up = view.terminal.arrow_key(ArrowKey::Up).to_vec();
        let down = view.terminal.arrow_key(ArrowKey::Down).to_vec();
        let right = view.terminal.arrow_key(ArrowKey::Right).to_vec();
        let left = view.terminal.arrow_key(ArrowKey::Left).to_vec();
        let session_index = view.session;
        let mut bytes = Vec::new();
        let mut action: Option<&'static str> = None;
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
                        if modifiers.ctrl && modifiers.shift && !modifiers.alt {
                            match key {
                                egui::Key::T => action = Some("tab"),
                                egui::Key::W => action = Some("close"),
                                egui::Key::D => action = Some("right"),
                                egui::Key::S => action = Some("down"),
                                egui::Key::Tab => action = Some("next-tab"),
                                _ => {}
                            }
                            continue;
                        }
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
                            egui::Key::ArrowUp => bytes.extend_from_slice(&up),
                            egui::Key::ArrowDown => bytes.extend_from_slice(&down),
                            egui::Key::ArrowRight => bytes.extend_from_slice(&right),
                            egui::Key::ArrowLeft => bytes.extend_from_slice(&left),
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
        match action {
            Some("tab") => self.new_tab(),
            Some("close") => self.close_focused(),
            Some("right") => self.split_focused(SplitAction::Right),
            Some("down") => self.split_focused(SplitAction::Down),
            Some("next-tab") => {
                if !self.tabs.is_empty() {
                    self.select_tab((self.active_tab + 1) % self.tabs.len());
                }
            }
            _ => {}
        }
        if !bytes.is_empty() {
            if let Some(pane) = self.sessions.pane_mut(session_index) {
                pane.write(&bytes);
            }
        }
    }

    /// Draw the tab bar and every pane of the active tab; returns the number
    /// of painted glyphs (used by headless render tests).
    pub fn draw(&mut self, ui: &mut egui::Ui) -> usize {
        let full = ui.available_rect_before_wrap();
        let tab_bar = egui::Rect::from_min_size(
            full.min,
            egui::vec2(full.width(), TAB_BAR_HEIGHT.min(full.height())),
        );
        let active = self.active_tab;
        let tabs: Vec<TabItem> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| TabItem {
                title: tab.title.clone(),
                active: index == active,
            })
            .collect();
        paint_tab_bar(ui.painter(), tab_bar, &tabs);
        // Clicking a tab segment switches tabs.
        let response = ui.interact(tab_bar, ui.id().with("tab-bar"), egui::Sense::click());
        if response.clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                for index in 0..self.tabs.len() {
                    if tab_rect(tab_bar, self.tabs.len(), index).contains(pos) {
                        self.select_tab(index);
                        break;
                    }
                }
            }
        }

        let container =
            egui::Rect::from_min_max(egui::pos2(full.left(), tab_bar.bottom()), full.max);
        let mut painted = 0usize;
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return 0;
        };
        let rects = pane_rects(container, &tab.tree.root, self.metrics);
        let focused = tab.tree.focused;
        let mut clicked_pane = None;
        for (pane_id, rect, too_small) in rects {
            let Some(view) = tab.panes.get_mut(&pane_id) else {
                continue;
            };
            let (rows, cols) = self.metrics.grid_size(rect);
            if rows != view.terminal.rows() || cols != view.terminal.cols() {
                view.terminal.resize(rows, cols);
                if let Some(session) = self.sessions.pane_mut(view.session) {
                    session.resize(rows as u16, cols as u16);
                }
            }
            let is_focused = pane_id == focused;
            let title = view.terminal.title().map(str::to_string);
            let index: usize = tab
                .tree
                .panes()
                .iter()
                .position(|pane| *pane == pane_id)
                .unwrap_or(0);
            let header = pane_header(index, title.as_deref(), is_focused);
            painted += paint_pane(
                ui.painter(),
                rect,
                &view.terminal,
                self.metrics,
                is_focused,
                Some(&header),
            );
            if too_small {
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "pane too small",
                    egui::FontId::proportional(11.0),
                    egui::Color32::from_rgb(220, 170, 90),
                );
            }
            let response = ui.interact(
                rect,
                ui.id().with(("pane", pane_id.0)),
                egui::Sense::click(),
            );
            if response.clicked() {
                clicked_pane = Some(pane_id);
            }
        }
        if let Some(pane_id) = clicked_pane {
            tab.tree.focus(pane_id);
        }
        painted
    }
}

impl eframe::App for TerminalApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_output();
        self.forward_input(ctx);

        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            self.menu_actions(ui);
        });
        egui::CentralPanel::default().show(ctx, |ui| {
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
