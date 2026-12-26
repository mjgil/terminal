// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! MEM-1 per-class OSC caps: small (0/2/8/133) ≤ 8 KiB, OSC 52 clipboard write
//! ≤ `clipboard_max_bytes` (default 1 MiB) with refusal beyond, OSC 52 read
//! denied by default, and unknown OSC classes ignored with counters.

use terminal_core::{OscPayload, ParserBounds, Terminal, OSC52_CLIPBOARD_MAX_BYTES};

fn payload(text: &str) -> String {
    format!("\x1b]{text}\x07")
}

#[test]
fn title_osc_is_accepted_and_exposed_as_payload() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed(&payload("0;my title"));
    let osc = terminal.take_osc().expect("title payload");
    assert_eq!(osc.selector, Some(0));
    assert_eq!(osc.body, "my title");
    assert!(!osc.terminated_by_st);
    assert!(terminal.take_osc().is_none());
    assert_eq!(terminal.discarded().osc_accepted, 1);
}

#[test]
fn osc_st_terminator_is_recognized() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed("\x1b]2;st title\x1b\\");
    let osc = terminal.take_osc().expect("title payload");
    assert_eq!(osc.selector, Some(2));
    assert_eq!(osc.body, "st title");
    assert!(osc.terminated_by_st);
}

#[test]
fn osc_works_across_chunk_boundaries() {
    let mut terminal = Terminal::new(1, 4);
    for byte in b"\x1b]0;chunked\x07" {
        terminal.feed_bytes(&[*byte]);
    }
    let osc = terminal.take_osc().expect("chunked title");
    assert_eq!(osc.selector, Some(0));
    assert_eq!(osc.body, "chunked");
}

#[test]
fn small_osc_at_exact_and_one_over_cap() {
    let mut terminal = Terminal::new(1, 4);
    // selector "0;" + body: total raw length up to 8 KiB accepted.
    let exact_body = "a".repeat(8192 - 2);
    terminal.feed(&payload(&format!("0;{exact_body}")));
    let osc = terminal.take_osc().expect("at-cap body");
    assert_eq!(osc.body.len(), 8192 - 2);
    assert_eq!(terminal.discarded().osc_over_cap, 0);

    let over_body = "a".repeat(8192 - 1);
    terminal.feed(&payload(&format!("0;{over_body}")));
    assert!(terminal.take_osc().is_none());
    assert_eq!(terminal.discarded().osc_over_cap, 1);
}

#[test]
fn osc8_and_osc133_are_small_class_capped() {
    for selector in ["8", "133"] {
        let mut terminal = Terminal::new(1, 4);
        let ok_body = "b".repeat(8192 - selector.len() - 1);
        terminal.feed(&payload(&format!("{selector};{ok_body}")));
        assert!(terminal.take_osc().is_some(), "selector {selector} at cap");

        let over_body = "b".repeat(8192);
        terminal.feed(&payload(&format!("{selector};{over_body}")));
        assert!(
            terminal.take_osc().is_none(),
            "selector {selector} over cap"
        );
        assert_eq!(terminal.discarded().osc_over_cap, 1);
    }
}

#[test]
fn osc52_write_accepts_exactly_one_mib_and_refuses_one_more_byte() {
    let mut terminal = Terminal::new(1, 4);
    let exact = "c".repeat(OSC52_CLIPBOARD_MAX_BYTES - 3); // "52;" prefix
    terminal.feed(&payload(&format!("52;{exact}")));
    let osc = terminal.take_osc().expect("1 MiB write accepted");
    assert_eq!(osc.selector, Some(52));
    assert_eq!(osc.body.len(), OSC52_CLIPBOARD_MAX_BYTES - 3);
    assert_eq!(terminal.discarded().osc_refused, 0);

    let one_over = "c".repeat(OSC52_CLIPBOARD_MAX_BYTES - 2);
    terminal.feed(&payload(&format!("52;{one_over}")));
    assert!(terminal.take_osc().is_none(), "1 MiB + 1 rejected");
    assert_eq!(terminal.discarded().osc_refused, 1);
}

#[test]
fn osc52_read_is_denied_by_default_and_never_answered() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed(&payload("52;c;?"));
    assert!(terminal.take_osc().is_none());
    assert_eq!(terminal.discarded().osc_refused, 1);
    // Denied read must not emit anything onto the screen.
    assert_eq!(terminal.screen_text(), "");
}

#[test]
fn osc52_read_can_be_opted_in_by_configuration() {
    let mut terminal = Terminal::new(1, 4);
    terminal.set_bounds(ParserBounds {
        allow_clipboard_read: true,
        ..ParserBounds::default()
    });
    terminal.feed(&payload("52;c;?"));
    let osc = terminal.take_osc().expect("opt-in read query marker");
    assert_eq!(osc.selector, Some(52));
    assert_eq!(osc.body, "c;?");
}

#[test]
fn osc52_custom_clipboard_cap_is_honored() {
    let mut terminal = Terminal::new(1, 4);
    terminal.set_bounds(ParserBounds {
        clipboard_max_bytes: 32,
        ..ParserBounds::default()
    });
    terminal.feed(&payload(&format!("52;{}", "d".repeat(32))));
    assert_eq!(terminal.take_osc().expect("at custom cap").body.len(), 32);
    terminal.feed(&payload(&format!("52;{}", "d".repeat(33))));
    assert!(terminal.take_osc().is_none());
    assert_eq!(terminal.discarded().osc_refused, 1);
}

#[test]
fn unknown_osc_class_is_ignored_with_counter() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed(&payload("9999;whatever"));
    assert!(terminal.take_osc().is_none());
    assert_eq!(terminal.discarded().osc_unknown, 1);
    terminal.feed("ok");
    assert_eq!(terminal.line_text(0), "ok");
}

#[test]
fn over_cap_osc_does_not_leak_into_the_screen() {
    let mut terminal = Terminal::new(2, 4);
    let huge = "z".repeat(20_000);
    terminal.feed(&format!("pre\x1b]0;{huge}\x07post"));
    assert_eq!(terminal.line_text(0), "prep");
    assert_eq!(terminal.line_text(1), "ost");
}

#[test]
fn osc_payload_parser_splits_selector_and_body() {
    let parsed = OscPayload::parse("133;D;0");
    assert_eq!(parsed.selector, Some(133));
    assert_eq!(parsed.body, "D;0");
    let no_body = OscPayload::parse("4");
    assert_eq!(no_body.selector, Some(4));
    assert_eq!(no_body.body, "");
    let non_numeric = OscPayload::parse("hello;world");
    assert_eq!(non_numeric.selector, None);
    assert_eq!(non_numeric.body, "world");
}

#[test]
fn superseded_osc_payloads_are_counted() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed(&payload("0;first"));
    terminal.feed(&payload("0;second"));
    assert_eq!(terminal.osc_superseded(), 1);
    assert_eq!(terminal.take_osc().unwrap().body, "second");
}
