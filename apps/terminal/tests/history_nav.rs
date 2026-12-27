// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! History preview/actions and per-pane history navigation tests (task 29).

use terminal::history_nav::{
    should_forward_updown_to_shell, HistoryAction, HistoryNavConfig, PaneNav, PreviewState,
};
use terminal::history_ui::{HistoryItem, HistorySection};
use terminal::selection::MemoryClipboard;

fn item(text: &str, pane: &str) -> HistoryItem {
    HistoryItem {
        section: HistorySection::ThisPane,
        pane_id: pane.to_string(),
        text: text.to_string(),
        ts_utc: "2026-01-01T10:00:00.000Z".to_string(),
        exit_code: Some(0),
        dup_count: 1,
        is_output: false,
        highlights: Vec::new(),
    }
}

#[test]
fn copy_copies_full_text_to_the_clipboard_sink() {
    let mut preview = PreviewState::new();
    preview.open(item("git status --short", "p1"));
    let mut sink = MemoryClipboard::default();
    let action = preview.copy(&mut sink);
    assert_eq!(
        action,
        HistoryAction::Copy("git status --short".to_string())
    );
    assert_eq!(sink.system.as_deref(), Some("git status --short"));
}

#[test]
fn insert_jump_and_send_actions_behave_as_specified() {
    let mut preview = PreviewState::new();
    preview.open(item("make test", "p2"));
    assert_eq!(
        preview.insert(),
        HistoryAction::Insert("make test".to_string())
    );
    // Jump only when the pane is live.
    assert_eq!(preview.jump(&["p1".to_string()]), HistoryAction::None);
    assert_eq!(
        preview.jump(&["p1".to_string(), "p2".to_string()]),
        HistoryAction::JumpToPane("p2".to_string())
    );
    // Send requires confirmation by default.
    let config = HistoryNavConfig::default();
    assert!(config.confirm_send);
    assert_eq!(
        preview.send(config),
        HistoryAction::ConfirmSend("make test".to_string())
    );
    preview.confirm_send();
    assert_eq!(
        preview.send(config),
        HistoryAction::Insert("make test".to_string())
    );
    // With confirm_send off the entry can send immediately.
    let fast = HistoryNavConfig {
        confirm_send: false,
        ..config
    };
    assert_eq!(
        preview.send(fast),
        HistoryAction::Insert("make test".to_string())
    );
}

#[test]
fn preview_scrolls_and_truncates_display_lines() {
    let long_line = "x".repeat(30);
    let text = format!("line1\nline2\n{long_line}\nline4");
    let mut preview = PreviewState::new();
    preview.open(item(&text, "p1"));
    let visible = preview.visible_text(10, 2);
    assert_eq!(visible.len(), 2);
    assert_eq!(visible[0], "line1");
    assert_eq!(visible[1], "line2");
    assert_eq!(preview.max_scroll(2), 2);
    preview.scroll_by(2, preview.max_scroll(2));
    assert_eq!(preview.scroll(), 2);
    let visible = preview.visible_text(10, 2);
    assert_eq!(visible[0], "xxxxxxxxx…");
    assert_eq!(visible[1], "line4");
    // Clamped at both ends.
    preview.scroll_by(100, preview.max_scroll(2));
    assert_eq!(preview.scroll(), 2);
    preview.scroll_by(-100, preview.max_scroll(2));
    assert_eq!(preview.scroll(), 0);
    // Full text is preserved in the item.
    assert_eq!(preview.item().unwrap().text, text);
    preview.close();
    assert!(!preview.is_open());
    assert_eq!(preview.insert(), HistoryAction::None);
}

#[test]
fn pane_nav_is_off_by_default_and_keys_pass_through_to_the_shell() {
    let config = HistoryNavConfig::default();
    assert!(!config.pane_nav);
    assert!(should_forward_updown_to_shell(config));
    let mut nav = PaneNav::new();
    nav.set_entries(vec!["ls".to_string(), "git status".to_string()]);
    assert!(!nav.intercept_key(config, true));
    assert_eq!(nav.up(config, true), None);
    assert_eq!(nav.down(config, true), None);
    assert_eq!(nav.index(), None);
}

#[test]
fn pane_nav_on_walks_history_only_at_an_idle_prompt() {
    let config = HistoryNavConfig {
        pane_nav: true,
        ..HistoryNavConfig::default()
    };
    assert!(!should_forward_updown_to_shell(config));
    let mut nav = PaneNav::new();
    nav.set_entries(vec!["ls".to_string(), "git status".to_string()]);
    // Not idle (a command is running): never intercept.
    assert!(!nav.intercept_key(config, false));
    assert_eq!(nav.up(config, false), None);
    // Idle prompt: Up walks backwards, Down forwards, then back to prompt.
    assert_eq!(nav.up(config, true).as_deref(), Some("git status"));
    assert_eq!(nav.up(config, true).as_deref(), Some("ls"));
    assert_eq!(nav.up(config, true), None, "no wrap past the oldest");
    assert_eq!(nav.down(config, true).as_deref(), Some("git status"));
    assert_eq!(nav.down(config, true).as_deref(), Some(""));
    assert_eq!(nav.index(), None);
    assert_eq!(nav.down(config, true), None);
    // Typing resets navigation.
    nav.up(config, true);
    nav.reset();
    assert_eq!(nav.index(), None);
}

#[test]
fn pane_nav_with_no_entries_never_intercepts() {
    let config = HistoryNavConfig {
        pane_nav: true,
        ..HistoryNavConfig::default()
    };
    let mut nav = PaneNav::new();
    assert!(!nav.intercept_key(config, true));
    assert_eq!(nav.up(config, true), None);
}
