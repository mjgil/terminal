// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Core VT conformance slice A (task 4): alternate screen (`?47`/`?1047`/
//! `?1049`), DECSTBM scroll regions, SM/RM mode state incl. DECCKM, and
//! DSR/CPR replies. See `docs/protocol-coverage.md`.

use terminal_core::{ArrowKey, Terminal};

#[test]
fn alt_screen_1049_saves_and_restores_main_screen() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("main");
    terminal.feed("\x1b[?1049h");
    assert!(terminal.alt_screen());
    assert_eq!(terminal.screen_text(), "");
    terminal.feed("alt");
    assert_eq!(terminal.screen_text(), "alt");
    terminal.feed("\x1b[?1049l");
    assert!(!terminal.alt_screen());
    assert_eq!(terminal.screen_text(), "main");
    assert_eq!(terminal.cursor(), (0, 4));
}

#[test]
fn alt_screen_1049_restores_cursor_position() {
    let mut terminal = Terminal::new(3, 8);
    terminal.feed("\x1b[2;3Hm");
    terminal.feed("\x1b[?1049h");
    assert_eq!(terminal.cursor(), (0, 0));
    terminal.feed("\x1b[3;4Hx");
    terminal.feed("\x1b[?1049l");
    assert_eq!(terminal.cursor(), (1, 3));
    assert_eq!(terminal.line_text(1), "  m");
}

#[test]
fn alt_screen_47_and_1047_toggle_without_restoring_cursor() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("main\x1b[?47h");
    assert!(terminal.alt_screen());
    terminal.feed("\x1b[?47l");
    assert!(!terminal.alt_screen());
    assert_eq!(terminal.screen_text(), "main");

    terminal.feed("\x1b[?1047h");
    assert!(terminal.alt_screen());
    terminal.feed("alt");
    terminal.feed("\x1b[?1047l");
    assert_eq!(terminal.screen_text(), "main");
}

#[test]
fn alt_screen_reenter_is_idempotent() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("main");
    terminal.feed("\x1b[?1049h");
    terminal.feed("alt");
    terminal.feed("\x1b[?1049h");
    assert_eq!(terminal.screen_text(), "alt");
    terminal.feed("\x1b[?1049l");
    assert_eq!(terminal.screen_text(), "main");
}

#[test]
fn leaving_alt_screen_when_not_active_is_a_noop() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("main");
    terminal.feed("\x1b[?1049l");
    assert_eq!(terminal.screen_text(), "main");
    assert!(!terminal.alt_screen());
}

#[test]
fn scroll_region_limits_line_feed_scrolling() {
    let mut terminal = Terminal::new(5, 4);
    for row in 0..5 {
        terminal.feed(&format!("\x1b[{};1Hr{row}", row + 1));
    }
    assert_eq!(terminal.screen_lines(), ["r0", "r1", "r2", "r3", "r4"]);
    // Region rows 2..=3 (1-based 2..4).
    terminal.feed("\x1b[2;4r");
    assert_eq!(terminal.scroll_region(), (1, 3));
    // Cursor homed by DECSTBM.
    assert_eq!(terminal.cursor(), (0, 0));
    // Move into the region's last row and line-feed: only the region scrolls.
    terminal.feed("\x1b[4;1H\nX");
    assert_eq!(terminal.screen_lines(), ["r0", "r2", "r3", "X", "r4"]);
    assert_eq!(terminal.cell(3, 0).unwrap().ch, 'X');
}

#[test]
fn scroll_region_index_at_region_bottom_keeps_rows_outside() {
    let mut terminal = Terminal::new(4, 4);
    terminal.feed("a\r\nb\r\nc\r\nd");
    terminal.feed("\x1b[2;3r");
    terminal.feed("\x1b[3;1H\n");
    assert_eq!(terminal.screen_lines(), ["a", "c", "", "d"]);
}

#[test]
fn scroll_region_reset_with_no_params() {
    let mut terminal = Terminal::new(4, 4);
    terminal.feed("\x1b[2;3r");
    assert_eq!(terminal.scroll_region(), (1, 2));
    terminal.feed("\x1b[r");
    assert_eq!(terminal.scroll_region(), (0, 3));
    // Cursor homed by the reset.
    assert_eq!(terminal.cursor(), (0, 0));
}

#[test]
fn scroll_region_su_sd_operate_inside_region() {
    let mut terminal = Terminal::new(4, 4);
    terminal.feed("a\r\nb\r\nc\r\nd");
    terminal.feed("\x1b[2;3r");
    terminal.feed("\x1b[S");
    assert_eq!(terminal.screen_lines(), ["a", "c", "", "d"]);
    terminal.feed("\x1b[T");
    assert_eq!(terminal.screen_lines(), ["a", "", "c", "d"]);
}

#[test]
fn invalid_scroll_region_resets_to_full_screen() {
    let mut terminal = Terminal::new(4, 4);
    terminal.feed("\x1b[3;2r");
    assert_eq!(terminal.scroll_region(), (0, 3));
}

#[test]
fn mode_decckm_toggles_app_cursor_keys() {
    let mut terminal = Terminal::new(2, 8);
    assert!(!terminal.modes().app_cursor_keys);
    assert_eq!(terminal.arrow_key(ArrowKey::Up), b"\x1b[A");
    terminal.feed("\x1b[?1h");
    assert!(terminal.modes().app_cursor_keys);
    assert_eq!(terminal.arrow_key(ArrowKey::Up), b"\x1bOA");
    assert_eq!(terminal.arrow_key(ArrowKey::Down), b"\x1bOB");
    assert_eq!(terminal.arrow_key(ArrowKey::Right), b"\x1bOC");
    assert_eq!(terminal.arrow_key(ArrowKey::Left), b"\x1bOD");
    terminal.feed("\x1b[?1l");
    assert!(!terminal.modes().app_cursor_keys);
    assert_eq!(terminal.arrow_key(ArrowKey::Up), b"\x1b[A");
}

#[test]
fn mode_autowrap_and_cursor_visibility_track_sm_rm() {
    let mut terminal = Terminal::new(2, 4);
    assert!(terminal.modes().autowrap);
    assert!(terminal.modes().cursor_visible);
    terminal.feed("\x1b[?7l\x1b[?25l");
    assert!(!terminal.modes().autowrap);
    assert!(!terminal.modes().cursor_visible);
    terminal.feed("\x1b[?7h\x1b[?25h");
    assert!(terminal.modes().autowrap);
    assert!(terminal.modes().cursor_visible);
}

#[test]
fn unknown_modes_are_counted_not_fatal() {
    let mut terminal = Terminal::new(2, 4);
    terminal.feed("\x1b[?9999h\x1b[?8888h");
    assert_eq!(terminal.modes().unknown_modes, 2);
    terminal.feed("ok");
    assert_eq!(terminal.line_text(0), "ok");
}

#[test]
fn dsr_status_reports_ok_and_cpr_reports_cursor_position() {
    let mut terminal = Terminal::new(4, 10);
    terminal.feed("\x1b[3;5H");
    terminal.feed("\x1b[6n");
    assert_eq!(terminal.take_replies(), b"\x1b[3;5R");
    terminal.feed("\x1b[5n");
    assert_eq!(terminal.take_replies(), b"\x1b[0n");
    // Taking clears the queue.
    assert!(terminal.take_replies().is_empty());
}

#[test]
fn dsr_unknown_parameter_produces_no_reply() {
    let mut terminal = Terminal::new(2, 4);
    terminal.feed("\x1b[99n");
    assert!(terminal.take_replies().is_empty());
}

#[test]
fn dsr_cpr_is_one_based_at_home() {
    let mut terminal = Terminal::new(2, 4);
    terminal.feed("\x1b[6n");
    assert_eq!(terminal.pending_replies(), b"\x1b[1;1R");
}

#[test]
fn alt_screen_switch_does_not_lose_scroll_region_default() {
    let mut terminal = Terminal::new(4, 4);
    terminal.feed("\x1b[2;3r");
    terminal.feed("\x1b[?1049h");
    assert_eq!(terminal.scroll_region(), (0, 3));
    terminal.feed("\x1b[?1049l");
    assert_eq!(terminal.scroll_region(), (0, 3));
}
