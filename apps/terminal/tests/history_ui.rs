// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! History picker overlay tests (task 28): section/group order matches the
//! fixture, scope toggles, truncation/highlight, disabled state, keyboard
//! navigation and query building.

use terminal::history_ui::{
    highlight_ranges, organize, truncate_display, HistoryPicker, HistorySection, PickerAction,
};
use terminal_history::{EntryKind, HistoryEntry, HistoryPage, HistoryScope};

fn entry(
    id: i64,
    pane: &str,
    session: &str,
    ts: &str,
    text: &str,
    kind: EntryKind,
) -> HistoryEntry {
    HistoryEntry {
        id,
        pane_id: pane.to_string(),
        session_id: session.to_string(),
        window_id: None,
        kind,
        ts_utc: ts.to_string(),
        first_ts_utc: ts.to_string(),
        ts_mono_ns: id,
        seq: id,
        text: text.to_string(),
        cwd: None,
        exit_code: None,
        duration_ms: None,
        text_hash: [0u8; 32],
        pane_title: None,
        dup_count: 1,
        closed_at: None,
    }
}

fn fixture() -> Vec<HistoryEntry> {
    // Active pane p1 session s1; p3 is another pane in s1; p2 is in s2.
    vec![
        entry(
            1,
            "p1",
            "s1",
            "2026-01-01T10:04:00.000Z",
            "p1 newest",
            EntryKind::Command,
        ),
        entry(
            2,
            "p1",
            "s1",
            "2026-01-01T10:00:00.000Z",
            "p1 older",
            EntryKind::Command,
        ),
        entry(
            3,
            "p3",
            "s1",
            "2026-01-01T10:03:00.000Z",
            "p3 match",
            EntryKind::Command,
        ),
        entry(
            4,
            "p2",
            "s2",
            "2026-01-01T10:05:00.000Z",
            "p2 earlier",
            EntryKind::Command,
        ),
    ]
}

#[test]
fn sections_and_group_order_match_the_fixture() {
    let items = organize(fixture(), "p1", "s1", "");
    let shape: Vec<(HistorySection, &str)> = items
        .iter()
        .map(|item| (item.section, item.text.as_str()))
        .collect();
    assert_eq!(
        shape,
        vec![
            (HistorySection::ThisPane, "p1 newest"),
            (HistorySection::ThisPane, "p1 older"),
            (HistorySection::CurrentSession, "p3 match"),
            (HistorySection::Earlier, "p2 earlier"),
        ]
    );
}

#[test]
fn current_session_groups_are_contiguous_ordered_by_latest_match() {
    let mut entries = fixture();
    // Add an older p3 entry and a newer p4 entry in the same session.
    entries.push(entry(
        5,
        "p3",
        "s1",
        "2026-01-01T10:02:00.000Z",
        "p3 older",
        EntryKind::Command,
    ));
    entries.push(entry(
        6,
        "p4",
        "s1",
        "2026-01-01T10:06:00.000Z",
        "p4 newest",
        EntryKind::Command,
    ));
    let items = organize(entries, "p1", "s1", "");
    // Group p4 (latest 10:06) before p3 (latest 10:03); contiguous.
    let group_order: Vec<&str> = items
        .iter()
        .filter(|item| item.section == HistorySection::CurrentSession)
        .map(|item| item.text.as_str())
        .collect();
    assert_eq!(group_order, vec!["p4 newest", "p3 match", "p3 older"]);
}

#[test]
fn scope_toggle_cycles_grouped_flat_global() {
    let mut picker = HistoryPicker::new();
    assert_eq!(picker.scope(), HistoryScope::PaneGrouped);
    picker.toggle_scope();
    assert_eq!(picker.scope(), HistoryScope::ScopeFlat);
    picker.toggle_scope();
    assert_eq!(picker.scope(), HistoryScope::GlobalRecency);
    picker.toggle_scope();
    assert_eq!(picker.scope(), HistoryScope::PaneGrouped);
}

#[test]
fn truncation_is_single_line_and_highlights_matched_terms() {
    let long = format!("{}\nsecond line", "x".repeat(200));
    let truncated = truncate_display(&long, 20);
    assert_eq!(truncated.chars().count(), 20);
    assert!(truncated.ends_with('…'));
    assert!(!truncated.contains('\n'));
    assert_eq!(truncate_display("short", 20), "short");

    let ranges = highlight_ranges("git status and GIT log", "git");
    assert_eq!(ranges, vec![(0, 3), (15, 18)]);
    // Phrase terms strip quotes.
    let ranges = highlight_ranges("git status", "\"status\"");
    assert_eq!(ranges, vec![(4, 10)]);
    assert!(highlight_ranges("abc", "").is_empty());
}

#[test]
fn disabled_history_hides_sections_and_reports_reason() {
    let mut picker = HistoryPicker::new();
    picker.open();
    assert!(picker.is_open());
    picker.apply_page(
        HistoryPage {
            entries: fixture(),
            next_cursor: None,
            partial: false,
        },
        "p1",
        "s1",
    );
    assert!(!picker.items().is_empty());
    picker.set_disabled(Some("history is disabled in config"));
    assert!(picker.is_disabled());
    assert!(picker.items().is_empty(), "sections hidden when disabled");
    assert_eq!(
        picker.disabled_reason(),
        Some("history is disabled in config")
    );
    picker.set_disabled(None);
    assert!(!picker.is_disabled());
}

#[test]
fn keyboard_navigation_wraps_and_activates_selected_item() {
    let mut picker = HistoryPicker::new();
    picker.open();
    picker.apply_page(
        HistoryPage {
            entries: fixture(),
            next_cursor: None,
            partial: false,
        },
        "p1",
        "s1",
    );
    assert_eq!(picker.selected_index(), 0);
    picker.select_down();
    assert_eq!(picker.selected_item().unwrap().text, "p1 older");
    picker.select_down();
    picker.select_down();
    assert_eq!(picker.selected_item().unwrap().text, "p2 earlier");
    picker.select_down();
    assert_eq!(picker.selected_index(), 0, "navigation wraps");
    picker.select_up();
    assert_eq!(picker.selected_item().unwrap().text, "p2 earlier");
    let action = picker.activate();
    match action {
        PickerAction::Preview(item) => assert_eq!(item.text, "p2 earlier"),
        other => panic!("unexpected {other:?}"),
    }
    match picker.insert_selected() {
        PickerAction::Insert(text) => assert_eq!(text, "p2 earlier"),
        other => panic!("unexpected {other:?}"),
    }
    picker.toggle();
    assert!(!picker.is_open());
}

#[test]
fn query_building_reflects_search_scope_and_partial_flag() {
    let mut picker = HistoryPicker::new();
    picker.set_query("git");
    picker.toggle_scope();
    let query = picker.to_query("p1", "s1", 50);
    assert_eq!(query.search.as_deref(), Some("git"));
    assert_eq!(query.scope, HistoryScope::ScopeFlat);
    assert_eq!(query.limit, 50);
    assert_eq!(query.active_pane, "p1");
    assert_eq!(query.current_session, "s1");
    picker.set_query("   ");
    assert!(picker.to_query("p1", "s1", 50).search.is_none());
    picker.apply_page(
        HistoryPage {
            entries: vec![],
            next_cursor: None,
            partial: true,
        },
        "p1",
        "s1",
    );
    assert!(
        picker.is_partial(),
        "LIKE fallback marks the result partial"
    );
}

#[test]
fn pane_titles_are_used_for_group_headers() {
    let mut picker = HistoryPicker::new();
    let mut titles = std::collections::BTreeMap::new();
    titles.insert("p3".to_string(), "vim".to_string());
    picker.set_pane_titles(titles);
    assert_eq!(picker.pane_title("p3"), "vim");
    assert_eq!(picker.pane_title("p9"), "p9");
}
