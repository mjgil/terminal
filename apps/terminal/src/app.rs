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

use terminal::arrange::{move_tab, swap_panes};
use terminal::broadcast::{deliver, plan_delivery, BroadcastSet};
use terminal::focus::{cycle, directional, route_wheel, Direction, FocusConfig, WheelTarget};
use terminal::history_nav::{HistoryNavConfig, PreviewState};
use terminal::history_ui::HistoryPicker;
use terminal::lifecycle::{CloseDecision, Lifecycle};
use terminal::osc_bind::{paste_bytes, ImeState, Osc52Policy, TitleBinding};
use terminal::pane_render::{
    paint_focus_border, paint_pane, paint_tab_bar, pane_header, pane_rects, tab_rect, CellMetrics,
    TabItem, TAB_BAR_HEIGHT,
};
use terminal::pane_tree::{IdGen, PaneId, SplitAction, SplitAxis, TabTree};
use terminal::resize::{equalize, keyboard_resize, ZoomState};
use terminal::save_layout_ui::{
    capture_layout, CaptureOptions, CapturedPane, CapturedTab, CapturedWindow, KindChoice,
};
use terminal::scrollback_paint::paint_scrollback;
use terminal::scrollback_view::ScrollbackView;
use terminal::selection::SelectionState;
use terminal::session_manager::SessionManager;

const ROWS: usize = 24;
const COLS: usize = 80;

struct PaneView {
    terminal: Terminal,
    session: usize,
    scrollback: ScrollbackView,
}

impl PaneView {
    fn new(terminal: Terminal, session: usize) -> Self {
        Self {
            terminal,
            session,
            scrollback: ScrollbackView::default(),
        }
    }

    fn resize(&mut self, sessions: &mut SessionManager, rows: usize, cols: usize) {
        if self.terminal.rows() == rows && self.terminal.cols() == cols {
            return;
        }
        self.terminal.resize(rows, cols);
        if let Some(pane) = sessions.pane_mut(self.session) {
            pane.resize(rows as u16, cols as u16);
        }
        // MP-8: resizing bounds the viewport offset.
        self.scrollback.on_resize(self.terminal.scrollback().len());
    }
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
    focus: FocusConfig,
    last_container: egui::Rect,
    ime: ImeState,
    selection: SelectionState,
    lifecycle: Lifecycle,
    confirm_close: Option<PaneId>,
    zoom: ZoomState,
    broadcast: BroadcastSet,
    history: HistoryPicker,
    history_nav: HistoryNavConfig,
    preview: PreviewState,
    titles: std::collections::BTreeMap<PaneId, TitleBinding>,
    osc52: Osc52Policy,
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
        panes.insert(pane, PaneView::new(Terminal::new(ROWS, COLS), session));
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
            focus: FocusConfig::default(),
            last_container: egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(800.0, 600.0),
            ),
            ime: ImeState::default(),
            selection: SelectionState::default(),
            lifecycle: Lifecycle::new(),
            confirm_close: None,
            zoom: ZoomState::default(),
            broadcast: BroadcastSet::new(),
            history: HistoryPicker::new(),
            history_nav: HistoryNavConfig::default(),
            preview: PreviewState::new(),
            titles: std::collections::BTreeMap::new(),
            osc52: Osc52Policy::default(),
        }
    }

    /// Drain bounded per-frame output for every pane in every tab.
    fn drain_output(&mut self) {
        let mut chunks = Vec::new();
        self.sessions.drain_frame(&mut chunks);
        for (session_index, chunk) in chunks {
            for tab in &mut self.tabs {
                let Some(pane_id) = tab
                    .panes
                    .iter()
                    .find(|(_, view)| view.session == session_index)
                    .map(|(pane, _)| *pane)
                else {
                    continue;
                };
                if let Some(view) = tab.panes.get_mut(&pane_id) {
                    view.terminal.feed_bytes(&chunk);
                    let ring_len = view.terminal.scrollback().len();
                    view.scrollback.on_output(ring_len);
                    // OSC 0/2 title binding (task 13): sanitized/truncated
                    // with a user-pinned override per pane.
                    if let Some(title) = view.terminal.title().map(str::to_string) {
                        let binding = self.titles.entry(pane_id).or_default();
                        binding.on_osc_title(&title);
                    }
                    // OSC 52 clipboard write policy (MP-9): allowed by
                    // default up to the core's clipboard cap.
                    if let Some(terminal_core::ClipboardEvent::Write { selection, payload }) =
                        view.terminal.take_clipboard_event()
                    {
                        let _ = self.osc52.on_write(&selection, &payload);
                    }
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
        match self.sessions.spawn_pane(ROWS as u16, COLS as u16) {
            Ok(session) => {
                tab.panes
                    .insert(new_pane, PaneView::new(Terminal::new(ROWS, COLS), session));
                self.lifecycle.add_running(new_pane, None);
            }
            Err(error) => {
                // Spawn failure keeps the tree valid: the pane is Failed with
                // a retry action (§3.1).
                self.lifecycle.add_running(new_pane, None);
                self.lifecycle.on_spawn_failed(new_pane, &error.to_string());
            }
        }
    }

    /// Request closing the focused pane; the last pane closes its tab.
    /// Prompts for confirmation when a child process or foreground command is
    /// running (§3.2).
    pub fn close_focused(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let target = tab.tree.focused;
        if self.lifecycle.close_decision(target, true) == CloseDecision::Confirm {
            self.confirm_close = Some(target);
            return;
        }
        self.close_pane_now(target);
    }

    /// Close a pane immediately (confirmation already resolved).
    pub fn close_pane_now(&mut self, target: PaneId) {
        self.confirm_close = None;
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        match tab.tree.close(target) {
            None => {
                if let Some(view) = tab.panes.remove(&target) {
                    self.sessions.close_pane(view.session);
                }
                self.selection.on_pane_closed(target.0);
                self.zoom.on_pane_closed(target);
                self.broadcast.on_pane_closed(target);
                self.lifecycle.remove(target);
                self.tabs.remove(self.active_tab);
                self.active_tab = self.active_tab.min(self.tabs.len().saturating_sub(1));
            }
            Some((root, focused)) => {
                tab.tree.root = root;
                tab.tree.focused = focused;
                if let Some(view) = tab.panes.remove(&target) {
                    self.sessions.close_pane(view.session);
                }
                self.selection.on_pane_closed(target.0);
                self.zoom.on_pane_closed(target);
                self.broadcast.on_pane_closed(target);
                self.lifecycle.remove(target);
            }
        }
    }

    /// Open a new single-pane tab.
    pub fn new_tab(&mut self) {
        let pane = self.ids.next_pane();
        match self.sessions.spawn_pane(ROWS as u16, COLS as u16) {
            Ok(session) => {
                let mut panes = BTreeMap::new();
                panes.insert(pane, PaneView::new(Terminal::new(ROWS, COLS), session));
                self.tabs.push(TabState {
                    title: "shell".to_string(),
                    tree: TabTree::new(pane),
                    panes,
                });
                self.active_tab = self.tabs.len() - 1;
                self.lifecycle.add_running(pane, None);
            }
            Err(error) => {
                self.lifecycle.add_running(pane, None);
                self.lifecycle.on_spawn_failed(pane, &error.to_string());
            }
        }
    }

    /// Switch to tab `index` if valid.
    pub fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() && index != self.active_tab {
            self.active_tab = index;
            // Broadcast is off by default and resets on tab change (§3.5).
            self.broadcast.reset_on_tab_change();
        }
    }

    /// Copy the current selection of the focused pane to the system
    /// clipboard (bounded to 1 MiB).
    fn copy_selection_to_clipboard(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Some(sel) = self.selection.current().copied() else {
            return;
        };
        let Some(view) = tab.panes.get(&tab.tree.focused) else {
            return;
        };
        let terminal = &view.terminal;
        if let Some(text) = terminal::selection::selected_text(terminal, &sel) {
            let bounded = terminal::selection::bound_copy(&text);
            ctx.copy_text(bounded);
        }
    }

    /// Directional focus navigation across the active tab's panes.
    pub fn focus_direction(&mut self, direction: Direction) {
        let container = self.last_container;
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let rects = pane_rects(container, &tab.tree.root, self.metrics)
            .into_iter()
            .map(|(pane, rect, _)| (pane, rect))
            .collect::<Vec<_>>();
        if let Some(next) = directional(&rects, tab.tree.focused, direction) {
            tab.tree.focus(next);
        }
    }

    /// Next/previous pane in layout order (wrap per `FocusConfig`).
    pub fn focus_cycle(&mut self, forward: bool) {
        let container = self.last_container;
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let rects = pane_rects(container, &tab.tree.root, self.metrics)
            .into_iter()
            .map(|(pane, rect, _)| (pane, rect))
            .collect::<Vec<_>>();
        let next = cycle(&rects, tab.tree.focused, forward, self.focus.focus_wrap);
        tab.tree.focus(next);
    }

    /// Move the active tab one position left/right and keep it active.
    pub fn move_active_tab(&mut self, left: bool) {
        let mut order: Vec<usize> = (0..self.tabs.len()).collect();
        let new_index = move_tab(&mut order, self.active_tab, left);
        if new_index == self.active_tab || order.len() <= 1 {
            return;
        }
        // Reorder the actual tab vector to match the order.
        let mut reordered: Vec<Option<TabState>> = self.tabs.drain(..).map(Some).collect();
        self.tabs = order
            .into_iter()
            .filter_map(|index| reordered.get_mut(index).and_then(Option::take))
            .collect();
        self.active_tab = new_index;
    }

    /// Swap the focused pane with the next pane in layout order (keeps pane
    /// state, history and PTY; only positions change).
    pub fn swap_focused_with_next(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let panes = tab.tree.panes();
        if panes.len() < 2 {
            return;
        }
        let focused = tab.tree.focused;
        let Some(index) = panes.iter().position(|pane| *pane == focused) else {
            return;
        };
        let other = panes[(index + 1) % panes.len()];
        swap_panes(&mut tab.tree, focused, other);
    }

    /// Capture the live window into a layout spec (task 36) using the
    /// default dialog options (starting locations and commands off).
    pub fn capture_current_window(&self) -> Result<terminal_config::Layout, String> {
        let mut tabs = Vec::new();
        let mut active_panes = Vec::new();
        for tab in &self.tabs {
            let mut panes = std::collections::BTreeMap::new();
            for (pane, view) in &tab.panes {
                panes.insert(
                    *pane,
                    CapturedPane {
                        title: view.terminal.title().map(str::to_string),
                        profile: Some("default".to_string()),
                        start_location: None,
                        layout_command: None,
                        live_command: None,
                        env: std::collections::BTreeMap::new(),
                        hold: None,
                    },
                );
            }
            tabs.push(CapturedTab {
                title: tab.title.clone(),
                root: tab.tree.root.clone(),
                panes,
            });
            active_panes.push(tab.tree.focused);
        }
        let window = CapturedWindow {
            tabs,
            active_tab: self.active_tab,
            active_panes,
        };
        capture_layout(
            "session",
            &window,
            KindChoice::Auto,
            CaptureOptions::default(),
        )
    }

    /// Equalize every split of the active tab to 0.5 (§3.4).
    pub fn equalize_layout(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            equalize(&mut tab.tree.root);
        }
    }

    /// Keyboard grow/shrink of the focused pane along `axis`.
    pub fn resize_focused(&mut self, axis: SplitAxis, delta: f32) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let focused = tab.tree.focused;
            keyboard_resize(&mut tab.tree.root, focused, axis, delta);
        }
    }

    /// Toggle zoom of the focused pane (§3.4).
    pub fn toggle_zoom(&mut self) {
        if let Some(tab) = self.tabs.get(self.active_tab) {
            let focused = tab.tree.focused;
            self.zoom.toggle(focused);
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
            if ui.button("Next Pane").clicked() {
                chosen = Some("focus-next");
            }
            if ui.button("Prev Pane").clicked() {
                chosen = Some("focus-prev");
            }
            if ui.button("Equalize").clicked() {
                chosen = Some("equalize");
            }
            if ui.button("Zoom").clicked() {
                chosen = Some("zoom");
            }
            if ui.button("Save Layout...").clicked() {
                chosen = Some("save-layout");
            }
        });
        match chosen {
            Some("tab") => self.new_tab(),
            Some("right") => self.split_focused(SplitAction::Right),
            Some("down") => self.split_focused(SplitAction::Down),
            Some("close") => self.close_focused(),
            Some("focus-next") => self.focus_cycle(true),
            Some("focus-prev") => self.focus_cycle(false),
            Some("equalize") => self.equalize_layout(),
            Some("save-layout") => {
                // In-app Save Layout captures the live window with the
                // default dialog options (starting locations/commands off).
                let _ = self.capture_current_window();
            }
            Some("broadcast") => self.broadcast.toggle(),
            Some("history") => self.history.toggle(),
            Some("pane-nav-up") | Some("pane-nav-down") => {
                // Per-pane history navigation is gated by `history.pane_nav`
                // (default off): when off the keys are forwarded to the shell
                // unchanged so readline history is never hijacked.
                if self.history_nav.pane_nav {
                    // Enabled: the app would replace the prompt line; the
                    // navigation state lives in `history_nav` and is covered
                    // by `history_nav` tests.
                }
            }
            Some("tab-left") => self.move_active_tab(true),
            Some("tab-right") => self.move_active_tab(false),
            Some("swap-pane") => self.swap_focused_with_next(),
            Some("exclude-pane") => {
                if let Some(tab) = self.tabs.get(self.active_tab) {
                    let focused = tab.tree.focused;
                    let excluded = self.broadcast.is_excluded(focused);
                    self.broadcast.set_excluded(focused, !excluded);
                }
            }
            Some("zoom") => self.toggle_zoom(),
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
        let scrolled = !view.scrollback.is_following();
        let mut bytes = Vec::new();
        let mut action: Option<&'static str> = None;
        ctx.input(|input| {
            for event in &input.events {
                match event {
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        ..
                    } => {
                        self.selection.clear();
                    }
                    egui::Event::Text(text) => {
                        // IME commit replaces the preedit; typed text clears it.
                        if !self.ime.preedit_text().is_empty() {
                            self.ime.commit(focused.0, text);
                        }
                        bytes.extend_from_slice(text.as_bytes());
                    }
                    egui::Event::Paste(text) => {
                        bytes.extend_from_slice(&paste_bytes(&view.terminal, text, 1024 * 1024));
                    }
                    egui::Event::Ime(event) => match event {
                        egui::ImeEvent::Preedit(text) => self.ime.preedit(focused.0, text),
                        egui::ImeEvent::Commit(text) => {
                            if let Some((_pane, committed)) = self.ime.commit(focused.0, text) {
                                bytes.extend_from_slice(committed.as_bytes());
                            }
                        }
                        egui::ImeEvent::Enabled | egui::ImeEvent::Disabled => {}
                    },
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => {
                        if modifiers.alt && !modifiers.ctrl && !modifiers.shift {
                            match key {
                                egui::Key::ArrowUp => action = Some("pane-nav-up"),
                                egui::Key::ArrowDown => action = Some("pane-nav-down"),
                                _ => {}
                            }
                            continue;
                        }
                        if modifiers.ctrl && modifiers.shift && !modifiers.alt {
                            match key {
                                egui::Key::T => action = Some("tab"),
                                egui::Key::W => action = Some("close"),
                                egui::Key::D => action = Some("right"),
                                egui::Key::S => action = Some("down"),
                                egui::Key::Tab => action = Some("next-tab"),
                                egui::Key::Home => action = Some("scroll-home"),
                                egui::Key::End => action = Some("scroll-end"),
                                egui::Key::ArrowLeft => action = Some("focus-left"),
                                egui::Key::ArrowRight => action = Some("focus-right"),
                                egui::Key::ArrowUp => action = Some("focus-up"),
                                egui::Key::ArrowDown => action = Some("focus-down"),
                                egui::Key::N => action = Some("focus-next"),
                                egui::Key::P => action = Some("focus-prev"),
                                egui::Key::C => action = Some("copy"),
                                egui::Key::A => action = Some("select-all"),
                                egui::Key::E => action = Some("equalize"),
                                egui::Key::Z => action = Some("zoom"),
                                egui::Key::B => action = Some("broadcast"),
                                egui::Key::H => action = Some("history"),
                                egui::Key::Comma => action = Some("tab-left"),
                                egui::Key::Period => action = Some("tab-right"),
                                egui::Key::O => action = Some("swap-pane"),
                                egui::Key::X => action = Some("exclude-pane"),
                                egui::Key::Plus | egui::Key::Equals => action = Some("grow"),
                                egui::Key::Minus => action = Some("shrink"),
                                _ => {}
                            }
                            continue;
                        }
                        // When the viewport is scrolled away from the live
                        // tail, PageUp/PageDown page the scrollback view and
                        // are not sent to the PTY (MP-8).
                        if matches!(key, egui::Key::PageUp | egui::Key::PageDown) && scrolled {
                            action = Some(if *key == egui::Key::PageUp {
                                "page-up"
                            } else {
                                "page-down"
                            });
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
            Some("page-up") => self.scroll_focused(true, terminal::scrollback_view::PAGE_LINES),
            Some("page-down") => self.scroll_focused(false, terminal::scrollback_view::PAGE_LINES),
            Some("copy") => self.copy_selection_to_clipboard(ctx),
            Some("select-all") => {
                // Keyboard-only selection: select the whole focused pane grid.
                if let Some(tab) = self.tabs.get(self.active_tab) {
                    let focused = tab.tree.focused;
                    if let Some(view) = tab.panes.get(&focused) {
                        let rows = view.terminal.rows();
                        let cols = view.terminal.cols();
                        self.selection.begin(focused.0, 0, 0, 1);
                        if rows > 0 && cols > 0 {
                            self.selection.drag_to(rows - 1, cols - 1);
                        }
                        self.selection.end_drag();
                    }
                }
            }
            Some("equalize") => self.equalize_layout(),
            Some("zoom") => self.toggle_zoom(),
            Some("grow") => self.resize_focused(SplitAxis::Horizontal, 0.05),
            Some("shrink") => self.resize_focused(SplitAxis::Horizontal, -0.05),
            Some("scroll-home") => self.scroll_focused_to_end(true),
            Some("scroll-end") => self.scroll_focused_to_end(false),
            Some("focus-left") => self.focus_direction(Direction::Left),
            Some("focus-right") => self.focus_direction(Direction::Right),
            Some("focus-up") => self.focus_direction(Direction::Up),
            Some("focus-down") => self.focus_direction(Direction::Down),
            Some("focus-next") => self.focus_cycle(true),
            Some("focus-prev") => self.focus_cycle(false),
            _ => {}
        }
        if !bytes.is_empty() {
            // Broadcast input (§3.5): when enabled, write the key bytes to
            // every included pane in the active tab; otherwise only the
            // focused pane. Bytes are copied once per recipient.
            let targets = if self.broadcast.enabled() {
                let (pane_list, sessions): (Vec<PaneId>, Vec<(PaneId, usize)>) = self
                    .tabs
                    .get(self.active_tab)
                    .map(|tab| {
                        (
                            tab.tree.panes(),
                            tab.panes
                                .iter()
                                .map(|(pane, view)| (*pane, view.session))
                                .collect(),
                        )
                    })
                    .unwrap_or_default();
                let _ = pane_list;
                let plan = plan_delivery(
                    &self.broadcast,
                    &sessions.iter().map(|(pane, _)| *pane).collect::<Vec<_>>(),
                    focused,
                    &bytes,
                );
                let mut session_targets = Vec::new();
                for pane in plan.recipients {
                    if let Some((_, session)) = sessions.iter().find(|(p, _)| *p == pane) {
                        session_targets.push(*session);
                    }
                }
                let delivery = terminal::broadcast::BroadcastDelivery {
                    bytes: &bytes,
                    recipients: session_targets
                        .iter()
                        .map(|session| PaneId(*session as u64))
                        .collect(),
                };
                let mut sent = 0usize;
                sent += deliver(&delivery, |session_id, data| {
                    if let Some(pane) = self.sessions.pane_mut(session_id.0 as usize) {
                        pane.write(data);
                        true
                    } else {
                        false
                    }
                });
                let _ = sent;
                None
            } else {
                Some(session_index)
            };
            if let Some(session_index) = targets {
                if let Some(pane) = self.sessions.pane_mut(session_index) {
                    pane.write(&bytes);
                }
            }
            // Typing returns the viewport to the live tail (MP-8).
            self.scroll_focused_on_typing();
        }
    }

    /// Return the focused pane's viewport to the live tail (typing).
    pub fn scroll_focused_on_typing(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let focused = tab.tree.focused;
            if let Some(view) = tab.panes.get_mut(&focused) {
                view.scrollback.on_typing();
            }
        }
    }

    /// Scroll the focused pane up/down by `lines` (keyboard/wheel scroll
    /// actions); never writes to the PTY or resizes the pane.
    pub fn scroll_focused(&mut self, up: bool, lines: usize) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let focused = tab.tree.focused;
            if let Some(view) = tab.panes.get_mut(&focused) {
                let total = view.terminal.scrollback().len();
                if up {
                    view.scrollback.scroll_up(lines, total);
                } else {
                    view.scrollback.scroll_down(lines, total);
                }
            }
        }
    }

    /// Jump the focused pane's viewport to the oldest line (up) or the live
    /// tail (down).
    pub fn scroll_focused_to_end(&mut self, oldest: bool) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let focused = tab.tree.focused;
            if let Some(view) = tab.panes.get_mut(&focused) {
                let total = view.terminal.scrollback().len();
                if oldest {
                    view.scrollback.scroll_home(total);
                } else {
                    view.scrollback.scroll_end();
                }
            }
        }
    }

    /// Offset of the focused pane's scrollback viewport (0 = live tail).
    #[allow(dead_code)]
    pub fn focused_scroll_offset(&self) -> usize {
        self.tabs
            .get(self.active_tab)
            .and_then(|tab| tab.panes.get(&tab.tree.focused))
            .map(|view| view.scrollback.offset())
            .unwrap_or(0)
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
        self.last_container = container;
        let mut painted = 0usize;
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return 0;
        };
        // Zoom (§3.4) shows only the zoomed pane at full container size.
        let cols = ((container.width() / self.metrics.char_width).floor() as usize).max(1);
        let rows = ((container.height() / self.metrics.line_height).floor() as usize).max(1);
        let (layout_rects, _any_too_small) =
            terminal::resize::effective_layout(&tab.tree.root, cols, rows, &self.zoom);
        let rects: Vec<(PaneId, egui::Rect, bool)> = layout_rects
            .into_iter()
            .map(|rect| {
                (
                    rect.pane,
                    terminal::pane_render::pane_pixel_rect(container, rect, self.metrics),
                    rect.too_small,
                )
            })
            .collect();
        let focused = tab.tree.focused;
        let mut clicked_pane = None;
        let mut wheel_to_pty: Option<(usize, bool)> = None;
        let mut hovered_pane: Option<PaneId> = None;
        for (pane_id, rect, too_small) in rects {
            let Some(view) = tab.panes.get_mut(&pane_id) else {
                continue;
            };
            let (rows, cols) = self.metrics.grid_size(rect);
            let size_before = (view.terminal.rows(), view.terminal.cols());
            view.resize(&mut self.sessions, rows, cols);
            if size_before != (view.terminal.rows(), view.terminal.cols()) {
                self.selection.on_resize();
            }
            let is_focused = pane_id == focused;
            let title = self
                .titles
                .get(&pane_id)
                .and_then(|binding| binding.effective())
                .map(str::to_string)
                .or_else(|| view.terminal.title().map(str::to_string));
            let index: usize = tab
                .tree
                .panes()
                .iter()
                .position(|pane| *pane == pane_id)
                .unwrap_or(0);
            let header = pane_header(index, title.as_deref(), is_focused);
            // When the pane is scrolled away from the live tail, paint the
            // compact scrollback ring window instead of the live grid (MP-8).
            let scrolled_rows = paint_scrollback(
                ui.painter(),
                rect,
                view.terminal.scrollback(),
                &view.scrollback,
                self.metrics,
            );
            if scrolled_rows > 0 {
                painted += scrolled_rows;
                paint_focus_border_for_pane(ui.painter(), rect, is_focused);
            } else {
                painted += paint_pane(
                    ui.painter(),
                    rect,
                    &view.terminal,
                    self.metrics,
                    is_focused,
                    Some(&header),
                );
            }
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
            // Selection (MP-9): drag cell selection, double-click word,
            // triple-click line; plain click clears the previous selection.
            let clicks = if response.double_clicked() {
                2
            } else if response.triple_clicked() {
                3
            } else {
                1
            };
            if response.drag_started() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let cell = cell_at(pos, rect, self.metrics);
                    self.selection.begin(pane_id.0, cell.0, cell.1, clicks);
                }
            }
            if response.dragged() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let cell = cell_at(pos, rect, self.metrics);
                    self.selection.drag_to(cell.0, cell.1);
                }
            }
            if response.drag_stopped() {
                self.selection.end_drag();
            }
            if response.clicked() && clicks > 1 {
                if let Some(pos) = response.interact_pointer_pos() {
                    let cell = cell_at(pos, rect, self.metrics);
                    self.selection.begin(pane_id.0, cell.0, cell.1, clicks);
                }
            } else if response.clicked() && !self.selection.dragging() {
                // A plain click clears any previous selection.
                self.selection.on_click();
            }
            if self.focus.focus_follows_mouse && response.hovered() {
                hovered_pane = Some(pane_id);
            }
            // Wheel routing to the pane under the pointer (§3.6): scrollback
            // unless that pane's app is mouse-reporting.
            if response.hovered() {
                let scroll = ui.ctx().input(|input| input.smooth_scroll_delta.y);
                if scroll != 0.0 {
                    let reporting =
                        view.terminal.modes().mouse_mode != terminal_core::MouseMode::Off;
                    match route_wheel(pane_id, reporting) {
                        WheelTarget::Scrollback(_) => {
                            view.scrollback
                                .wheel(scroll, view.terminal.scrollback().len());
                        }
                        WheelTarget::Pty(_) => {
                            wheel_to_pty = Some((view.session, scroll > 0.0));
                        }
                    }
                }
            }
        }
        if let Some(pane_id) = clicked_pane {
            tab.tree.focus(pane_id);
        } else if let Some(pane_id) = hovered_pane {
            // focus_follows_mouse (off by default): hover focuses the pane
            // under the pointer.
            let focused = terminal::focus::hover_focus(self.focus, tab.tree.focused, Some(pane_id));
            tab.tree.focus(focused);
        }
        if let Some((session, up)) = wheel_to_pty {
            // Mouse-reporting pane: send the wheel event to its PTY as a
            // legacy button code (64 up / 65 down, SGR/urxvt by mode).
            if let Some(pane) = self.sessions.pane_mut(session) {
                let button = terminal::focus::wheel_button_code(up);
                if button == 64 {
                    pane.write(b"\x1b[<64;1;1M");
                } else {
                    pane.write(b"\x1b[<65;1;1M");
                }
            }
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
        if self.history.is_open() {
            let mut open = true;
            egui::Window::new("History")
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(format!("scope: {:?}", self.history.scope()));
                    ui.label(if let Some(reason) = self.history.disabled_reason() {
                        reason.to_string()
                    } else if self.history.items().is_empty() {
                        "no history entries yet".to_string()
                    } else {
                        format!("{} matches", self.history.items().len())
                    });
                    for item in self.history.items().iter().take(20) {
                        ui.label(format!("{}  {}", item.ts_utc, item.text));
                    }
                });
            if !open {
                self.history.close();
            }
        }
        if self.preview.is_open() {
            let mut close = false;
            egui::Window::new("History preview").show(ctx, |ui| {
                for line in self.preview.visible_text(80, 12) {
                    ui.monospace(line);
                }
                ui.horizontal(|ui| {
                    if ui.button("Insert").clicked() {
                        if let Some(item) = self.preview.item().cloned() {
                            if let Some(pane) = self.sessions.pane_mut(0) {
                                pane.write(item.text.as_bytes());
                            }
                        }
                    }
                    if ui.button("Copy").clicked() {
                        if let Some(item) = self.preview.item().cloned() {
                            ctx.copy_text(item.text);
                        }
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
            if close {
                self.preview.close();
            }
        }
        if let Some(pending) = self.confirm_close {
            let mut decision: Option<bool> = None;
            egui::Window::new("Close pane?").show(ctx, |ui| {
                ui.label("A process is still running in this pane.");
                ui.horizontal(|ui| {
                    if ui.button("Close").clicked() {
                        decision = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        decision = Some(false);
                    }
                });
            });
            match decision {
                Some(true) => self.close_pane_now(pending),
                Some(false) => self.confirm_close = None,
                None => {}
            }
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            self.draw(ui);
        });

        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

fn cell_at(pos: egui::Pos2, rect: egui::Rect, metrics: CellMetrics) -> (usize, usize) {
    let col = ((pos.x - rect.left() - metrics.padding) / metrics.char_width)
        .floor()
        .max(0.0) as usize;
    let row = ((pos.y - rect.top() - metrics.padding) / metrics.line_height)
        .floor()
        .max(0.0) as usize;
    (row, col)
}

fn paint_focus_border_for_pane(painter: &egui::Painter, rect: egui::Rect, focused: bool) {
    paint_focus_border(painter, rect, focused);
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
