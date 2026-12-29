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
fn resize_updates_the_default_scroll_region() {
    // The desktop app starts a pane at 24x80 and resizes it to the real pane
    // size on its first frame. A stale scroll bottom leaves the new rows
    // outside the scroll region: the screen only uses the old 24 rows and
    // earlier content scrolls off while the lower rows stay blank.
    let mut terminal = Terminal::new(4, 10);
    terminal.resize(6, 10);
    assert_eq!(terminal.scroll_region(), (0, 5));
    for row in 0..8 {
        terminal.feed(&format!("row{row}"));
        if row < 7 {
            terminal.feed("\r\n");
        }
    }
    let screen = terminal.screen_text();
    assert!(screen.contains("row7"), "last line is visible: {screen:?}");
    assert!(
        screen.contains("row2"),
        "full new height is used: {screen:?}"
    );
}

#[test]
fn shrinking_updates_the_default_scroll_region() {
    let mut terminal = Terminal::new(6, 10);
    terminal.resize(4, 10);
    assert_eq!(terminal.scroll_region(), (0, 3));
    for row in 0..7 {
        terminal.feed(&format!("s{row}\r\n"));
    }
    let screen = terminal.screen_text();
    assert!(screen.contains("s6"), "last line is visible: {screen:?}");
    assert_eq!(
        terminal.cursor().0,
        3,
        "cursor stays inside the shrunk grid"
    );
}

#[test]
fn resize_keeps_a_custom_scroll_region_inside_the_new_grid() {
    let mut terminal = Terminal::new(8, 10);
    terminal.feed("\x1b[2;6r");
    assert_eq!(terminal.scroll_region(), (1, 5));
    terminal.resize(5, 10);
    assert_eq!(terminal.scroll_region(), (1, 4));
    // A region that no longer fits at all falls back to the full screen.
    terminal.resize(2, 10);
    assert_eq!(terminal.scroll_region(), (0, 1));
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
