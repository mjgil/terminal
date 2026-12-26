// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Core VT conformance slice B (task 5): wide/CJK/grapheme cells, combining
//! marks, bracketed paste framing, mouse reporting modes/encoding and
//! synchronized output. See `docs/protocol-coverage.md`.

use terminal_core::{
    char_width, encode_mouse, frame_paste, is_combining, is_wide, mouse_reporting_enabled,
    MouseEncoding, MouseEvent, MouseEventKind, MouseMode, Terminal, CONTINUATION,
    MAX_COMBINING_PER_CELL,
};

#[test]
fn char_width_classifies_ascii_wide_and_combining() {
    assert_eq!(char_width('a'), 1);
    assert_eq!(char_width('é'), 1);
    assert_eq!(char_width('日'), 2);
    assert_eq!(char_width('🚀'), 2);
    assert_eq!(char_width('\u{0301}'), 0);
    assert_eq!(char_width('\u{200B}'), 0);
    assert!(is_wide('한'));
    assert!(is_combining('\u{0301}'));
    assert!(!is_wide('a'));
    assert!(!is_combining('a'));
}

#[test]
fn wide_cjk_char_occupies_two_cells_with_continuation() {
    let mut terminal = Terminal::new(2, 6);
    terminal.feed("日本");
    assert_eq!(terminal.cell(0, 0).unwrap().ch, '日');
    assert_eq!(terminal.cell(0, 1).unwrap().ch, CONTINUATION);
    assert_eq!(terminal.cell(0, 2).unwrap().ch, '本');
    assert_eq!(terminal.cell(0, 3).unwrap().ch, CONTINUATION);
    assert_eq!(terminal.line_text(0), "日本");
    assert_eq!(terminal.cursor(), (0, 4));
}

#[test]
fn emoji_is_wide() {
    let mut terminal = Terminal::new(2, 6);
    terminal.feed("🚀x");
    assert_eq!(terminal.cell(0, 0).unwrap().ch, '🚀');
    assert_eq!(terminal.cell(0, 1).unwrap().ch, CONTINUATION);
    assert_eq!(terminal.cell(0, 2).unwrap().ch, 'x');
}

#[test]
fn wide_char_wraps_when_only_one_column_remains() {
    let mut terminal = Terminal::new(2, 5);
    terminal.feed("abcd日");
    // After "abcd" the cursor is pending-wrap at col 4; 日 wraps to row 1.
    assert_eq!(terminal.cell(1, 0).unwrap().ch, '日');
    assert_eq!(terminal.cell(1, 1).unwrap().ch, CONTINUATION);
    assert_eq!(terminal.line_text(0), "abcd");
    assert_eq!(terminal.line_text(1), "日");
}

#[test]
fn erase_removes_both_halves_of_a_wide_pair() {
    let mut terminal = Terminal::new(2, 6);
    terminal.feed("日本");
    terminal.feed("\x1b[1;1H\x1b[1X"); // erase one char at col 0
    assert_eq!(terminal.cell(0, 0).unwrap().ch, ' ');
    assert_eq!(terminal.cell(0, 1).unwrap().ch, ' ');
    assert_eq!(terminal.cell(0, 2).unwrap().ch, '本');
}

#[test]
fn erase_of_continuation_clears_the_base_cell() {
    let mut terminal = Terminal::new(2, 6);
    terminal.feed("日本");
    terminal.feed("\x1b[1;2H\x1b[1X"); // erase the continuation cell
    assert_eq!(terminal.cell(0, 0).unwrap().ch, ' ');
    assert_eq!(terminal.cell(0, 1).unwrap().ch, ' ');
    assert_eq!(terminal.line_text(0), "  本");
}

#[test]
fn resize_truncating_a_wide_pair_keeps_cells_consistent() {
    let mut terminal = Terminal::new(1, 6);
    terminal.feed("日本語");
    terminal.resize(1, 4); // keeps 日 + 本? cols 0..4: 日(0,1) 本(2,3)
    assert_eq!(terminal.cell(0, 0).unwrap().ch, '日');
    assert_eq!(terminal.cell(0, 1).unwrap().ch, CONTINUATION);
    assert_eq!(terminal.cell(0, 2).unwrap().ch, '本');
    assert_eq!(terminal.cell(0, 3).unwrap().ch, CONTINUATION);
    assert_eq!(terminal.line_text(0), "日本");
}

#[test]
fn combining_mark_attaches_to_the_previous_cell_and_is_bounded() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed("e\u{0301}");
    assert_eq!(terminal.line_text(0), "e\u{0301}");
    // Attaching more combining marks than the cap discards extras silently.
    for _ in 0..(MAX_COMBINING_PER_CELL + 3) {
        terminal.feed("\u{0301}");
    }
    let text = terminal.line_text(0);
    assert_eq!(
        text.chars().filter(|c| *c == '\u{0301}').count(),
        MAX_COMBINING_PER_CELL
    );
}

#[test]
fn combining_mark_on_blank_cell_is_ignored() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed("\u{0301}");
    assert_eq!(terminal.line_text(0), "");
}

#[test]
fn screen_text_skips_continuation_cells() {
    let mut terminal = Terminal::new(2, 4);
    terminal.feed("日本");
    assert_eq!(terminal.screen_text(), "日本");
}

#[test]
fn bracketed_paste_mode_frames_paste_only_when_enabled() {
    let mut terminal = Terminal::new(1, 4);
    assert!(!terminal.modes().bracketed_paste);
    assert_eq!(frame_paste(&terminal.modes(), "hi\r"), b"hi\r".to_vec());
    terminal.feed("\x1b[?2004h");
    assert!(terminal.modes().bracketed_paste);
    assert_eq!(
        frame_paste(&terminal.modes(), "hi"),
        b"\x1b[200~hi\x1b[201~".to_vec()
    );
    terminal.feed("\x1b[?2004l");
    assert_eq!(frame_paste(&terminal.modes(), "hi"), b"hi".to_vec());
}

#[test]
fn mouse_mode_sequences_are_tracked() {
    let mut terminal = Terminal::new(1, 4);
    assert_eq!(terminal.modes().mouse_mode, MouseMode::Off);
    terminal.feed("\x1b[?1000h");
    assert_eq!(terminal.modes().mouse_mode, MouseMode::Normal);
    terminal.feed("\x1b[?1002h");
    assert_eq!(terminal.modes().mouse_mode, MouseMode::Button);
    terminal.feed("\x1b[?1003h");
    assert_eq!(terminal.modes().mouse_mode, MouseMode::AnyEvent);
    terminal.feed("\x1b[?1003l");
    assert_eq!(terminal.modes().mouse_mode, MouseMode::Off);
    terminal.feed("\x1b[?9h");
    assert_eq!(terminal.modes().mouse_mode, MouseMode::X10);
    terminal.feed("\x1b[?9l");
    assert_eq!(terminal.modes().mouse_mode, MouseMode::Off);
}

#[test]
fn mouse_encoding_sequences_are_tracked() {
    let mut terminal = Terminal::new(1, 4);
    assert_eq!(terminal.modes().mouse_encoding, MouseEncoding::Legacy);
    terminal.feed("\x1b[?1006h");
    assert_eq!(terminal.modes().mouse_encoding, MouseEncoding::Sgr);
    terminal.feed("\x1b[?1015h");
    assert_eq!(terminal.modes().mouse_encoding, MouseEncoding::Urxvt);
    terminal.feed("\x1b[?1015l\x1b[?1006l");
    assert_eq!(terminal.modes().mouse_encoding, MouseEncoding::Legacy);
}

#[test]
fn sgr_mouse_encoding_uses_one_based_coordinates_and_m_release() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed("\x1b[?1000h\x1b[?1006h");
    let press = MouseEvent {
        row: 2,
        col: 5,
        button: 0,
        kind: MouseEventKind::Press,
        modifiers: 0,
    };
    assert_eq!(
        encode_mouse(&terminal.modes(), &press).unwrap(),
        b"\x1b[<0;6;3M".to_vec()
    );
    let release = MouseEvent {
        kind: MouseEventKind::Release,
        ..press
    };
    assert_eq!(
        encode_mouse(&terminal.modes(), &release).unwrap(),
        b"\x1b[<0;6;3m".to_vec()
    );
}

#[test]
fn legacy_mouse_encoding_pads_coordinates() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed("\x1b[?1000h");
    let press = MouseEvent {
        row: 0,
        col: 0,
        button: 2,
        kind: MouseEventKind::Press,
        modifiers: 0,
    };
    assert_eq!(
        encode_mouse(&terminal.modes(), &press).unwrap(),
        vec![0x1b, b'[', b'M', 34, 33, 33]
    );
}

#[test]
fn urxvt_mouse_encoding_matches_format() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed("\x1b[?1002h\x1b[?1015h");
    let drag = MouseEvent {
        row: 1,
        col: 2,
        button: 0,
        kind: MouseEventKind::Drag,
        modifiers: 4,
    };
    assert_eq!(
        encode_mouse(&terminal.modes(), &drag).unwrap(),
        b"\x1b[36;3;2M".to_vec()
    );
}

#[test]
fn mouse_events_are_filtered_by_mode() {
    let mut terminal = Terminal::new(1, 4);
    assert!(!mouse_reporting_enabled(
        &terminal.modes(),
        MouseEventKind::Press
    ));
    terminal.feed("\x1b[?1000h");
    assert!(mouse_reporting_enabled(
        &terminal.modes(),
        MouseEventKind::Press
    ));
    assert!(mouse_reporting_enabled(
        &terminal.modes(),
        MouseEventKind::Release
    ));
    assert!(!mouse_reporting_enabled(
        &terminal.modes(),
        MouseEventKind::Drag
    ));
    assert!(!mouse_reporting_enabled(
        &terminal.modes(),
        MouseEventKind::Motion
    ));
    terminal.feed("\x1b[?1002h");
    assert!(mouse_reporting_enabled(
        &terminal.modes(),
        MouseEventKind::Drag
    ));
    assert!(!mouse_reporting_enabled(
        &terminal.modes(),
        MouseEventKind::Motion
    ));
    terminal.feed("\x1b[?1003h");
    assert!(mouse_reporting_enabled(
        &terminal.modes(),
        MouseEventKind::Motion
    ));
    assert!(mouse_reporting_enabled(
        &terminal.modes(),
        MouseEventKind::Drag
    ));
}

#[test]
fn synchronized_output_mode_flag() {
    let mut terminal = Terminal::new(1, 4);
    assert!(!terminal.modes().synchronized_output);
    terminal.feed("\x1b[?2026h");
    assert!(terminal.modes().synchronized_output);
    terminal.feed("\x1b[?2026l");
    assert!(!terminal.modes().synchronized_output);
}
