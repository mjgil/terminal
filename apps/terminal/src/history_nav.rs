// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! History preview actions and optional per-pane history navigation (task 29;
//! §7 of `docs/spec-history-index.md`): preview state with scroll, Copy /
//! Insert into the active pane / Jump to live pane, optional send with
//! confirmation, and per-pane Up/Down navigation gated by `history.pane_nav`
//! (default off so shell/readline history is never hijacked).

use crate::history_ui::HistoryItem;
use crate::selection::ClipboardSink;

/// Configuration for history actions/navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryNavConfig {
    /// Per-pane Up/Down history navigation at an idle prompt (default off).
    pub pane_nav: bool,
    /// Requiring confirmation before sending a picked entry (default true:
    /// picking inserts into the prompt, never auto-sends).
    pub confirm_send: bool,
}

impl Default for HistoryNavConfig {
    fn default() -> Self {
        Self {
            pane_nav: false,
            confirm_send: true,
        }
    }
}

/// What an action on a history item should do to the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryAction {
    /// Copy the item text to the clipboard.
    Copy(String),
    /// Insert the text into the active pane prompt without sending.
    Insert(String),
    /// Focus/jump to the live pane the entry came from.
    JumpToPane(String),
    /// Send requires confirmation while `confirm_send` is set.
    ConfirmSend(String),
    /// Nothing selected.
    None,
}

/// Preview state for a picked history item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreviewState {
    item: Option<HistoryItem>,
    scroll: usize,
    confirmed_send: bool,
}

impl PreviewState {
    /// New empty preview.
    pub fn new() -> Self {
        Self::default()
    }

    /// Open the preview for `item`.
    pub fn open(&mut self, item: HistoryItem) {
        self.item = Some(item);
        self.scroll = 0;
        self.confirmed_send = false;
    }

    /// Close the preview.
    pub fn close(&mut self) {
        self.item = None;
        self.scroll = 0;
        self.confirmed_send = false;
    }

    /// Whether a preview is open.
    pub fn is_open(&self) -> bool {
        self.item.is_some()
    }

    /// The previewed item.
    pub fn item(&self) -> Option<&HistoryItem> {
        self.item.as_ref()
    }

    /// Current scroll offset.
    pub fn scroll(&self) -> usize {
        self.scroll
    }

    /// Scroll the preview by `delta` lines, clamped to `[0, max_scroll]`.
    pub fn scroll_by(&mut self, delta: isize, max_scroll: usize) {
        let next = self.scroll as isize + delta;
        self.scroll = next.clamp(0, max_scroll as isize) as usize;
    }

    /// The visible lines of the full item text for a preview of `height`
    /// lines at the current scroll, with lines longer than `width` chars
    /// truncated with an ellipsis (display-only; full text stays in `item`).
    pub fn visible_text(&self, width: usize, height: usize) -> Vec<String> {
        let Some(item) = &self.item else {
            return Vec::new();
        };
        let lines: Vec<String> = item
            .text
            .lines()
            .map(|line| {
                if line.chars().count() > width {
                    let mut out: String = line.chars().take(width.saturating_sub(1)).collect();
                    out.push('…');
                    out
                } else {
                    line.to_string()
                }
            })
            .collect();
        lines
            .into_iter()
            .skip(self.scroll)
            .take(height.max(1))
            .collect()
    }

    /// Maximum scroll offset for `height` visible lines.
    pub fn max_scroll(&self, height: usize) -> usize {
        match &self.item {
            Some(item) => item.text.lines().count().saturating_sub(height.max(1)),
            None => 0,
        }
    }

    /// Copy action: returns the action and writes the full text to the
    /// clipboard sink.
    pub fn copy(&self, sink: &mut dyn ClipboardSink) -> HistoryAction {
        match &self.item {
            Some(item) => {
                sink.set_system(&item.text);
                HistoryAction::Copy(item.text.clone())
            }
            None => HistoryAction::None,
        }
    }

    /// Insert into the active pane prompt (no newline, no send).
    pub fn insert(&self) -> HistoryAction {
        match &self.item {
            Some(item) => HistoryAction::Insert(item.text.clone()),
            None => HistoryAction::None,
        }
    }

    /// Jump to the live pane the item came from (if the pane is live).
    pub fn jump(&self, live_panes: &[String]) -> HistoryAction {
        match &self.item {
            Some(item) if live_panes.contains(&item.pane_id) => {
                HistoryAction::JumpToPane(item.pane_id.clone())
            }
            _ => HistoryAction::None,
        }
    }

    /// Send the entry: when `config.confirm_send` is set, the first call
    /// returns `ConfirmSend`; the caller must call `confirm_send()` before
    /// the entry can be sent.
    pub fn send(&self, config: HistoryNavConfig) -> HistoryAction {
        let Some(item) = &self.item else {
            return HistoryAction::None;
        };
        if config.confirm_send && !self.confirmed_send {
            HistoryAction::ConfirmSend(item.text.clone())
        } else {
            HistoryAction::Insert(item.text.clone())
        }
    }

    /// Record the user's confirmation of the send action.
    pub fn confirm_send(&mut self) {
        self.confirmed_send = true;
    }
}

/// Per-pane Up/Down history navigation, gated by `history.pane_nav`
/// (default off: keys always reach the shell/readline unchanged).
#[derive(Debug, Clone, Default)]
pub struct PaneNav {
    entries: Vec<String>,
    index: Option<usize>,
}

impl PaneNav {
    /// New navigation state with no entries.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed the pane's captured command history (oldest first).
    pub fn set_entries(&mut self, entries: Vec<String>) {
        self.entries = entries;
        self.index = None;
    }

    /// Current navigation index (None at the fresh prompt).
    pub fn index(&self) -> Option<usize> {
        self.index
    }

    /// Reset to the fresh prompt line when the user types or submits.
    pub fn reset(&mut self) {
        self.index = None;
    }

    /// Whether Up/Down should be handled by pane history rather than the
    /// shell: requires `pane_nav = true` and an idle prompt (no running
    /// command). Returns `None` when the key must pass through to the shell.
    pub fn intercept_key(&self, config: HistoryNavConfig, idle_prompt: bool) -> bool {
        config.pane_nav && idle_prompt && !self.entries.is_empty()
    }

    /// Up: older entry. Returns `None` when gated off or at the oldest entry.
    pub fn up(&mut self, config: HistoryNavConfig, idle_prompt: bool) -> Option<String> {
        if !self.intercept_key(config, idle_prompt) {
            return None;
        }
        let next = match self.index {
            None => self.entries.len() - 1,
            Some(0) => return None,
            Some(index) => index - 1,
        };
        self.index = Some(next);
        self.entries.get(next).cloned()
    }

    /// Down: newer entry, or an empty line back to the fresh prompt.
    pub fn down(&mut self, config: HistoryNavConfig, idle_prompt: bool) -> Option<String> {
        if !self.intercept_key(config, idle_prompt) {
            return None;
        }
        match self.index {
            None => None,
            Some(index) if index + 1 < self.entries.len() => {
                self.index = Some(index + 1);
                self.entries.get(index + 1).cloned()
            }
            Some(_) => {
                self.index = None;
                Some(String::new())
            }
        }
    }
}

/// Keybinding conflict rule: when `pane_nav` is off the Up/Down keys are
/// always forwarded to the shell (never intercepted), so shell/readline
/// history is unaffected.
pub fn should_forward_updown_to_shell(config: HistoryNavConfig) -> bool {
    !config.pane_nav
}
