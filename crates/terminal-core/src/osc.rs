// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Bounded OSC dispatch for OSC 0/2 (title), OSC 8 (hyperlinks), OSC 133
//! (shell-integration marks) and OSC 52 (clipboard) per MP-10 of
//! `docs/spec-multipane.md` and MEM-1 of `docs/spec-memory-budget.md`.
//!
//! All state is bounded: the hyperlink intern table caps at 4096 entries or
//! 1 MiB of URI+params bytes, per-line spans are compact `(start_col, end_col,
//! hyperlink_id)` triples, and the clipboard/title/mark slots hold at most one
//! bounded item each.

use std::collections::BTreeMap;

use crate::Terminal;

/// Maximum hyperlink URI length in bytes (MP-10).
pub const HYPERLINK_URI_MAX_BYTES: usize = 2048;
/// Maximum hyperlink params length in bytes (MP-10).
pub const HYPERLINK_PARAMS_MAX_BYTES: usize = 256;
/// Maximum hyperlink intern table entries (MP-10).
pub const HYPERLINK_MAX_ENTRIES: usize = 4096;
/// Maximum hyperlink intern table bytes (URI + params) (MP-10).
pub const HYPERLINK_MAX_TOTAL_BYTES: usize = 1024 * 1024;

/// An interned hyperlink entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hyperlink {
    /// Stable identifier for spans and events.
    pub id: u32,
    /// Sanitized URI (control characters stripped, bounded).
    pub uri: String,
    /// Parsed params (e.g. `id=...`), bounded; unknown params dropped/counted.
    pub params: BTreeMap<String, String>,
}

/// A hyperlink span on one screen row: half-open column range `[start,end)`
/// referencing `hyperlink_id`. Columns are zero-based cell columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HyperlinkSpan {
    pub start_col: u16,
    pub end_col: u16,
    pub hyperlink_id: u32,
}

/// What an OSC 8 sequence did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HyperlinkEvent {
    Open(u32),
    Close,
    Dropped,
}

/// Shell-integration mark from OSC 133.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptMark {
    /// `A` prompt start, `B` prompt end/command start, `C` command start,
    /// `D` command end.
    pub kind: char,
    /// Exit code for `D` when supplied.
    pub exit_code: Option<i64>,
    /// Duration in milliseconds when supplied.
    pub duration_ms: Option<i64>,
}

/// A bounded clipboard event from OSC 52.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardEvent {
    /// `OSC 52 <selection>;<base64>` write request (payload bounded by
    /// `clipboard_max_bytes`).
    Write { selection: String, payload: String },
    /// `OSC 52 <selection>;?` read query (denied by default; surfaced only
    /// when `allow_clipboard_read` is set).
    ReadQuery { selection: String },
}

/// Hyperlink table plus per-row span side lists.
#[derive(Debug, Clone, Default)]
pub struct HyperlinkTable {
    entries: BTreeMap<u32, Hyperlink>,
    next_id: u32,
    total_bytes: usize,
    /// Rows of spans, indexed by row; each row is a small vector.
    spans: Vec<Vec<HyperlinkSpan>>,
    /// Number of entries evicted at cap.
    pub evicted: u64,
    /// Number of hyperlink opens refused because the URI was over-cap.
    pub dropped: u64,
    /// Number of unknown OSC 8 params ignored.
    pub unknown_params: u64,
    /// Active open link (most recent non-empty OSC 8).
    active: Option<u32>,
    /// Column where the active link's current span started on the row.
    span_start: Option<(usize, usize)>,
}

impl HyperlinkTable {
    /// Resize the side lists to `rows` rows.
    pub fn ensure_rows(&mut self, rows: usize) {
        self.spans.resize_with(rows, Vec::new);
    }

    /// Intern a URI + params, returning the id. Returns `None` when over the
    /// per-URI/params caps (counted in `dropped`).
    pub fn intern(&mut self, raw_params: &str, raw_uri: &str) -> Option<u32> {
        let uri = sanitize_text(raw_uri);
        if uri.is_empty() {
            return None;
        }
        if uri.len() > HYPERLINK_URI_MAX_BYTES {
            self.dropped += 1;
            return None;
        }
        let (params, _unknown) = parse_params(raw_params);
        let params_bytes: usize = params.iter().map(|(k, v)| k.len() + v.len() + 2).sum();
        if params_bytes > HYPERLINK_PARAMS_MAX_BYTES {
            self.dropped += 1;
            return None;
        }
        // Re-use an identical interned entry (same uri+params).
        if let Some(existing) = self
            .entries
            .values()
            .find(|entry| entry.uri == uri && entry.params == params)
        {
            self.active = Some(existing.id);
            return Some(existing.id);
        }
        let entry_bytes = uri.len() + params_bytes;
        while self.entries.len() >= HYPERLINK_MAX_ENTRIES
            || self.total_bytes + entry_bytes > HYPERLINK_MAX_TOTAL_BYTES
        {
            if !self.evict_oldest_unreferenced() {
                self.dropped += 1;
                return None;
            }
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.entries.insert(id, Hyperlink { id, uri, params });
        self.total_bytes += entry_bytes;
        self.active = Some(id);
        Some(id)
    }

    fn is_referenced(&self, id: u32) -> bool {
        self.spans
            .iter()
            .any(|row| row.iter().any(|span| span.hyperlink_id == id))
    }

    fn evict_oldest_unreferenced(&mut self) -> bool {
        // Deterministic oldest-first order: ids increase monotonically.
        let candidate = self
            .entries
            .keys()
            .copied()
            .find(|id| !self.is_referenced(*id) && self.active != Some(*id));
        let Some(id) = candidate else {
            return false;
        };
        if let Some(entry) = self.entries.remove(&id) {
            let params_bytes: usize = entry
                .params
                .iter()
                .map(|(k, v)| k.len() + v.len() + 2)
                .sum();
            self.total_bytes = self
                .total_bytes
                .saturating_sub(entry.uri.len() + params_bytes);
            self.evicted += 1;
            return true;
        }
        false
    }

    /// Look up an interned hyperlink.
    pub fn get(&self, id: u32) -> Option<&Hyperlink> {
        self.entries.get(&id)
    }

    /// Number of interned entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the table is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Total bytes currently accounted for (URI + params).
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Active open hyperlink id, if any.
    pub fn active(&self) -> Option<u32> {
        self.active
    }

    /// Spans on one row.
    pub fn spans(&self, row: usize) -> &[HyperlinkSpan] {
        self.spans.get(row).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Hyperlink id covering `(row, col)`, if any.
    pub fn at(&self, row: usize, col: usize) -> Option<u32> {
        let col = col as u16;
        self.spans(row)
            .iter()
            .find(|span| col >= span.start_col && col < span.end_col)
            .map(|span| span.hyperlink_id)
    }

    /// Close the active hyperlink (empty OSC 8 URI) and flush its span.
    pub fn close(&mut self) {
        self.active = None;
        self.span_start = None;
    }

    /// Record that a cell was written at `(row, col)` with `width` cells
    /// while `active` is set; extends or starts a span.
    pub fn record_cell(&mut self, row: usize, col: usize, width: u16) {
        let Some(id) = self.active else {
            return;
        };
        if row >= self.spans.len() {
            self.spans.resize_with(row + 1, Vec::new);
        }
        let end = (col as u16).saturating_add(width.max(1));
        if let Some(last) = self.spans[row].last_mut() {
            if last.hyperlink_id == id && (last.end_col as usize) == col {
                last.end_col = end;
                self.span_start = Some((row, col));
                return;
            }
        }
        self.spans[row].push(HyperlinkSpan {
            start_col: col as u16,
            end_col: end,
            hyperlink_id: id,
        });
        self.span_start = Some((row, col));
    }

    /// Clear all spans (screen clear, reset, alternate-screen switch) while
    /// keeping interned entries for reuse.
    pub fn clear_spans(&mut self) {
        for row in &mut self.spans {
            row.clear();
        }
        self.span_start = None;
    }

    /// Drop everything (reset): entries and spans.
    pub fn reset(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
        self.clear_spans();
        self.active = None;
    }

    /// Truncate spans that fall outside `cols` after a resize.
    pub fn clamp_cols(&mut self, rows: usize, cols: usize) {
        self.spans.truncate(rows);
        self.spans.resize_with(rows, Vec::new);
        let limit = cols as u16;
        for row in &mut self.spans {
            row.retain_mut(|span| {
                span.end_col = span.end_col.min(limit);
                span.start_col < span.end_col
            });
        }
    }
}

/// Strip control characters and cap length; used for titles and URIs.
pub fn sanitize_text(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() || *ch == ' ')
        .collect::<String>()
        .trim()
        .to_string()
}

/// Parse OSC 8 `key=value:key=value` params; only `id` is recognized (MP-10),
/// unknown keys are counted by the caller.
fn parse_params(raw: &str) -> (BTreeMap<String, String>, u64) {
    let mut out = BTreeMap::new();
    let mut unknown = 0u64;
    if raw.is_empty() {
        return (out, 0);
    }
    for piece in raw.split(':') {
        if let Some((key, value)) = piece.split_once('=') {
            let value = sanitize_text(value);
            if key == "id" {
                if value.len() <= 64 {
                    out.insert("id".to_string(), value);
                }
            } else {
                unknown += 1;
            }
        } else {
            unknown += 1;
        }
    }
    (out, unknown)
}

/// Parse an OSC 133 shell-integration mark body (`A`, `B`, `C`,
/// `D;exit`, `D;exit;duration`).
pub fn parse_prompt_mark(body: &str) -> Option<PromptMark> {
    let mut parts = body.split(';');
    let kind = parts.next()?.chars().next()?;
    if !matches!(kind, 'A' | 'B' | 'C' | 'D') {
        return None;
    }
    let mut exit_code = None;
    let mut duration_ms = None;
    if kind == 'D' {
        if let Some(rest) = parts.next() {
            let rest = rest.trim();
            if !rest.is_empty() {
                exit_code = rest.parse::<i64>().ok();
            }
        }
        if let Some(rest) = parts.next() {
            let rest = rest.trim();
            if !rest.is_empty() {
                duration_ms = rest.parse::<i64>().ok();
            }
        }
    }
    Some(PromptMark {
        kind,
        exit_code,
        duration_ms,
    })
}

impl Terminal {
    /// The last sanitized window title from OSC 0/2, if any.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// The hyperlink intern table and per-row spans.
    pub fn hyperlinks(&self) -> &HyperlinkTable {
        &self.hyperlinks
    }

    /// Mutable access for tests/app wiring.
    pub fn hyperlinks_mut(&mut self) -> &mut HyperlinkTable {
        &mut self.hyperlinks
    }

    /// The most recent OSC 8 event, if any (cleared by `take_hyperlink_event`).
    pub fn take_hyperlink_event(&mut self) -> Option<HyperlinkEvent> {
        self.hyperlink_event.take()
    }

    /// Drain all pending OSC 8 events in emission order.
    pub fn take_hyperlink_events(&mut self) -> Vec<HyperlinkEvent> {
        std::mem::take(&mut self.hyperlink_events)
    }

    /// The most recent OSC 133 mark.
    pub fn last_prompt_mark(&self) -> Option<&PromptMark> {
        self.prompt_mark.as_ref()
    }

    /// Take the most recent OSC 133 mark.
    pub fn take_prompt_mark(&mut self) -> Option<PromptMark> {
        self.prompt_mark.take()
    }

    /// Take the most recent OSC 52 clipboard event.
    pub fn take_clipboard_event(&mut self) -> Option<ClipboardEvent> {
        self.clipboard_event.take()
    }

    /// Dispatch a bounded OSC payload to its class handler. Called from
    /// `finish_osc` after the MEM-1 caps accepted the payload.
    pub(crate) fn dispatch_osc(&mut self, payload: &crate::OscPayload) {
        match payload.selector {
            Some(0) | Some(2) => {
                let title = sanitize_text(&payload.body);
                if !title.is_empty() {
                    self.title = Some(title);
                }
            }
            Some(8) => self.handle_osc8(&payload.body),
            Some(133) => {
                if let Some(mark) = parse_prompt_mark(&payload.body) {
                    self.prompt_mark = Some(mark);
                }
            }
            Some(52) => self.handle_osc52(&payload.body),
            _ => {}
        }
    }

    fn handle_osc8(&mut self, body: &str) {
        let mut parts = body.splitn(3, ';');
        let params_raw = parts.next().unwrap_or("");
        let uri_raw = parts.next().unwrap_or("");
        if uri_raw.is_empty() {
            self.hyperlinks.close();
            self.push_hyperlink_event(HyperlinkEvent::Close);
            return;
        }
        let (_, unknown) = parse_params(params_raw);
        self.hyperlinks.unknown_params += unknown;
        if let Some(id) = self.hyperlinks.intern(params_raw, uri_raw) {
            self.push_hyperlink_event(HyperlinkEvent::Open(id));
        } else {
            self.hyperlinks.close();
            self.push_hyperlink_event(HyperlinkEvent::Dropped);
        }
    }

    fn push_hyperlink_event(&mut self, event: HyperlinkEvent) {
        self.hyperlink_event = Some(event.clone());
        self.hyperlink_events.push(event);
    }

    fn handle_osc52(&mut self, body: &str) {
        let (selection, payload) = match body.split_once(';') {
            Some((sel, rest)) => (sel.to_string(), rest.to_string()),
            None => (String::new(), body.to_string()),
        };
        if payload == "?" {
            if self.bounds.allow_clipboard_read {
                self.clipboard_event = Some(ClipboardEvent::ReadQuery { selection });
            }
        } else {
            self.clipboard_event = Some(ClipboardEvent::Write { selection, payload });
        }
    }

    /// Record a hyperlink span for the cell just written (called from
    /// `put_char_wide`).
    pub(crate) fn record_hyperlink_cell(&mut self, row: usize, col: usize, width: u16) {
        if self.hyperlinks.active().is_some() {
            self.hyperlinks.record_cell(row, col, width);
        }
    }

    /// Clear hyperlink spans on screen clear (`CSI J` mode 2/3), reset and
    /// alternate-screen switches (MP-10).
    pub(crate) fn clear_hyperlink_spans(&mut self) {
        self.hyperlinks.clear_spans();
    }
}
