// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Core unit tests (kept in a child module so `src/lib.rs` stays compact).

use super::*;

#[test]
fn blank_terminal_has_no_text() {
    let terminal = Terminal::new(4, 10);
    assert_eq!(terminal.screen_text(), "");
    assert_eq!(terminal.cursor(), (0, 0));
}

#[test]
fn resize_preserves_overlap() {
    let mut terminal = Terminal::new(3, 5);
    terminal.feed("abcde\r\nfghij");
    terminal.resize(2, 3);
    assert_eq!(terminal.screen_text(), "abc\nfgh");
    assert_eq!(terminal.rows(), 2);
    assert_eq!(terminal.cols(), 3);
}

#[test]
fn sgr_sets_and_resets_pen() {
    let mut terminal = Terminal::new(2, 10);
    terminal.feed("\x1b[1;3;31;44mX");
    let cell = terminal.cell(0, 0).unwrap();
    assert_eq!(cell.ch, 'X');
    assert!(cell.attrs.bold);
    assert!(cell.attrs.italic);
    assert_eq!(cell.fg, Color::Indexed(1));
    assert_eq!(cell.bg, Color::Indexed(4));
    terminal.feed("\x1b[0mY");
    let cell = terminal.cell(0, 1).unwrap();
    assert_eq!(cell.fg, Color::Default);
    assert_eq!(cell.bg, Color::Default);
    assert_eq!(cell.attrs, Attrs::default());
}

#[test]
fn sgr_extended_colours() {
    let mut terminal = Terminal::new(2, 10);
    terminal.feed("\x1b[38;5;196ma\x1b[48;2;1;2;3mb");
    assert_eq!(terminal.cell(0, 0).unwrap().fg, Color::Indexed(196));
    assert_eq!(terminal.cell(0, 0).unwrap().ch, 'a');
    assert_eq!(terminal.cell(0, 1).unwrap().bg, Color::Rgb(1, 2, 3));
    assert_eq!(terminal.cell(0, 1).unwrap().ch, 'b');
}
