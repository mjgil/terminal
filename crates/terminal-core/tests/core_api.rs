// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
use terminal_core::{Attrs, Color, Terminal};

#[test]
fn writes_text_and_wraps_at_right_edge() {
    let mut terminal = Terminal::new(3, 4);
    terminal.feed("abcdef");
    assert_eq!(terminal.screen_text(), "abcd\nef");
    assert_eq!(terminal.cursor(), (1, 2));
}

#[test]
fn newline_scrolls_at_bottom() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("one\r\ntwo\r\nthree");
    assert_eq!(terminal.screen_text(), "two\nthree");
    assert_eq!(terminal.cursor(), (1, 5));
}

#[test]
fn carriage_return_and_backspace_edit_the_line() {
    let mut terminal = Terminal::new(2, 10);
    terminal.feed("abc\x08X");
    assert_eq!(terminal.line_text(0), "abX");
    terminal.feed("\rZ");
    assert_eq!(terminal.line_text(0), "ZbX");
}

#[test]
fn tab_moves_to_next_eight_column_stop() {
    let mut terminal = Terminal::new(2, 20);
    terminal.feed("a\tb");
    assert_eq!(terminal.line_text(0), "a       b");
}

#[test]
fn csi_cursor_positioning_and_movement() {
    let mut terminal = Terminal::new(4, 8);
    terminal.feed("\x1b[2;3HX");
    assert_eq!(terminal.cursor(), (1, 3));
    assert_eq!(terminal.line_text(1), "  X");
    terminal.feed("\x1b[2D");
    assert_eq!(terminal.cursor(), (1, 1));
    terminal.feed("\x1b[AY");
    assert_eq!(terminal.cursor(), (0, 2));
    assert_eq!(terminal.line_text(0), " Y");
}

#[test]
fn csi_erase_line_and_display() {
    let mut terminal = Terminal::new(3, 8);
    terminal.feed("hello\r\nworld\r\nagain");
    terminal.feed("\x1b[2;3H\x1b[K");
    assert_eq!(terminal.line_text(1), "wo");
    terminal.feed("\x1b[2J");
    assert_eq!(terminal.screen_text(), "");
}

#[test]
fn osc_sequences_are_ignored_until_terminator() {
    let mut terminal = Terminal::new(2, 16);
    terminal.feed("\x1b]0;window title\x07ok");
    assert_eq!(terminal.line_text(0), "ok");
    terminal.feed("\x1b]9;notify\x1b\\done");
    assert_eq!(terminal.line_text(0), "okdone");
}

#[test]
fn utf8_input_is_decoded_across_feed_calls() {
    let mut terminal = Terminal::new(2, 8);
    let bytes = "naïve".as_bytes();
    terminal.feed_bytes(&bytes[..3]);
    terminal.feed_bytes(&bytes[3..]);
    assert_eq!(terminal.line_text(0), "naïve");
}

#[test]
fn pending_wrap_delays_line_feed_until_next_printable() {
    let mut terminal = Terminal::new(3, 4);
    terminal.feed("abcd");
    assert_eq!(terminal.cursor(), (0, 3));
    terminal.feed("\rX");
    assert_eq!(terminal.line_text(0), "Xbcd");
    terminal.feed("\x1b[1;4HZ");
    assert_eq!(terminal.screen_text(), "XbcZ");
}

#[test]
fn csi_save_and_restore_cursor() {
    let mut terminal = Terminal::new(3, 8);
    terminal.feed("abc\x1b[s\x1b[2;2HX\x1b[uY");
    assert_eq!(terminal.line_text(0), "abcY");
    assert_eq!(terminal.line_text(1), " X");
}

#[test]
fn sgr_attributes_apply_to_written_cells() {
    let mut terminal = Terminal::new(2, 10);
    terminal.feed("\x1b[1;4mB\x1b[22;24mP");
    let bold = terminal.cell(0, 0).unwrap();
    assert_eq!(bold.ch, 'B');
    assert!(bold.attrs.bold);
    assert!(bold.attrs.underline);
    let plain = terminal.cell(0, 1).unwrap();
    assert_eq!(plain.ch, 'P');
    assert_eq!(plain.attrs, Attrs::default());
}

#[test]
fn sgr_colours_and_resets() {
    let mut terminal = Terminal::new(2, 10);
    terminal.feed("\x1b[31;42mR\x1b[39;49mD\x1b[91;104mH");
    let red = terminal.cell(0, 0).unwrap();
    assert_eq!(red.fg, Color::Indexed(1));
    assert_eq!(red.bg, Color::Indexed(2));
    let default = terminal.cell(0, 1).unwrap();
    assert_eq!(default.fg, Color::Default);
    assert_eq!(default.bg, Color::Default);
    let bright = terminal.cell(0, 2).unwrap();
    assert_eq!(bright.fg, Color::Indexed(9));
    assert_eq!(bright.bg, Color::Indexed(12));
    assert_eq!(terminal.pen_fg(), Color::Indexed(9));
}

#[test]
fn csi_insert_and_delete_characters() {
    let mut terminal = Terminal::new(2, 10);
    terminal.feed("abcdef\x1b[1;3H\x1b[2@XY");
    assert_eq!(terminal.line_text(0), "abXYcdef");
    // DCH shifts the remainder of the row left; the deleted cells are gone.
    terminal.feed("\x1b[1;3H\x1b[2P");
    assert_eq!(terminal.line_text(0), "abcdef");
    terminal.feed("\x1b[1;2H\x1b[2X");
    assert_eq!(terminal.line_text(0), "a  def");
}

#[test]
fn csi_insert_and_delete_lines_scroll_the_screen() {
    let mut terminal = Terminal::new(3, 6);
    terminal.feed("one\r\ntwo\r\nthree");
    terminal.feed("\x1b[2;1H\x1b[1L");
    assert_eq!(terminal.screen_text(), "one\n\ntwo");
    assert_eq!(terminal.cursor(), (1, 0));
    terminal.feed("\x1b[2;1H\x1b[1M");
    assert_eq!(terminal.screen_text(), "one\ntwo");
    terminal.feed("\x1b[3;1H\x1b[1M");
    assert_eq!(terminal.screen_text(), "one\ntwo");
}

#[test]
fn csi_scroll_up_and_down() {
    let mut terminal = Terminal::new(3, 6);
    terminal.feed("a\r\nb\r\nc");
    terminal.feed("\x1b[1S");
    assert_eq!(terminal.screen_text(), "b\nc");
    terminal.feed("\x1b[1T");
    assert_eq!(terminal.screen_text(), "\nb\nc");
    // The cursor never moved during SU/SD.
    assert_eq!(terminal.cursor(), (2, 1));
}

#[test]
fn csi_vertical_absolute_and_relative_moves() {
    let mut terminal = Terminal::new(4, 8);
    terminal.feed("\x1b[3d\x1b[2e");
    assert_eq!(terminal.cursor(), (3, 0));
    terminal.feed("\x1b[2a");
    assert_eq!(terminal.cursor(), (3, 2));
    terminal.feed("\x1b[4`\x1b[3G");
    assert_eq!(terminal.cursor(), (3, 2));
}

#[test]
fn erase_chars_keeps_the_rest_of_the_line() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("abcdef");
    terminal.feed("\x1b[1;3H\x1b[2X");
    assert_eq!(terminal.line_text(0), "ab  ef");
}

#[test]
fn private_modes_and_device_status_are_ignored() {
    let mut terminal = Terminal::new(2, 10);
    terminal.feed("\x1b[?25l\x1b[?1049hHi\x1b[?25h\x1b[6n");
    assert_eq!(terminal.screen_text(), "Hi");
    assert_eq!(terminal.cursor(), (0, 2));
}

#[test]
fn decsc_decrc_restores_cursor_and_pen() {
    let mut terminal = Terminal::new(3, 10);
    terminal.feed("\x1b[31m\x1b7\x1b[2;2H\x1b[32mX\x1b8Y");
    let restored = terminal.cell(0, 0).unwrap();
    assert_eq!(restored.ch, 'Y');
    assert_eq!(restored.fg, Color::Indexed(1));
    assert_eq!(terminal.cell(1, 1).unwrap().ch, 'X');
    assert_eq!(terminal.cell(1, 1).unwrap().fg, Color::Indexed(2));
    assert_eq!(terminal.cursor(), (0, 1));
}
