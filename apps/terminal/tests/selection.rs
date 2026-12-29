// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Selection, copy/paste and OSC 52 clipboard policy tests (task 14):
//! (a) cell/word/line selection shapes, trailing-space trim, bounded copy,
//! copy/paste actions, clear semantics; (b) OSC 52 write boundary
//! accepted/oversize denied/read denied and config toggles.

use terminal::osc_bind::Osc52Policy;
use terminal::selection::{
    bound_copy, copy_selection, osc52_read, osc52_write, scrollback_selection_text, selected_text,
    selection_spans, word_at, ClipboardSink, MemoryClipboard, Osc52Config, Osc52Stats,
    SelectionKind, SelectionState, COPY_MAX_BYTES,
};
use terminal_core::{ParserBounds, Terminal, OSC52_CLIPBOARD_MAX_BYTES};

fn grid() -> Terminal {
    let mut terminal = Terminal::new(4, 20);
    terminal.feed("hello world foo\r\nsecond line\r\nthird   \r\nfourth");
    terminal
}

fn state_with_drag(terminal: &Terminal) -> SelectionState {
    let mut state = SelectionState::default();
    // Select "world" cells (row 0, cols 6..=10).
    state.begin(1, 0, 6, 1);
    state.drag_to(0, 10);
    state.end_drag();
    let _ = terminal;
    state
}

#[test]
fn cell_selection_extracts_plain_text_with_trailing_space_trim() {
    let terminal = grid();
    let mut state = state_with_drag(&terminal);
    let sel = *state.current().unwrap();
    assert_eq!(sel.kind, SelectionKind::Cell);
    assert_eq!(selected_text(&terminal, &sel).unwrap(), "world");
    // Multi-row cell selection joins rows and trims trailing spaces.
    state.begin(1, 0, 0, 1);
    state.drag_to(2, 19);
    state.end_drag();
    let sel = *state.current().unwrap();
    let text = selected_text(&terminal, &sel).unwrap();
    assert!(text.starts_with("hello world foo\nsecond line\nthird"));
    assert!(!text.ends_with(' '));
}

#[test]
fn word_selection_expands_to_word_boundaries() {
    let terminal = grid();
    assert_eq!(word_at(&terminal, 0, 7), (6, 10));
    assert_eq!(word_at(&terminal, 0, 13), (12, 14));
    // Punctuation/space is a single-cell span.
    assert_eq!(word_at(&terminal, 0, 5), (5, 5));
    let mut state = SelectionState::default();
    state.begin(1, 0, 8, 2);
    let sel = *state.current().unwrap();
    assert_eq!(sel.kind, SelectionKind::Word);
    assert_eq!(selected_text(&terminal, &sel).unwrap(), "world");
}

#[test]
fn line_selection_returns_the_whole_row() {
    let terminal = grid();
    let mut state = SelectionState::default();
    state.begin(1, 1, 3, 3);
    let sel = *state.current().unwrap();
    assert_eq!(sel.kind, SelectionKind::Line);
    assert_eq!(selected_text(&terminal, &sel).unwrap(), "second line");
}

#[test]
fn selection_spans_match_cell_word_and_line_granularity() {
    let terminal = grid();
    let mut state = state_with_drag(&terminal);
    let sel = *state.current().unwrap();
    assert_eq!(selection_spans(&terminal, &sel), vec![(0, 6, 10)]);

    state.begin(1, 0, 8, 2);
    let sel = *state.current().unwrap();
    assert_eq!(selection_spans(&terminal, &sel), vec![(0, 6, 10)]);

    state.begin(1, 1, 3, 3);
    let sel = *state.current().unwrap();
    assert_eq!(selection_spans(&terminal, &sel), vec![(1, 0, 19)]);
}

#[test]
fn selection_bounds_and_clear_semantics() {
    let terminal = grid();
    let mut state = state_with_drag(&terminal);
    assert!(state.current().is_some());
    // Plain click clears.
    state.on_click();
    assert!(state.current().is_none());
    // Pane close clears only the closed pane's selection.
    state.begin(1, 0, 0, 1);
    state.on_pane_closed(2);
    assert!(state.current().is_some());
    state.on_pane_closed(1);
    assert!(state.current().is_none());
    // Resize clears.
    state.begin(1, 0, 0, 1);
    state.on_resize();
    assert!(state.current().is_none());
}

#[test]
fn copy_buffer_is_bounded_to_one_mib() {
    let huge = "a".repeat(COPY_MAX_BYTES + 100);
    let bounded = bound_copy(&huge);
    assert_eq!(bounded.len(), COPY_MAX_BYTES);
    let small = "ok";
    assert_eq!(bound_copy(small), small);
    // Multi-byte boundary never splits a character.
    let text = "é".repeat(COPY_MAX_BYTES);
    let bounded = bound_copy(&text);
    assert!(bounded.len() <= COPY_MAX_BYTES);
    assert!(bounded.len().is_multiple_of(2));
}

#[test]
fn copy_writes_system_and_primary_when_requested() {
    let terminal = grid();
    let state = state_with_drag(&terminal);
    let sel = *state.current().unwrap();
    let mut sink = MemoryClipboard::default();
    let copied = copy_selection(&terminal, &sel, &mut sink, true).unwrap();
    assert_eq!(copied, "world");
    assert_eq!(sink.system.as_deref(), Some("world"));
    assert_eq!(sink.primary.as_deref(), Some("world"));
    assert_eq!(sink.writes, 1);
    // primary=false skips primary selection.
    let mut sink2 = MemoryClipboard::default();
    copy_selection(&terminal, &sel, &mut sink2, false).unwrap();
    assert!(sink2.primary.is_none());
    let _ = &mut sink as &mut dyn ClipboardSink;
}

#[test]
fn scrollback_selection_text_joins_ring_lines() {
    let mut terminal = Terminal::new(2, 10);
    terminal.feed("one\r\ntwo\r\nthree\r\nfour\r\nfive");
    let ring = terminal.scrollback();
    assert!(ring.len() >= 2);
    let text = scrollback_selection_text(ring, 0, ring.len() - 1);
    assert!(text.lines().any(|line| line == "one"));
    assert!(text.lines().all(|line| !line.ends_with(' ')));
}

#[test]
fn osc52_write_boundary_accepts_one_mib_and_denies_oversize() {
    let mut terminal = Terminal::new(1, 4);
    let at_cap = "c".repeat(OSC52_CLIPBOARD_MAX_BYTES - 3);
    terminal.feed(&format!("\x1b]52;{at_cap}\x07"));
    let event = terminal.take_clipboard_event().expect("at-cap write");
    match event {
        terminal_core::ClipboardEvent::Write { payload, .. } => {
            assert_eq!(payload.len(), OSC52_CLIPBOARD_MAX_BYTES - 3);
        }
        other => panic!("unexpected {other:?}"),
    }
    let one_over = "c".repeat(OSC52_CLIPBOARD_MAX_BYTES - 2);
    terminal.feed(&format!("\x1b]52;{one_over}\x07"));
    assert!(terminal.take_clipboard_event().is_none());
    assert_eq!(terminal.discarded().osc_refused, 1);
}

#[test]
fn osc52_read_query_is_denied_by_default_and_opt_in() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed("\x1b]52;c;?\x07");
    assert!(terminal.take_clipboard_event().is_none());
    assert_eq!(terminal.discarded().osc_refused, 1);

    let mut terminal = Terminal::new(1, 4);
    terminal.set_bounds(ParserBounds {
        allow_clipboard_read: true,
        ..ParserBounds::default()
    });
    terminal.feed("\x1b]52;c;?\x07");
    assert!(matches!(
        terminal.take_clipboard_event(),
        Some(terminal_core::ClipboardEvent::ReadQuery { .. })
    ));
}

#[test]
fn osc52_policy_toggles_and_counters() {
    let mut stats = Osc52Stats::default();
    let config = Osc52Config::default();
    assert!(config.write_allowed);
    assert!(!config.read_allowed);
    assert_eq!(
        osc52_write(config, &mut stats, "YWJj", 1024).as_deref(),
        Some("YWJj")
    );
    assert_eq!(stats.writes_allowed, 1);

    // Deny writes via config.
    let deny = Osc52Config {
        write_allowed: false,
        ..config
    };
    assert_eq!(osc52_write(deny, &mut stats, "YWJj", 1024), None);
    assert_eq!(stats.writes_denied, 1);

    // Oversize payload is denied even when writes are allowed.
    assert_eq!(osc52_write(config, &mut stats, "12345", 4), None);
    assert_eq!(stats.writes_denied, 2);

    // Reads denied by default, allowed when opted in.
    assert!(!osc52_read(config, &mut stats));
    assert_eq!(stats.reads_denied, 1);
    let allow_read = Osc52Config {
        read_allowed: true,
        ..config
    };
    assert!(osc52_read(allow_read, &mut stats));

    // App-layer Osc52Policy mirrors the config toggles.
    let mut policy = Osc52Policy::default();
    assert_eq!(policy.on_write("c", "YWJj").as_deref(), Some("YWJj"));
    policy.write_allowed = false;
    assert!(policy.on_write("c", "YWJj").is_none());
}
