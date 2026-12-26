// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Compact scrollback ring tests (task 7, B3 representation): byte
//! accounting formula, 2 MiB byte cap tripping before the line cap, oversized
//! line handling, eviction order, viewport preservation, drop freeing the
//! ring, `Cell` size assertion and completed-line events.

use terminal_core::{
    Attrs, Cell, Color, ScrollbackEvent, ScrollbackLimits, ScrollbackLine, ScrollbackRing,
    StyleRun, Terminal, LINE_OVERHEAD, SCROLLBACK_MAX_BYTES, SCROLLBACK_MAX_LINES, STYLE_RUN_BYTES,
};

fn line(text: &str, styled_runs: usize) -> ScrollbackLine {
    let runs = (0..styled_runs)
        .map(|_| StyleRun {
            len: 1,
            fg: Color::Default,
            bg: Color::Default,
            attrs: Attrs::default(),
        })
        .collect::<Vec<_>>();
    ScrollbackLine {
        text: text.to_string(),
        runs,
        width: text.chars().count() as u16,
        wrapped: false,
    }
}

#[test]
fn cell_size_is_documented_and_bounded() {
    // The viewport grid stays a dense Cell grid; the size is asserted so a
    // future field addition cannot silently grow per-cell memory.
    let size = std::mem::size_of::<Cell>();
    assert!(size <= 32, "Cell grew to {size} bytes");
}

#[test]
fn encoded_byte_accounting_matches_the_formula() {
    let sample = line("hello", 2);
    let expected = sample.text.len() + STYLE_RUN_BYTES * sample.runs.len() + LINE_OVERHEAD;
    assert_eq!(sample.encoded_bytes(), expected);
}

#[test]
fn defaults_match_the_b3_budget() {
    let limits = ScrollbackLimits::default();
    assert_eq!(limits.max_lines, SCROLLBACK_MAX_LINES);
    assert_eq!(limits.max_bytes, 2 * 1024 * 1024);
    assert_eq!(limits.max_bytes, SCROLLBACK_MAX_BYTES);
}

#[test]
fn byte_cap_trips_before_an_unbounded_line_count() {
    let mut ring = ScrollbackRing::new(ScrollbackLimits::default());
    // A realistically styled 80-column line (a few colour runs) costs ~240 B,
    // so 2 MiB trips well before the 5000-line ceiling.
    let text = "x".repeat(80);
    // Heavily styled 80-column line (30 runs):
    // 80 + 30*20 + 72 = 752 B/line -> 2 MiB holds ~2.7k lines, so the byte
    // cap binds before the 5000-line ceiling and memory stays under 2 MiB.
    for _ in 0..(SCROLLBACK_MAX_LINES + 200) {
        ring.push(line(&text, 30));
    }
    assert!(
        ring.len() < SCROLLBACK_MAX_LINES,
        "2 MiB cap must trip before the 5000-line ceiling (got {})",
        ring.len()
    );
    assert!(ring.retained_bytes() <= SCROLLBACK_MAX_BYTES);
    assert!(ring.retained_bytes() <= SCROLLBACK_MAX_BYTES);
    // Push more: the retained byte total never exceeds the cap and lines evict.
    let before = ring.len();
    for _ in 0..10 {
        ring.push(line(&text, 30));
    }
    assert_eq!(ring.len(), before);
    assert!(ring.retained_bytes() <= SCROLLBACK_MAX_BYTES);
    assert!(ring.evicted_lines >= 10);
}

#[test]
fn line_cap_evicts_oldest_first() {
    let mut ring = ScrollbackRing::new(ScrollbackLimits {
        max_lines: 3,
        max_bytes: 1024 * 1024,
    });
    for index in 0..5 {
        ring.push(line(&format!("line{index}"), 1));
    }
    assert_eq!(ring.len(), 3);
    let texts: Vec<&str> = ring.lines().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, vec!["line2", "line3", "line4"]);
    assert_eq!(ring.evicted_lines, 2);
}

#[test]
fn oversized_single_line_is_dropped_and_counted() {
    let mut ring = ScrollbackRing::new(ScrollbackLimits {
        max_lines: 10,
        max_bytes: 128,
    });
    let huge = line(&"y".repeat(200), 1);
    ring.push(huge);
    assert!(ring.is_empty());
    assert_eq!(ring.retained_bytes(), 0);
    assert_eq!(ring.oversized_dropped, 1);
    // A small line still fits afterwards.
    ring.push(line("ok", 1));
    assert_eq!(ring.len(), 1);
}

#[test]
fn viewport_offset_is_clamped_when_lines_are_evicted() {
    let mut ring = ScrollbackRing::new(ScrollbackLimits {
        max_lines: 4,
        max_bytes: 1024 * 1024,
    });
    for index in 0..4 {
        ring.push(line(&format!("l{index}"), 1));
    }
    ring.set_offset(1);
    assert_eq!(ring.offset(), 1);
    let visible = ring.viewport(2);
    assert_eq!(visible.len(), 2);
    assert_eq!(visible[1].text, "l2");
    // Evicting lines clamps the offset so the viewport stays valid.
    ring.push(line("l4", 1));
    assert!(ring.offset() <= ring.len());
    let visible = ring.viewport(2);
    assert_eq!(visible.last().unwrap().text, "l3");
}

#[test]
fn viewport_zero_offset_shows_the_tail() {
    let mut ring = ScrollbackRing::new(ScrollbackLimits::default());
    for index in 0..5 {
        ring.push(line(&format!("l{index}"), 1));
    }
    let tail = ring.viewport(2);
    assert_eq!(tail.len(), 2);
    assert_eq!(tail[0].text, "l3");
    assert_eq!(tail[1].text, "l4");
    ring.set_offset(1);
    let scrolled = ring.viewport(2);
    assert_eq!(scrolled[0].text, "l2");
    assert_eq!(scrolled[1].text, "l3");
}

#[test]
fn clear_frees_the_ring_and_resets_the_byte_counter() {
    let mut ring = ScrollbackRing::new(ScrollbackLimits::default());
    for index in 0..10 {
        ring.push(line(&format!("l{index}"), 1));
    }
    assert!(ring.retained_bytes() > 0);
    ring.clear();
    assert!(ring.is_empty());
    assert_eq!(ring.retained_bytes(), 0);
    assert_eq!(ring.offset(), 0);
}

#[test]
fn resize_keeps_lines_and_clamps_offset() {
    let mut ring = ScrollbackRing::new(ScrollbackLimits::default());
    for index in 0..3 {
        ring.push(line(&format!("l{index}"), 1));
    }
    ring.set_offset(3);
    ring.resize(10, 40);
    assert_eq!(ring.len(), 3);
    assert_eq!(ring.offset(), 3);
}

#[test]
fn terminal_scroll_captures_completed_lines_and_events() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("one\r\ntwo\r\nthree\r\nfour\r\nfive");
    // Screen height 2: "one" and "two" scrolled off.
    let events: Vec<ScrollbackEvent> = terminal.take_scrollback_events();
    let texts: Vec<String> = events
        .into_iter()
        .map(|ScrollbackEvent::CompletedLine(l)| l.text)
        .collect();
    assert_eq!(
        texts,
        vec!["one".to_string(), "two".to_string(), "three".to_string()]
    );
    assert_eq!(terminal.scrollback().len(), 3);
    assert!(terminal.scrollback().retained_bytes() > 0);
    assert!(terminal.take_scrollback_events().is_empty());
}

#[test]
fn captured_line_preserves_text_and_style_runs() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("\x1b[31mred\x1b[0m text\r\nnext\r\nagain");
    let events = terminal.take_scrollback_events();
    let ScrollbackEvent::CompletedLine(line) = &events[0];
    assert_eq!(line.text, "red text");
    assert_eq!(line.runs.len(), 2);
    assert_eq!(line.runs[0].fg, Color::Indexed(1));
    assert_eq!(line.runs[0].len, 3);
    assert_eq!(line.runs[1].fg, Color::Default);
}

#[test]
fn captured_wide_line_skips_continuation_cells() {
    let mut terminal = Terminal::new(2, 8);
    terminal.feed("日本\r\nnext\r\nagain");
    let events = terminal.take_scrollback_events();
    let ScrollbackEvent::CompletedLine(line) = &events[0];
    assert_eq!(line.text, "日本");
    // Width counts visual cells including the wide characters' trailing cell.
    assert_eq!(line.width, 6);
}

#[test]
fn terminal_scrollback_limits_are_configurable_and_respected() {
    let mut terminal = Terminal::new(2, 8);
    terminal.set_scrollback_limits(ScrollbackLimits {
        max_lines: 2,
        max_bytes: 1024 * 1024,
    });
    terminal.feed("a\r\nb\r\nc\r\nd\r\ne\r\nf");
    assert_eq!(terminal.scrollback().len(), 2);
    let tail: Vec<String> = terminal
        .scrollback()
        .lines()
        .map(|l| l.text.clone())
        .collect();
    assert_eq!(tail, vec!["c".to_string(), "d".to_string()]);
    let _ = terminal.take_scrollback_events();
}
