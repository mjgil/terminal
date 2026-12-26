use terminal_core::Terminal;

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
