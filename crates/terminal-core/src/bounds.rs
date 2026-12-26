// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Per-protocol input bounds for the VT parser (MEM-1 of
//! `docs/spec-memory-budget.md`).
//!
//! Every attacker-controlled buffer in the parser has an explicit cap so a
//! malformed stream can never grow memory without bound. Over-cap input is
//! discarded with a counter and parsing continues at the next sequence.

/// Maximum CSI parameter/prefix buffer size in bytes (MEM-1).
pub const CSI_MAX_BYTES: usize = 256;

/// Maximum UTF-8 partial sequence buffer size in bytes (MEM-1).
pub const UTF8_MAX_BYTES: usize = 4;

/// Cap for small OSC classes: title (OSC 0/2), hyperlink (OSC 8),
/// shell-integration (OSC 133) and colour queries (MEM-1).
pub const OSC_SMALL_MAX_BYTES: usize = 8 * 1024;

/// Default cap for an OSC 52 clipboard **write** payload (MEM-1).
pub const OSC52_CLIPBOARD_MAX_BYTES: usize = 1024 * 1024;

/// Cap applied to an OSC whose class is not known/small: payloads above this
/// are discarded with a counter instead of being buffered.
pub const OSC_UNKNOWN_MAX_BYTES: usize = OSC_SMALL_MAX_BYTES;

/// Maximum history command line entry in bytes (HIST-1, MEM-1). Only history
/// entries are truncated; the displayed grid is never truncated by this cap.
pub const HISTORY_COMMAND_MAX_BYTES: usize = 16 * 1024;

/// Maximum history output-line entry in bytes (MEM-1). Applies to history
/// entries only; display grid/scrollback are never truncated by this cap.
pub const HISTORY_OUTPUT_LINE_MAX_BYTES: usize = 64 * 1024;

/// Caps and opt-in clipboard limit applied by the parser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParserBounds {
    /// CSI parameter buffer cap in bytes.
    pub csi_max_bytes: usize,
    /// Small OSC class cap in bytes.
    pub osc_small_max_bytes: usize,
    /// OSC 52 clipboard write cap in bytes.
    pub clipboard_max_bytes: usize,
    /// Whether OSC 52 read (query) payloads may be surfaced to the app.
    /// Denied by default (MP-9/MEM-1); the parser never answers a query.
    pub allow_clipboard_read: bool,
}

impl Default for ParserBounds {
    fn default() -> Self {
        Self {
            csi_max_bytes: CSI_MAX_BYTES,
            osc_small_max_bytes: OSC_SMALL_MAX_BYTES,
            clipboard_max_bytes: OSC52_CLIPBOARD_MAX_BYTES,
            allow_clipboard_read: false,
        }
    }
}

impl ParserBounds {
    /// Hard cap for the OSC buffer given the numeric OSC command selector.
    /// `None` means the sequence is always discarded (unknown class above the
    /// small cap).
    pub fn osc_cap(&self, selector: Option<u32>) -> usize {
        match selector {
            Some(52) => self.clipboard_max_bytes,
            Some(0) | Some(2) | Some(8) | Some(133) | Some(4) | Some(10) | Some(11) | Some(12)
            | Some(104) | Some(110) | Some(111) | Some(112) => self.osc_small_max_bytes,
            _ => OSC_UNKNOWN_MAX_BYTES.min(self.osc_small_max_bytes),
        }
    }
}

/// Counters for input the parser discarded because it exceeded a bound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiscardCounters {
    /// CSI sequences whose parameter buffer exceeded `csi_max_bytes`.
    pub csi_over_cap: u64,
    /// OSC payloads that exceeded their per-class cap.
    pub osc_over_cap: u64,
    /// OSC payloads whose class cap refused the content (e.g. OSC 52 read
    /// while denied, or OSC 52 write above `clipboard_max_bytes`).
    pub osc_refused: u64,
    /// OSC sequences with an unknown/unsupported class (ignored).
    pub osc_unknown: u64,
    /// Malformed UTF-8 partial sequences discarded.
    pub utf8_invalid: u64,
    /// Completed OSC payloads accepted by the parser (bounded).
    pub osc_accepted: u64,
}

/// An OSC sequence that fit inside its class cap and reached its terminator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OscPayload {
    /// Numeric command selector parsed from the leading decimal digits, or
    /// `None` when the payload had no numeric selector.
    pub selector: Option<u32>,
    /// Raw payload after the selector and its `;` separator (lossy UTF-8).
    pub body: String,
    /// Whether the sequence was terminated by ST (`ESC \`) rather than BEL.
    pub terminated_by_st: bool,
}

impl OscPayload {
    /// Split a raw OSC payload (`"0;title"`) into selector + body.
    pub fn parse(raw: &str) -> Self {
        let (selector, body) = match raw.split_once(';') {
            Some((head, rest)) => (head.parse::<u32>().ok(), rest.to_string()),
            None => (raw.parse::<u32>().ok(), String::new()),
        };
        Self {
            selector,
            body,
            terminated_by_st: false,
        }
    }
}

/// Truncate a history entry to `max_bytes` UTF-8 bytes with a trailing marker
/// (`…`), never splitting a code point (MEM-1/HIST-1/HIST-2). Only history
/// entries are truncated; the display grid is never truncated.
pub fn truncate_history_entry(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    const MARKER: &str = "…";
    if max_bytes < MARKER.len() {
        // No room for the marker: return the longest prefix that fits.
        let mut end = max_bytes.min(text.len());
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        return text[..end].to_string();
    }
    let budget = max_bytes - MARKER.len();
    let mut end = budget.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end + MARKER.len());
    out.push_str(&text[..end]);
    out.push_str(MARKER);
    out
}

/// Truncate a history command line to `max_bytes` (HIST-1/MEM-1).
pub fn truncate_command(text: &str) -> String {
    truncate_history_entry(text, HISTORY_COMMAND_MAX_BYTES)
}

/// Truncate a history output line to `max_bytes` (MEM-1).
pub fn truncate_output_line(text: &str) -> String {
    truncate_history_entry(text, HISTORY_OUTPUT_LINE_MAX_BYTES)
}
