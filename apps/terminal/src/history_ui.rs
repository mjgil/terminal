// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! History picker overlay state (task 28; §7 of `docs/spec-history-index.md`):
//! ordered sections (This pane / Current session pane groups / Earlier),
//! scope toggles (pane-grouped, scope-flat, global recency), match
//! highlighting, truncation, keyboard navigation and disabled/empty states.
//! Pure state so it is testable headlessly; the egui app renders it and sends
//! queries off the UI thread through `terminal_history::SearchWorker`.

use terminal_history::{HistoryEntry, HistoryPage, HistoryScope};

/// Overlay sections in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistorySection {
    ThisPane,
    CurrentSession,
    Earlier,
}

/// One displayable row of the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryItem {
    pub section: HistorySection,
    /// Pane group id for `CurrentSession` groups (equals `pane_id`).
    pub pane_id: String,
    pub text: String,
    pub ts_utc: String,
    pub exit_code: Option<i64>,
    pub dup_count: u32,
    pub is_output: bool,
    /// Highlight ranges `(char_start, char_end)` within the displayed text.
    pub highlights: Vec<(usize, usize)>,
}

/// Result of pressing Enter on the selected item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerAction {
    None,
    /// Open the preview for the selected item (Copy / Insert / Jump).
    Preview(HistoryItem),
    /// Insert the selected command into the active pane (no send).
    Insert(String),
}

/// Picker state driven by the app.
#[derive(Debug, Clone)]
pub struct HistoryPicker {
    open: bool,
    query: String,
    scope: HistoryScope,
    selected: usize,
    items: Vec<HistoryItem>,
    disabled_reason: Option<String>,
    partial: bool,
    pane_titles: std::collections::BTreeMap<String, String>,
}

impl Default for HistoryPicker {
    fn default() -> Self {
        Self::new()
    }
}

impl HistoryPicker {
    /// Closed picker in the default pane-grouped scope.
    pub fn new() -> Self {
        Self {
            open: false,
            query: String::new(),
            scope: HistoryScope::PaneGrouped,
            selected: 0,
            items: Vec::new(),
            disabled_reason: None,
            partial: false,
            pane_titles: std::collections::BTreeMap::new(),
        }
    }

    /// Open the overlay (keyboard-only access: `Ctrl/Cmd+Shift+H`).
    pub fn open(&mut self) {
        self.open = true;
        self.selected = 0;
    }

    /// Close the overlay.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Whether the overlay is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Toggle open/closed.
    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open();
        }
    }

    /// Current search text.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Replace the search text (debounced queries are issued by the app).
    pub fn set_query(&mut self, query: &str) {
        self.query = query.to_string();
        self.selected = 0;
    }

    /// Current ordering scope.
    pub fn scope(&self) -> HistoryScope {
        self.scope
    }

    /// Cycle the scope toggle: PaneGrouped → ScopeFlat → GlobalRecency.
    pub fn toggle_scope(&mut self) {
        self.scope = match self.scope {
            HistoryScope::PaneGrouped => HistoryScope::ScopeFlat,
            HistoryScope::ScopeFlat => HistoryScope::GlobalRecency,
            HistoryScope::GlobalRecency => HistoryScope::PaneGrouped,
        };
        self.selected = 0;
    }

    /// Mark the picker disabled with a reason (when `history.enabled = false`
    /// the sections are hidden and the reason is shown).
    pub fn set_disabled(&mut self, reason: Option<&str>) {
        self.disabled_reason = reason.map(str::to_string);
        if self.disabled_reason.is_some() {
            self.items.clear();
        }
    }

    /// Whether the picker is disabled (hidden sections).
    pub fn is_disabled(&self) -> bool {
        self.disabled_reason.is_some()
    }

    /// The disabled explanation text.
    pub fn disabled_reason(&self) -> Option<&str> {
        self.disabled_reason.as_deref()
    }

    /// Whether the last result came from the LIKE fallback (partial).
    pub fn is_partial(&self) -> bool {
        self.partial
    }

    /// Register pane titles for group headers.
    pub fn set_pane_titles(&mut self, titles: std::collections::BTreeMap<String, String>) {
        self.pane_titles = titles;
    }

    /// Display title for a pane group header (pane title or pane id).
    pub fn pane_title(&self, pane_id: &str) -> String {
        self.pane_titles
            .get(pane_id)
            .cloned()
            .unwrap_or_else(|| pane_id.to_string())
    }

    /// Apply a page from the query service, building sections against
    /// `active_pane`/`current_session`.
    pub fn apply_page(&mut self, page: HistoryPage, active_pane: &str, current_session: &str) {
        self.partial = page.partial;
        self.items = organize(page.entries, active_pane, current_session, &self.query);
        if self.selected >= self.items.len() {
            self.selected = self.items.len().saturating_sub(1);
        }
    }

    /// Current items in display order.
    pub fn items(&self) -> &[HistoryItem] {
        &self.items
    }

    /// Selected index.
    pub fn selected_index(&self) -> usize {
        self.selected
    }

    /// Selected item, if any.
    pub fn selected_item(&self) -> Option<&HistoryItem> {
        self.items.get(self.selected)
    }

    /// Move the selection down (wrapping).
    pub fn select_down(&mut self) {
        if !self.items.is_empty() {
            self.selected = (self.selected + 1) % self.items.len();
        }
    }

    /// Move the selection up (wrapping).
    pub fn select_up(&mut self) {
        if !self.items.is_empty() {
            self.selected = if self.selected == 0 {
                self.items.len() - 1
            } else {
                self.selected - 1
            };
        }
    }

    /// Enter on the selection: preview when items exist.
    pub fn activate(&self) -> PickerAction {
        match self.selected_item() {
            Some(item) => PickerAction::Preview(item.clone()),
            None => PickerAction::None,
        }
    }

    /// Insert the selected item into the active pane (no send).
    pub fn insert_selected(&self) -> PickerAction {
        match self.selected_item() {
            Some(item) => PickerAction::Insert(item.text.clone()),
            None => PickerAction::None,
        }
    }

    /// Build a `terminal_history::HistoryQuery` for the current state.
    pub fn to_query(
        &self,
        active_pane: &str,
        current_session: &str,
        limit: usize,
    ) -> terminal_history::HistoryQuery {
        terminal_history::HistoryQuery {
            active_pane: active_pane.to_string(),
            current_session: current_session.to_string(),
            search: if self.query.trim().is_empty() {
                None
            } else {
                Some(self.query.clone())
            },
            pane_id: None,
            scope: self.scope,
            limit,
            cursor: None,
        }
    }
}

/// Build the ordered display items from entries for the default grouped
/// scope: this pane (newest first), contiguous current-session pane groups
/// ordered by latest match, then earlier entries flat by recency.
pub fn organize(
    entries: Vec<HistoryEntry>,
    active_pane: &str,
    current_session: &str,
    query: &str,
) -> Vec<HistoryItem> {
    let mut this_pane = Vec::new();
    let mut groups: Vec<(String, i64, Vec<HistoryEntry>)> = Vec::new();
    let mut earlier = Vec::new();
    for entry in entries {
        if entry.pane_id == active_pane {
            this_pane.push(entry);
        } else if entry.session_id == current_session {
            match groups
                .iter_mut()
                .find(|(pane, _, _)| *pane == entry.pane_id)
            {
                Some((_, _, list)) => list.push(entry),
                None => {
                    let ts = entry.ts_utc.clone();
                    groups.push((entry.pane_id.clone(), order_key(&ts), vec![entry]));
                }
            }
        } else {
            earlier.push(entry);
        }
    }
    // Groups ordered by latest matching entry (ts_utc desc), pane_id asc.
    groups.sort_by(|a, b| {
        b.2.first()
            .map(|e| e.ts_utc.clone())
            .cmp(&a.2.first().map(|e| e.ts_utc.clone()))
            .then(a.0.cmp(&b.0))
    });
    let mut items = Vec::new();
    for entry in this_pane {
        items.push(to_item(HistorySection::ThisPane, entry, query));
    }
    for (_, _, mut list) in groups {
        list.sort_by(|a, b| b.ts_utc.cmp(&a.ts_utc).then(b.id.cmp(&a.id)));
        for entry in list {
            items.push(to_item(HistorySection::CurrentSession, entry, query));
        }
    }
    earlier.sort_by(|a, b| b.ts_utc.cmp(&a.ts_utc).then(b.id.cmp(&a.id)));
    for entry in earlier {
        items.push(to_item(HistorySection::Earlier, entry, query));
    }
    items
}

fn order_key(ts: &str) -> i64 {
    // Only used as a placeholder slot; groups are re-sorted by their first
    // entry's timestamp above.
    ts.len() as i64
}

fn to_item(section: HistorySection, entry: HistoryEntry, query: &str) -> HistoryItem {
    let is_output = entry.kind.as_str() == "output";
    let display = truncate_display(&entry.text, 120);
    let highlights = highlight_ranges(&display, query);
    HistoryItem {
        section,
        pane_id: entry.pane_id,
        text: display,
        ts_utc: entry.ts_utc,
        exit_code: entry.exit_code,
        dup_count: entry.dup_count,
        is_output,
        highlights,
    }
}

/// Single-line truncation with an ellipsis (match highlighting operates on
/// the displayed text).
pub fn truncate_display(text: &str, max_chars: usize) -> String {
    let single: String = text
        .chars()
        .map(|ch| if ch == '\n' || ch == '\r' { ' ' } else { ch })
        .collect();
    if single.chars().count() <= max_chars {
        return single;
    }
    let mut out: String = single.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Highlight ranges `(char_start, char_end)` for query terms in `text`
/// (case-insensitive, same term sanitization as search: whitespace-separated
/// words, quotes stripped).
pub fn highlight_ranges(text: &str, query: &str) -> Vec<(usize, usize)> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|term| term.trim_matches('"').to_lowercase())
        .filter(|term| !term.is_empty())
        .collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let mut ranges = Vec::new();
    for term in terms {
        let term_chars: Vec<char> = term.chars().collect();
        if term_chars.is_empty() || term_chars.len() > lower.len() {
            continue;
        }
        let mut index = 0usize;
        while index + term_chars.len() <= lower.len() {
            if lower[index..index + term_chars.len()] == term_chars[..] {
                ranges.push((index, index + term_chars.len()));
                index += term_chars.len();
            } else {
                index += 1;
            }
        }
    }
    ranges.sort();
    ranges
}
