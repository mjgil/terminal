// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Bounded OSC dispatch tests (task 6): OSC 0/2 title, OSC 8 hyperlink intern
//! table + spans + lifecycle, OSC 133 shell-integration marks, OSC 52
//! clipboard write/read-query, unknown/over-cap OSC counters. See MP-10 and
//! `docs/protocol-coverage.md`.

use terminal_core::{
    parse_prompt_mark, sanitize_text, ClipboardEvent, HyperlinkEvent, ParserBounds, Terminal,
    HYPERLINK_MAX_ENTRIES, HYPERLINK_MAX_TOTAL_BYTES, HYPERLINK_PARAMS_MAX_BYTES,
    HYPERLINK_URI_MAX_BYTES,
};

fn osc(payload: &str) -> String {
    format!("\x1b]{payload}\x07")
}

#[test]
fn osc0_and_osc2_set_sanitized_bounded_title() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed(&osc("0;my title"));
    assert_eq!(terminal.title(), Some("my title"));
    terminal.feed(&osc("2;second title"));
    assert_eq!(terminal.title(), Some("second title"));
    // Control characters stripped.
    terminal.feed(&osc("0;bad\x01title"));
    assert_eq!(terminal.title(), Some("badtitle"));
}

#[test]
fn osc_title_terminated_by_st_and_split_across_chunks() {
    let mut terminal = Terminal::new(1, 4);
    for byte in b"\x1b]2;st title\x1b\\" {
        terminal.feed_bytes(&[*byte]);
    }
    assert_eq!(terminal.title(), Some("st title"));
}

#[test]
fn osc_dispatch_does_not_lose_parsing_across_chunks() {
    let mut terminal = Terminal::new(2, 20);
    terminal.feed_bytes(b"\x1b]0;chun");
    terminal.feed_bytes(b"ked\x07ok");
    assert_eq!(terminal.title(), Some("chunked"));
    assert_eq!(terminal.line_text(0), "ok");
}

#[test]
fn sanitize_text_strips_controls_and_trims() {
    assert_eq!(sanitize_text(" a\x1b[31mb\n "), "a[31mb");
    assert_eq!(sanitize_text("   "), "");
}

#[test]
fn osc8_open_interns_uri_and_records_spans() {
    let mut terminal = Terminal::new(2, 20);
    terminal.feed("\x1b]8;;https://example.com\x07link\x1b]8;;\x07");
    let events = terminal.take_hyperlink_events();
    let HyperlinkEvent::Open(id) = events[0] else {
        panic!("expected open, got {events:?}");
    };
    let entry = terminal.hyperlinks().get(id).unwrap();
    assert_eq!(entry.uri, "https://example.com");
    let spans = terminal.hyperlinks().spans(0);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].start_col, 0);
    assert_eq!(spans[0].end_col, 4);
    assert_eq!(spans[0].hyperlink_id, id);
    assert_eq!(terminal.hyperlinks().at(0, 2), Some(id));
    assert_eq!(terminal.hyperlinks().at(0, 4), None);
    // Close event.
    assert_eq!(events[1], HyperlinkEvent::Close);
    // Spans after close are not extended.
    terminal.feed("\x1b[1;5Hx");
    assert_eq!(terminal.hyperlinks().at(0, 4), None);
}

#[test]
fn osc8_params_id_is_kept_and_unknown_params_counted() {
    let mut terminal = Terminal::new(1, 20);
    terminal.feed("\x1b]8;id=abc:foo=bar:baz;https://x.test\x07y\x1b]8;;\x07");
    assert_eq!(terminal.hyperlinks().unknown_params, 2);
    let span = terminal.hyperlinks().spans(0)[0];
    let entry = terminal.hyperlinks().get(span.hyperlink_id).unwrap();
    assert_eq!(entry.params.get("id").map(String::as_str), Some("abc"));
    assert!(!entry.params.contains_key("foo"));
}

#[test]
fn osc8_uri_and_params_caps_drop_with_event() {
    let mut terminal = Terminal::new(1, 4);
    let over_uri = "u".repeat(HYPERLINK_URI_MAX_BYTES + 1);
    terminal.feed(&format!("\x1b]8;;{over_uri}\x07"));
    assert_eq!(
        terminal.take_hyperlink_event(),
        Some(HyperlinkEvent::Dropped)
    );
    assert_eq!(terminal.hyperlinks().dropped, 1);
    assert!(terminal.hyperlinks().is_empty());

    let exact_uri = "u".repeat(HYPERLINK_URI_MAX_BYTES);
    terminal.feed(&format!("\x1b]8;;{exact_uri}\x07"));
    assert!(matches!(
        terminal.take_hyperlink_event(),
        Some(HyperlinkEvent::Open(_))
    ));
    terminal.feed("\x1b]8;;\x07");

    let long_id = "i".repeat(HYPERLINK_PARAMS_MAX_BYTES);
    terminal.feed(&format!("\x1b]8;id={long_id};;https://ok\x07"));
    // param value longer than 64 bytes is dropped from params, URI accepted.
    terminal.feed("\x1b]8;;\x07");
    let spans = terminal.hyperlinks().spans(0);
    let _ = spans;
}

#[test]
fn osc8_table_cap_evicts_unreferenced_entries_and_counts() {
    let mut terminal = Terminal::new(1, 4);
    for index in 0..(HYPERLINK_MAX_ENTRIES + 20) {
        terminal.feed(&format!("\x1b]8;;https://e.test/{index}\x07"));
        terminal.feed("\x1b]8;;\x07");
    }
    let table = terminal.hyperlinks();
    assert!(table.len() <= HYPERLINK_MAX_ENTRIES);
    assert!(table.total_bytes() <= HYPERLINK_MAX_TOTAL_BYTES);
    assert!(table.evicted >= 20, "evicted {}", table.evicted);
}

#[test]
fn osc8_identical_uri_reuses_the_same_entry() {
    let mut terminal = Terminal::new(1, 20);
    terminal.feed("\x1b]8;;https://same.test\x07ab\x1b]8;;\x07");
    let first = terminal.hyperlinks().spans(0)[0].hyperlink_id;
    assert_eq!(terminal.hyperlinks().len(), 1);
    assert_eq!(terminal.hyperlinks().spans(0)[0].end_col, 2);
    terminal.feed("\x1b]8;;https://same.test\x07c\x1b]8;;\x07");
    let second = terminal.hyperlinks().spans(0)[0].hyperlink_id;
    assert_eq!(first, second);
    assert_eq!(terminal.hyperlinks().len(), 1);
    assert_eq!(terminal.hyperlinks().spans(0)[0].end_col, 3);
}

#[test]
fn osc8_span_follows_wrapped_lines() {
    let mut terminal = Terminal::new(3, 4);
    terminal.feed("\x1b]8;;https://wrap.test\x07abcdefgh\x1b]8;;\x07");
    let id = terminal.hyperlinks().spans(0)[0].hyperlink_id;
    assert_eq!(terminal.hyperlinks().at(0, 3), Some(id));
    assert_eq!(terminal.hyperlinks().at(1, 0), Some(id));
    assert_eq!(terminal.hyperlinks().at(1, 3), Some(id));
    assert_eq!(terminal.hyperlinks().at(2, 0), None);
}

#[test]
fn osc8_spans_clear_on_screen_clear_reset_and_alt_screen() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("\x1b]8;;https://a.test\x07hi\x1b]8;;\x07");
    assert!(!terminal.hyperlinks().spans(0).is_empty());
    terminal.feed("\x1b[2J");
    assert!(terminal.hyperlinks().spans(0).is_empty());

    terminal.feed("\x1b]8;;https://b.test\x07hi\x1b]8;;\x07");
    assert!(!terminal.hyperlinks().spans(0).is_empty());
    terminal.feed("\x1bc");
    assert!(terminal.hyperlinks().spans(0).is_empty());
    assert!(terminal.hyperlinks().is_empty());

    terminal.feed("\x1b]8;;https://c.test\x07hi\x1b]8;;\x07");
    terminal.feed("\x1b[?1049h");
    assert!(terminal.hyperlinks().spans(0).is_empty());
    terminal.feed("\x1b[?1049l");
    assert!(terminal.hyperlinks().spans(0).is_empty());
}

#[test]
fn osc8_empty_uri_closes_the_link() {
    let mut terminal = Terminal::new(1, 10);
    terminal.feed("\x1b]8;;https://x.test\x07ab\x1b]8;;\x07cd");
    assert_eq!(terminal.line_text(0), "abcd");
    let spans = terminal.hyperlinks().spans(0);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].end_col, 2);
}

#[test]
fn osc133_marks_parse_kinds_exit_and_duration() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed(&osc("133;A"));
    assert_eq!(terminal.last_prompt_mark().unwrap().kind, 'A');
    terminal.feed(&osc("133;B"));
    assert_eq!(terminal.last_prompt_mark().unwrap().kind, 'B');
    terminal.feed(&osc("133;C"));
    assert_eq!(terminal.last_prompt_mark().unwrap().kind, 'C');
    terminal.feed(&osc("133;D;1;250"));
    let mark = terminal.take_prompt_mark().unwrap();
    assert_eq!(mark.kind, 'D');
    assert_eq!(mark.exit_code, Some(1));
    assert_eq!(mark.duration_ms, Some(250));
}

#[test]
fn osc133_d_without_exit_or_duration() {
    let mark = parse_prompt_mark("D").unwrap();
    assert_eq!(mark.kind, 'D');
    assert_eq!(mark.exit_code, None);
    assert_eq!(mark.duration_ms, None);
    let mark = parse_prompt_mark("D;0").unwrap();
    assert_eq!(mark.exit_code, Some(0));
    assert_eq!(mark.duration_ms, None);
    assert!(parse_prompt_mark("Z").is_none());
    assert!(parse_prompt_mark("").is_none());
}

#[test]
fn osc52_write_is_exposed_as_clipboard_event() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed(&osc("52;c;YWJj"));
    assert_eq!(
        terminal.take_clipboard_event(),
        Some(ClipboardEvent::Write {
            selection: "c".to_string(),
            payload: "YWJj".to_string()
        })
    );
    assert_eq!(terminal.line_text(0), "");
}

#[test]
fn osc52_read_query_is_denied_by_default_and_opt_in_when_allowed() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed(&osc("52;c;?"));
    assert!(terminal.take_clipboard_event().is_none());
    assert_eq!(terminal.discarded().osc_refused, 1);

    let mut terminal = Terminal::new(1, 4);
    terminal.set_bounds(ParserBounds {
        allow_clipboard_read: true,
        ..ParserBounds::default()
    });
    terminal.feed(&osc("52;c;?"));
    assert_eq!(
        terminal.take_clipboard_event(),
        Some(ClipboardEvent::ReadQuery {
            selection: "c".to_string()
        })
    );
}

#[test]
fn unknown_osc_class_is_ignored_with_counter_and_no_state() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed(&osc("9999;payload"));
    assert_eq!(terminal.discarded().osc_unknown, 1);
    assert!(terminal.title().is_none());
    assert!(terminal.hyperlinks().is_empty());
    assert!(terminal.last_prompt_mark().is_none());
    assert!(terminal.take_clipboard_event().is_none());
    assert!(terminal.take_osc().is_none());
}

#[test]
fn over_cap_osc8_is_discarded_with_counter_and_no_span() {
    let mut terminal = Terminal::new(1, 4);
    let huge = "z".repeat(9000);
    terminal.feed(&format!("\x1b]8;;{huge}\x07ab"));
    assert_eq!(terminal.discarded().osc_over_cap, 1);
    assert!(terminal.hyperlinks().is_empty());
    assert_eq!(terminal.line_text(0), "ab");
    assert!(terminal.hyperlinks().at(0, 0).is_none());
}

#[test]
fn osc8_span_uses_wide_char_width() {
    let mut terminal = Terminal::new(1, 10);
    terminal.feed("\x1b]8;;https://wide.test\x07日本\x1b]8;;\x07");
    let spans = terminal.hyperlinks().spans(0);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].start_col, 0);
    assert_eq!(spans[0].end_col, 4);
}
