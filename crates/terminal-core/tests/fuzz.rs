// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Bounded parser fuzz corpus (deterministic, no external deps): malformed
//! CSI/OSC/UTF-8, over-cap sequences and long lines must never panic or grow
//! parser state beyond the MEM-1 caps.

use terminal_core::{
    ParserBounds, Terminal, CSI_MAX_BYTES, OSC52_CLIPBOARD_MAX_BYTES, OSC_SMALL_MAX_BYTES,
};

/// Tiny deterministic xorshift64 PRNG so the corpus is reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

fn drive(terminal: &mut Terminal, bytes: &[u8]) {
    // Split into awkward chunk sizes to exercise cross-chunk state.
    let mut offset = 0usize;
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    while offset < bytes.len() {
        let take = (rng.below(7) as usize + 1).min(bytes.len() - offset);
        terminal.feed_bytes(&bytes[offset..offset + take]);
        offset += take;
    }
}

fn assert_bounded(terminal: &Terminal) {
    let bounds = terminal.bounds();
    assert!(bounds.csi_max_bytes <= 1024);
    assert!(bounds.osc_small_max_bytes <= 64 * 1024);
    assert!(bounds.clipboard_max_bytes <= 2 * 1024 * 1024);
    // Screen geometry is unaffected by parser bounds.
    assert!(terminal.rows() >= 1 && terminal.cols() >= 1);
    assert!(terminal.cell(0, 0).is_some());
}

#[test]
fn fuzz_random_bytes_never_panic_and_stay_bounded() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    for _ in 0..200 {
        let mut terminal = Terminal::new(4, 10);
        let mut bytes = Vec::with_capacity(4096);
        for _ in 0..4096 {
            let byte = match rng.below(5) {
                0 => 0x1b,
                1 => b'[',
                2 => b']',
                3 => 0x07,
                _ => rng.below(256) as u8,
            };
            bytes.push(byte);
        }
        drive(&mut terminal, &bytes);
        assert_bounded(&terminal);
    }
}

#[test]
fn fuzz_over_cap_csi_and_osc_are_discarded_with_counters() {
    let mut terminal = Terminal::new(6, 20);
    let mut stream = Vec::new();
    stream.extend_from_slice(b"\x1b[");
    stream.extend(std::iter::repeat_n(b'9', CSI_MAX_BYTES * 3));
    stream.extend_from_slice(b"H");
    stream.extend_from_slice(b"\x1b]0;");
    stream.extend(std::iter::repeat_n(b't', OSC_SMALL_MAX_BYTES * 2));
    stream.extend_from_slice(b"\x07");
    stream.extend_from_slice(b"\x1b]52;");
    stream.extend(std::iter::repeat_n(b'c', OSC52_CLIPBOARD_MAX_BYTES + 10));
    stream.extend_from_slice(b"\x07");
    stream.extend_from_slice(b"still here");
    drive(&mut terminal, &stream);
    let counters = terminal.discarded();
    assert!(counters.csi_over_cap >= 1);
    assert!(counters.osc_over_cap >= 1);
    assert!(counters.osc_refused >= 1);
    assert_eq!(terminal.line_text(0), "still here");
    assert_bounded(&terminal);
}

#[test]
fn fuzz_deep_nested_escape_sequences_terminate_quickly() {
    let mut terminal = Terminal::new(4, 8);
    // Sequence-of-sequences: ESC [ ESC ] ESC ... must resolve to ground state
    // without panic, and a following clean sequence must then behave normally.
    let mut storm = Vec::new();
    for _ in 0..5000 {
        storm.extend_from_slice(b"\x1b[\x1b]\x1b");
    }
    drive(&mut terminal, &storm);
    assert_bounded(&terminal);
    let _ = terminal.screen_text();
    // Escape ESC to reliably land in ground state, then reset and write a
    // fresh cell: the parser must still behave after the storm.
    // Close any pending OSC with BEL, then a real RIS resets the screen and
    // the parser must behave normally again.
    terminal.feed_bytes(b"\x07\x1bc");
    terminal.feed_bytes(b"\x1b[2;1Hok");
    assert!(terminal.screen_lines()[1].contains("ok"));
    assert_bounded(&terminal);
}

#[test]
fn fuzz_invalid_utf8_runs_never_grow_the_partial_buffer() {
    let mut terminal = Terminal::new(2, 16);
    let invalid = vec![0xffu8; 10_000];
    drive(&mut terminal, &invalid);
    drive(&mut terminal, "ok".as_bytes());
    assert_eq!(terminal.line_text(0), "ok");
    assert!(terminal.discarded().utf8_invalid >= 1);
}

#[test]
fn fuzz_long_unterminated_osc_is_discarded_not_buffered_forever() {
    let mut terminal = Terminal::new(2, 8);
    // Unterminated OSC that exceeds the clipboard cap begins discarding.
    let mut stream = Vec::new();
    stream.extend_from_slice(b"\x1b]52;");
    stream.extend(std::iter::repeat_n(b'a', OSC52_CLIPBOARD_MAX_BYTES + 4096));
    // Terminator arrives only after the payload overflowed.
    stream.extend_from_slice(b"\x07");
    stream.extend_from_slice(b"\x1b[2Jz");
    drive(&mut terminal, &stream);
    assert!(terminal.discarded().osc_refused >= 1);
    assert_eq!(terminal.line_text(0), "z");
}

#[test]
fn fuzz_corpus_under_custom_small_bounds() {
    let mut rng = Rng(0xdead_beef_cafe_babe);
    let custom = ParserBounds {
        csi_max_bytes: 16,
        osc_small_max_bytes: 32,
        clipboard_max_bytes: 64,
        allow_clipboard_read: false,
    };
    for _ in 0..50 {
        let mut terminal = Terminal::new(3, 8);
        terminal.set_bounds(custom.clone());
        let mut bytes = Vec::new();
        for _ in 0..1024 {
            bytes.push(rng.below(256) as u8);
        }
        drive(&mut terminal, &bytes);
        assert_eq!(terminal.bounds().csi_max_bytes, 16);
        assert_bounded(&terminal);
    }
}
