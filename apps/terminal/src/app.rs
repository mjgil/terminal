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

use crate::arrange::{move_tab, swap_panes};
use crate::automation::{self, json_string, Automation, AutomationScript, ModKeys, Step};
use crate::broadcast::{deliver, plan_delivery, BroadcastSet};
use crate::focus::{cycle, directional, route_wheel, Direction, FocusConfig, WheelTarget};
use crate::history_nav::{HistoryNavConfig, PreviewState};
use crate::history_ui::HistoryPicker;
use crate::lifecycle::Lifecycle;
use crate::osc_bind::{paste_bytes, ImeState, Osc52Policy, TitleBinding};
use crate::pane_render::{
    paint_focus_border, paint_pane_selected_with_border, paint_tab_bar, pane_header, pane_rects,
    tab_rect, CellMetrics, TabItem, TAB_BAR_HEIGHT,
};
use crate::pane_tree::{IdGen, PaneId, SplitAction, SplitAxis, TabTree};
use crate::resize::{equalize, keyboard_resize, ZoomState};
use crate::save_layout_ui::{
    capture_layout, CaptureOptions, CapturedPane, CapturedTab, CapturedWindow, KindChoice,
};
use crate::scrollback_paint::paint_scrollback;
use crate::scrollback_view::ScrollbackView;
use crate::selection::SelectionState;
use crate::session_manager::SessionManager;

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
    /// Last painted pane rects and tab bar (automation snapshots, task 45).
    last_rects: BTreeMap<PaneId, egui::Rect>,
    last_tab_bar: egui::Rect,
    /// Opt-in scripted automation job (`TERMINAL_AUTOMATION_SCRIPT`).
    automation: Option<Automation>,
    /// Viewport size requested by a `resize` automation step; headless tests
    /// consume it to build the next frame's `RawInput::screen_rect`.
    pending_screen_rect: Option<[f32; 2]>,
    frame: u64,
}

impl TerminalApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self::from_context(&cc.egui_ctx);
        if let Some((script_path, out_dir)) = automation::from_env() {
            match AutomationScript::from_path(&script_path) {
                Ok(script) => {
                    if let Err(error) = app.attach_automation(script, out_dir) {
                        eprintln!("terminal: automation: {error}");
                    }
                }
                Err(error) => eprintln!("terminal: automation: {error}"),
            }
        }
        app
    }

    /// Build the app against a bare egui context (no eframe frame), so
    /// headless tests can drive `update_ui` directly.
    pub fn from_context(ctx: &egui::Context) -> Self {
        ctx.set_visuals(egui::Visuals::dark());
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
        let mut lifecycle = Lifecycle::new();
        // The initial pane is a live shell too; registering it keeps
        // close-confirmation honest for the very first pane.
        lifecycle.add_running(pane, None);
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
            lifecycle,
            confirm_close: None,
            zoom: ZoomState::default(),
            broadcast: BroadcastSet::new(),
            history: HistoryPicker::new(),
            history_nav: HistoryNavConfig::default(),
            preview: PreviewState::new(),
            titles: std::collections::BTreeMap::new(),
            osc52: Osc52Policy::default(),
            last_rects: BTreeMap::new(),
            last_tab_bar: egui::Rect::NOTHING,
            automation: None,
            pending_screen_rect: None,
            frame: 0,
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
    /// Always presents a confirmation dialog for the Close Pane action.
    pub fn close_focused(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let target = tab.tree.focused;
        self.confirm_close = Some(target);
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
        if let Some(text) = crate::selection::selected_text(terminal, &sel) {
            let bounded = crate::selection::bound_copy(&text);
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
        let multiple_panes = self.has_multiple_panes();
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
            if menu_button(ui, "Next Pane", multiple_panes) {
                chosen = Some("focus-next");
            }
            if menu_button(ui, "Prev Pane", multiple_panes) {
                chosen = Some("focus-prev");
            }
            if ui.button("Equalize").clicked() {
                chosen = Some("equalize");
            }
            if ui.button("Zoom").clicked() {
                chosen = Some("zoom");
            }
            if menu_button(ui, "Save Layout...", multiple_panes) {
                chosen = Some("save-layout");
            }
        });
        if let Some(action) = chosen {
            self.dispatch_action(action, ui.ctx());
        }
    }

    /// Whether the active tab is a multi-pane view. Pane cycling and saving a
    /// layout only make sense with more than one pane in the current view.
    fn has_multiple_panes(&self) -> bool {
        self.tabs
            .get(self.active_tab)
            .map(|tab| tab.tree.panes().len() > 1)
            .unwrap_or(false)
    }

    /// Apply one named action. Mouse menu buttons, keyboard chords and
    /// automation `action` steps all funnel through here (one authoritative
    /// place for action semantics).
    pub fn dispatch_action(&mut self, action: &str, ctx: &egui::Context) {
        match action {
            "tab" => self.new_tab(),
            "close" => self.close_focused(),
            "right" => self.split_focused(SplitAction::Right),
            "down" => self.split_focused(SplitAction::Down),
            "next-tab" => {
                if !self.tabs.is_empty() {
                    self.select_tab((self.active_tab + 1) % self.tabs.len());
                }
            }
            "page-up" => self.scroll_focused(true, crate::scrollback_view::PAGE_LINES),
            "page-down" => self.scroll_focused(false, crate::scrollback_view::PAGE_LINES),
            "copy" => self.copy_selection_to_clipboard(ctx),
            "select-all" => {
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
            "equalize" => self.equalize_layout(),
            "zoom" => self.toggle_zoom(),
            "grow" => self.resize_focused(SplitAxis::Horizontal, 0.05),
            "shrink" => self.resize_focused(SplitAxis::Horizontal, -0.05),
            "scroll-home" => self.scroll_focused_to_end(true),
            "scroll-end" => self.scroll_focused_to_end(false),
            "focus-left" => self.focus_direction(Direction::Left),
            "focus-right" => self.focus_direction(Direction::Right),
            "focus-up" => self.focus_direction(Direction::Up),
            "focus-down" => self.focus_direction(Direction::Down),
            "focus-next" => {
                if self.has_multiple_panes() {
                    self.focus_cycle(true);
                }
            }
            "focus-prev" => {
                if self.has_multiple_panes() {
                    self.focus_cycle(false);
                }
            }
            "save-layout" => {
                // In-app Save Layout captures the live window with the
                // default dialog options (starting locations/commands off).
                if self.has_multiple_panes() {
                    let _ = self.capture_current_window();
                }
            }
            "broadcast" => self.broadcast.toggle(),
            "history" => self.history.toggle(),
            "pane-nav-up" | "pane-nav-down" => {
                // Per-pane history navigation is gated by `history.pane_nav`
                // (default off): when off the keys are forwarded to the shell
                // unchanged so readline history is never hijacked.
                if self.history_nav.pane_nav {
                    // Enabled: the app would replace the prompt line; the
                    // navigation state lives in `history_nav` and is covered
                    // by `history_nav` tests.
                }
            }
            "tab-left" => self.move_active_tab(true),
            "tab-right" => self.move_active_tab(false),
            "swap-pane" => self.swap_focused_with_next(),
            "exclude-pane" => {
                if let Some(tab) = self.tabs.get(self.active_tab) {
                    let focused = tab.tree.focused;
                    let excluded = self.broadcast.is_excluded(focused);
                    self.broadcast.set_excluded(focused, !excluded);
                }
            }
            _ => {}
        }
    }

    fn forward_input(&mut self, ctx: &egui::Context) {
        let events: Vec<egui::Event> = ctx.input(|input| input.events.clone());
        self.handle_events(&events, ctx);
    }

    /// Apply one batch of egui events to the focused pane (PTY bytes,
    /// selection, IME) and run any resulting app action. Keyboard input and
    /// automation `text`/`key` steps share this path.
    pub fn handle_events(&mut self, events: &[egui::Event], ctx: &egui::Context) {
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
        {
            for event in events {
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
                    egui::Event::Copy => {
                        // egui-winit translates the platform copy accelerator
                        // (Cmd+C on macOS, Ctrl+C elsewhere) into Event::Copy
                        // before emitting a key event. Treat it as a terminal
                        // copy on macOS or when Shift selects the app copy
                        // binding; on other platforms preserve Ctrl+C as the
                        // terminal interrupt byte.
                        let copy_binding =
                            cfg!(target_os = "macos") || ctx.input(|input| input.modifiers.shift);
                        if copy_binding {
                            action = Some("copy");
                        } else {
                            bytes.push(0x03);
                        }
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
                        // Native macOS Select All. Linux/Windows Ctrl+A
                        // remains the shell's readline beginning-of-line key.
                        if modifiers.mac_cmd
                            && !modifiers.ctrl
                            && !modifiers.alt
                            && !modifiers.shift
                            && *key == egui::Key::A
                        {
                            action = Some("select-all");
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
        }
        if let Some(action) = action {
            self.dispatch_action(action, ctx);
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
                let delivery = crate::broadcast::BroadcastDelivery {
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

    /// Current text selection, if any.
    pub fn current_selection(&self) -> Option<&crate::selection::Selection> {
        self.selection.current()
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
        self.last_tab_bar = tab_bar;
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
            crate::resize::effective_layout(&tab.tree.root, cols, rows, &self.zoom);
        let rects: Vec<(PaneId, egui::Rect, bool)> = layout_rects
            .into_iter()
            .map(|rect| {
                (
                    rect.pane,
                    crate::pane_render::pane_pixel_rect(container, rect, self.metrics),
                    rect.too_small,
                )
            })
            .collect();
        let focused = tab.tree.focused;
        let mut clicked_pane = None;
        let mut wheel_to_pty: Option<(usize, bool)> = None;
        let mut hovered_pane: Option<PaneId> = None;
        let multiple_panes = rects.len() > 1;
        self.last_rects.clear();
        for (pane_id, rect, too_small) in rects {
            self.last_rects.insert(pane_id, rect);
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
            let pane_selection = self
                .selection
                .current()
                .filter(|selection| selection.pane == pane_id.0)
                .copied();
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
                if multiple_panes {
                    paint_focus_border_for_pane(ui.painter(), rect, is_focused);
                }
            } else {
                painted += paint_pane_selected_with_border(
                    ui.painter(),
                    rect,
                    &view.terminal,
                    self.metrics,
                    is_focused,
                    Some(&header),
                    pane_selection.as_ref(),
                    multiple_panes,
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
            let response = ui
                .interact(
                    rect,
                    ui.id().with(("pane", pane_id.0)),
                    egui::Sense::click_and_drag(),
                )
                .on_hover_and_drag_cursor(egui::CursorIcon::Text);
            if response.clicked() || response.drag_started() {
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
                let origin = ui
                    .ctx()
                    .input(|input| input.pointer.press_origin())
                    .or_else(|| response.interact_pointer_pos());
                if let Some(pos) = origin {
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
                // One wheel event has a single target pane: consume the
                // delta here so the next pane in the loop does not apply the
                // same notch again (per-frame `smooth_scroll_delta` is
                // shared across the whole frame; not consuming it made every
                // hovered pane scroll, which looked like flicker).
                let scroll = ui.ctx().input_mut(|input| {
                    let delta = input.smooth_scroll_delta.y;
                    if delta != 0.0 {
                        input.smooth_scroll_delta.y = 0.0;
                        input.raw_scroll_delta.y = 0.0;
                    }
                    delta
                });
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
            let focused = crate::focus::hover_focus(self.focus, tab.tree.focused, Some(pane_id));
            tab.tree.focus(focused);
        }
        if ui.ctx().input(|input| input.smooth_scroll_delta.y != 0.0) {
            // egui still has wheel motion buffered for later frames; keep the
            // frames coming so the scrollback view keeps moving.
            ui.ctx().request_repaint();
        }
        if let Some((session, up)) = wheel_to_pty {
            // Mouse-reporting pane: send the wheel event to its PTY as a
            // legacy button code (64 up / 65 down, SGR/urxvt by mode).
            if let Some(pane) = self.sessions.pane_mut(session) {
                let button = crate::focus::wheel_button_code(up);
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
        self.update_ui(ctx);
    }
}

impl TerminalApp {
    /// One full frame: drain PTY output, handle input, run automation, then
    /// paint the menu, history windows, confirm dialog and panes.
    pub fn update_ui(&mut self, ctx: &egui::Context) {
        self.drain_output();
        self.forward_input(ctx);
        self.frame = self.frame.saturating_add(1);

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
            let running = self
                .lifecycle
                .record(pending)
                .map(|record| record.child_alive || record.foreground_command)
                .unwrap_or(false);
            egui::Window::new("Close pane?")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    if running {
                        ui.label("A process is still running in this pane.");
                    } else {
                        ui.label("Close this pane?");
                    }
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

        // Automation runs after paint so every snapshot sees the geometry and
        // screen contents of the frame it was requested in.
        self.drive_automation(ctx);

        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

impl TerminalApp {
    /// Attach a parsed automation job and create its output directory.
    pub fn attach_automation(
        &mut self,
        script: AutomationScript,
        out_dir: std::path::PathBuf,
    ) -> Result<(), String> {
        std::fs::create_dir_all(&out_dir)
            .map_err(|error| format!("cannot create {}: {error}", out_dir.display()))?;
        self.automation = Some(Automation::new(script, out_dir));
        Ok(())
    }

    /// The attached automation job, if any (tests inspect progress/errors).
    pub fn automation(&self) -> Option<&Automation> {
        self.automation.as_ref()
    }

    /// The viewport size requested by the last `resize` automation step.
    /// Headless tests apply it to the next frame's `RawInput::screen_rect`.
    pub fn take_pending_screen_rect(&mut self) -> Option<[f32; 2]> {
        self.pending_screen_rect.take()
    }

    /// Number of drive frames rendered so far (headless tests use it as a clock).
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Advance the attached automation job by one frame's worth of steps.
    /// Non-blocking steps run immediately; `wait_ms`/`wait_screen` park until
    /// their deadline or until the screen matches.
    fn drive_automation(&mut self, ctx: &egui::Context) {
        let pending_resize = {
            let Some(job) = self.automation.as_mut() else {
                return;
            };
            if job.finished || job.error.is_some() {
                return;
            }
            job.pending_resize.take()
        };
        if let Some(size) = pending_resize {
            // A resize is applied to the viewport (native) and as the next
            // frame's screen rect (headless tests read `frame_screen_rect`).
            self.pending_screen_rect = Some([size[0], size[1]]);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                size[0], size[1],
            )));
        }
        // Exactly one step per frame: a snapshot then always sees the state of
        // the frame in which it was requested, and paint/drain frames interleave
        // with the script so shell output has time to arrive.
        let mut budget = 1usize;
        loop {
            if budget == 0 {
                break;
            }
            budget -= 1;
            let Some(step) = self.automation.as_ref().and_then(|job| job.peek().cloned()) else {
                if let Some(job) = self.automation.as_mut() {
                    job.finished = true;
                }
                break;
            };
            match step {
                Step::Text { text } => {
                    self.handle_events(&[egui::Event::Text(text)], ctx);
                    self.advance_step();
                }
                Step::Key { key, modifiers } => match automation::parse_key(&key) {
                    Ok(key) => match ModKeys::parse(&modifiers) {
                        Ok(mods) => {
                            let event = egui::Event::Key {
                                key,
                                physical_key: None,
                                pressed: true,
                                repeat: false,
                                modifiers: mods.to_egui(),
                            };
                            self.handle_events(&[event], ctx);
                            self.advance_step();
                        }
                        Err(error) => self.fail_automation(error),
                    },
                    Err(error) => self.fail_automation(error),
                },
                Step::Action { action } => {
                    self.dispatch_action(&action, ctx);
                    self.advance_step();
                }
                Step::Snapshot { name } => match self.write_snapshot(&name) {
                    Ok(()) => self.advance_step(),
                    Err(error) => self.fail_automation(error),
                },
                Step::Resize { width, height } => {
                    if let Some(job) = self.automation.as_mut() {
                        job.pending_resize = Some([width, height]);
                    }
                    self.advance_step();
                }
                Step::WaitMs { ms } => {
                    let Some(job) = self.automation.as_mut() else {
                        return;
                    };
                    let deadline = *job.deadline.get_or_insert_with(|| {
                        std::time::Instant::now() + Duration::from_millis(ms)
                    });
                    if std::time::Instant::now() >= deadline {
                        job.deadline = None;
                        job.index += 1;
                        continue;
                    }
                    ctx.request_repaint_after(job.remaining().min(Duration::from_millis(16)));
                    break;
                }
                Step::WaitScreen { text, timeout_ms } => {
                    if self.screen_contains(&text) {
                        if let Some(job) = self.automation.as_mut() {
                            job.deadline = None;
                            job.index += 1;
                        }
                        continue;
                    }
                    let Some(job) = self.automation.as_mut() else {
                        return;
                    };
                    let deadline = *job.deadline.get_or_insert_with(|| {
                        std::time::Instant::now() + Duration::from_millis(timeout_ms)
                    });
                    if std::time::Instant::now() >= deadline {
                        let error = format!("wait_screen timed out waiting for `{text}`");
                        self.fail_automation(error);
                        break;
                    }
                    ctx.request_repaint_after(job.remaining().min(Duration::from_millis(16)));
                    break;
                }
                Step::Quit { name } => {
                    if let Some(name) = name {
                        if let Err(error) = self.write_snapshot(&name) {
                            self.fail_automation(error);
                            break;
                        }
                    }
                    if let Some(job) = self.automation.as_mut() {
                        job.finished = true;
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    break;
                }
            }
        }
    }

    fn advance_step(&mut self) {
        if let Some(job) = self.automation.as_mut() {
            job.index += 1;
            job.deadline = None;
        }
    }

    fn fail_automation(&mut self, error: String) {
        if let Some(job) = self.automation.as_mut() {
            job.error = Some(error);
            job.finished = true;
        }
    }

    /// Does the focused pane's visible screen contain `needle`?
    fn screen_contains(&self, needle: &str) -> bool {
        self.tabs
            .get(self.active_tab)
            .and_then(|tab| tab.panes.get(&tab.tree.focused))
            .map(|view| view.terminal.screen_text().contains(needle))
            .unwrap_or(false)
    }

    /// Write `<out>/<name>.json` with the current app state.
    pub fn write_snapshot(&mut self, name: &str) -> Result<(), String> {
        let Some(job) = self.automation.as_ref() else {
            return Err("no automation job attached".to_string());
        };
        let path = job.snapshot_path(name);
        let body = self.snapshot_json(name);
        std::fs::write(&path, body)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        if let Some(job) = self.automation.as_mut() {
            job.written.push(name.to_string());
        }
        Ok(())
    }

    /// One-line JSON snapshot of the app state (tab bar, panes, screen grids).
    pub fn snapshot_json(&self, name: &str) -> String {
        let focused_pane = self.tabs.get(self.active_tab).map(|tab| tab.tree.focused.0);
        let tab_titles = self
            .tabs
            .iter()
            .map(|tab| json_string(&tab.title))
            .collect::<Vec<_>>()
            .join(",");
        let scroll_offset = self.focused_scroll_offset();
        let mut panes = Vec::new();
        if let Some(tab) = self.tabs.get(self.active_tab) {
            for pane_id in tab.tree.panes() {
                let Some(view) = tab.panes.get(&pane_id) else {
                    continue;
                };
                let rect = self
                    .last_rects
                    .get(&pane_id)
                    .or_else(|| {
                        self.last_rects
                            .values()
                            .next()
                            .map(|_| &self.last_container)
                    })
                    .copied()
                    .unwrap_or(self.last_container);
                panes.push(format!(
                    "{{\"id\":{},\"focused\":{},\"rows\":{},\"cols\":{},\"scroll_offset\":{},\"rect\":[{:.1},{:.1},{:.1},{:.1}],\"screen\":{}}}",
                    pane_id.0,
                    pane_id == tab.tree.focused,
                    view.terminal.rows(),
                    view.terminal.cols(),
                    view.scrollback.offset(),
                    rect.min.x,
                    rect.min.y,
                    rect.width(),
                    rect.height(),
                    json_string(&view.terminal.screen_text()),
                ));
            }
        }
        let tab_bar = self.last_tab_bar;
        let broadcast = self.broadcast.enabled();
        format!(
            "{{\"name\":{},\"frame\":{},\"tabs\":{},\"active_tab\":{},\"tab_titles\":[{}],\"history_open\":{},\"preview_open\":{},\"confirm_close\":{},\"broadcast\":{},\"scroll_offset\":{},\"focused_pane\":{},\"tab_bar\":[{:.1},{:.1},{:.1},{:.1}],\"panes\":[{}]}}",
            json_string(name),
            self.frame,
            self.tabs.len(),
            self.active_tab,
            tab_titles,
            self.history.is_open(),
            self.preview.is_open(),
            self.confirm_close.is_some(),
            broadcast,
            scroll_offset,
            focused_pane.map(|id| id.to_string()).unwrap_or_else(|| "null".to_string()),
            tab_bar.min.x,
            tab_bar.min.y,
            tab_bar.width(),
            tab_bar.height(),
            panes.join(","),
        )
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

/// Menu button that is visibly dimmed and flat when disabled (web-style
/// disabled state): muted label, dark fill, and a faint border.
fn menu_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    if enabled {
        return ui.button(label).clicked();
    }
    ui.add_enabled(
        false,
        egui::Button::new(egui::RichText::new(label).color(egui::Color32::from_rgb(105, 110, 120)))
            .fill(egui::Color32::from_rgb(27, 29, 35))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(48, 52, 62))),
    )
    .clicked()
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
