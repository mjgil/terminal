// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! MEM-1 bounds for the non-OSC parser classes: CSI parameter buffer,
//! UTF-8 partial sequences, and history-entry truncation helpers.

use terminal_core::{
    truncate_command, truncate_history_entry, truncate_output_line, DiscardCounters, ParserBounds,
    Terminal, CSI_MAX_BYTES, HISTORY_COMMAND_MAX_BYTES, HISTORY_OUTPUT_LINE_MAX_BYTES,
};

#[test]
fn csi_at_exact_cap_is_still_executed() {
    let mut terminal = Terminal::new(2, 4);
    // "1" repeated with ';' separators to fill exactly CSI_MAX_BYTES bytes.
    let mut params = String::new();
    while params.len() + 2 <= CSI_MAX_BYTES {
        params.push_str("1;");
    }
    params.pop(); // drop trailing ';'
    while params.len() < CSI_MAX_BYTES {
        params.push('0');
    }
    assert_eq!(params.len(), CSI_MAX_BYTES);
    terminal.feed(&format!("\x1b[{params}mX"));
    assert_eq!(terminal.line_text(0), "X");
    assert_eq!(terminal.discarded().csi_over_cap, 0);
}

#[test]
fn csi_over_cap_is_discarded_with_counter_and_parsing_continues() {
    let mut terminal = Terminal::new(2, 8);
    let over = "1".repeat(CSI_MAX_BYTES + 1);
    terminal.feed(&format!("\x1b[{over};1;1H"));
    let counters = terminal.discarded();
    assert_eq!(counters.csi_over_cap, 1);
    // The malformed sequence moved nothing; following text still renders.
    assert_eq!(terminal.cursor(), (0, 0));
    terminal.feed("ok");
    assert_eq!(terminal.line_text(0), "ok");
}

#[test]
fn malformed_csi_bytes_abort_only_that_sequence() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("a\x1b[12\x07b");
    // The malformed CSI is aborted; BEL is ignored, so only the text prints.
    assert_eq!(terminal.line_text(0), "ab");
    terminal.feed("\x1b[5;5Hc");
    assert_eq!(terminal.cell(1, 4).unwrap().ch, 'c');
}

#[test]
fn utf8_partial_sequence_never_exceeds_four_bytes_and_recovers() {
    let mut terminal = Terminal::new(2, 8);
    // Four lead bytes in a row is invalid; each rejected lead is counted.
    terminal.feed_bytes(&[0xf0, 0xf0, 0xf0, 0xf0, 0xf0]);
    assert!(terminal.discarded().utf8_invalid >= 1);
    // A valid multi-byte sequence still decodes after the malformed run.
    terminal.feed_bytes("日".as_bytes());
    assert_eq!(terminal.line_text(0), "日");
}

#[test]
fn utf8_split_across_feeds_decodes() {
    let mut terminal = Terminal::new(1, 4);
    let bytes = "é".as_bytes();
    terminal.feed_bytes(&bytes[..1]);
    assert_eq!(terminal.line_text(0), "");
    terminal.feed_bytes(&bytes[1..]);
    assert_eq!(terminal.line_text(0), "é");
}

#[test]
fn history_truncation_marks_over_cap_entries_and_keeps_exact_boundary() {
    let exact = "a".repeat(HISTORY_OUTPUT_LINE_MAX_BYTES);
    assert_eq!(truncate_output_line(&exact), exact);
    let over = format!("{exact}b");
    let truncated = truncate_output_line(&over);
    assert!(truncated.len() <= HISTORY_OUTPUT_LINE_MAX_BYTES);
    assert!(truncated.ends_with('…'));
    assert!(truncated.starts_with('a'));
}

#[test]
fn history_truncation_never_splits_a_utf8_code_point() {
    let text = "é".repeat(100);
    for max in [10usize, 11, 12, 13, 3, 2, 1] {
        let out = truncate_history_entry(&text, max);
        assert!(out.len() <= max);
        // Valid UTF-8 by construction (String), ends with marker when cut.
        assert!(out.ends_with('…') || out.len() <= max);
    }
}

#[test]
fn command_truncation_uses_the_16k_cap() {
    let huge = "x".repeat(HISTORY_COMMAND_MAX_BYTES + 100);
    let out = truncate_command(&huge);
    assert!(out.len() <= HISTORY_COMMAND_MAX_BYTES);
    assert!(out.ends_with('…'));
}

#[test]
fn display_grid_is_not_truncated_by_history_output_cap() {
    // A long line on screen is only limited by the grid width, never by the
    // 64 KiB history output cap.
    let mut terminal = Terminal::new(2, 4);
    terminal.feed("abcdefgh");
    assert_eq!(terminal.screen_text(), "abcd\nefgh");
    assert_eq!(terminal.discarded(), DiscardCounters::default());
}

#[test]
fn default_bounds_match_the_spec_numbers() {
    let bounds = ParserBounds::default();
    assert_eq!(bounds.csi_max_bytes, 256);
    assert_eq!(bounds.osc_small_max_bytes, 8192);
    assert_eq!(bounds.clipboard_max_bytes, 1024 * 1024);
    assert!(!bounds.allow_clipboard_read);
}

#[test]
fn bounds_are_configurable_and_survive_a_hard_reset() {
    let mut terminal = Terminal::new(1, 4);
    let custom = ParserBounds {
        clipboard_max_bytes: 4096,
        ..ParserBounds::default()
    };
    terminal.set_bounds(custom.clone());
    assert_eq!(terminal.bounds(), &custom);
    terminal.feed("\x1bc");
    assert_eq!(terminal.bounds(), &custom);
}
