// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! App-layer bindings for IME composition, clipboard paste, OSC 0/2 titles,
//! OSC 8 hyperlink policy, OSC 133 shell-integration hooks and OSC 52
//! clipboard events (task 13; MP-9/MP-10 of `docs/spec-multipane.md`,
//! `docs/security-privacy.md`). Pure state so each checkpoint is testable
//! without a windowing system.

use std::collections::BTreeMap;

use terminal_core::{frame_paste, sanitize_text, HyperlinkEvent, PromptMark, Terminal};

/// Maximum title length stored from OSC 0/2.
pub const TITLE_MAX_CHARS: usize = 256;

/// IME preedit/commit state routed to the focused pane.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImeState {
    preedit: String,
    pane: Option<u64>,
}

impl ImeState {
    /// Update the preedit string for the focused pane (identified by its raw
    /// pane id). Preedit text is never sent to the PTY.
    pub fn preedit(&mut self, pane_id: u64, text: &str) {
        if self.pane != Some(pane_id) {
            self.preedit.clear();
        }
        self.pane = Some(pane_id);
        self.preedit = text.to_string();
    }

    /// Commit text to the focused pane; clears the preedit. Returns the pane
    /// id and text to write, if any.
    pub fn commit(&mut self, pane_id: u64, text: &str) -> Option<(u64, String)> {
        self.preedit.clear();
        self.pane = Some(pane_id);
        if text.is_empty() {
            None
        } else {
            Some((pane_id, text.to_string()))
        }
    }

    /// Current preedit text (displayed near the cursor).
    pub fn preedit_text(&self) -> &str {
        &self.preedit
    }

    /// The pane the preedit belongs to.
    pub fn pane(&self) -> Option<u64> {
        self.pane
    }

    /// Cancel an in-progress composition when focus moves to another pane.
    pub fn on_focus_change(&mut self, new_pane: u64) {
        if self.pane != Some(new_pane) {
            self.preedit.clear();
            self.pane = Some(new_pane);
        }
    }

    /// Cancel composition when its pane closes.
    pub fn on_pane_closed(&mut self, pane_id: u64) {
        if self.pane == Some(pane_id) {
            self.preedit.clear();
            self.pane = None;
        }
    }
}

/// Bytes to send for a paste into the focused pane: wrapped in bracketed
/// paste markers when `?2004` is active, bounded to the clipboard limit.
pub fn paste_bytes(terminal: &Terminal, text: &str, clipboard_max_bytes: usize) -> Vec<u8> {
    let mut bounded = String::new();
    for ch in text.chars() {
        if bounded.len() + ch.len_utf8() > clipboard_max_bytes {
            break;
        }
        bounded.push(ch);
    }
    frame_paste(&terminal.modes(), &bounded)
}

/// OSC 0/2 title binding with a user-pinned override (MP-10): a user-set
/// title wins over later OSC titles until unpinned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TitleBinding {
    user_pinned: Option<String>,
    from_osc: Option<String>,
}

impl TitleBinding {
    /// Record a sanitized, truncated OSC 0/2 title.
    pub fn on_osc_title(&mut self, raw: &str) {
        let clean = sanitize_title(raw);
        if clean.is_empty() {
            return;
        }
        if self.user_pinned.is_none() {
            self.from_osc = Some(clean);
        }
    }

    /// Pin a user-chosen title (overrides OSC titles).
    pub fn pin(&mut self, title: &str) {
        self.user_pinned = Some(sanitize_title(title));
    }

    /// Remove the user pin; OSC titles apply again.
    pub fn unpin(&mut self) {
        self.user_pinned = None;
    }

    /// Effective tab/window title.
    pub fn effective(&self) -> Option<&str> {
        self.user_pinned.as_deref().or(self.from_osc.as_deref())
    }
}

/// Sanitize a title: strip control characters, trim and cap to
/// [`TITLE_MAX_CHARS`] characters with an ellipsis.
pub fn sanitize_title(raw: &str) -> String {
    let clean = sanitize_text(raw);
    if clean.chars().count() <= TITLE_MAX_CHARS {
        return clean;
    }
    let mut out: String = clean.chars().take(TITLE_MAX_CHARS - 1).collect();
    out.push('…');
    out
}

/// Hyperlink security policy (MP-10).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HyperlinkPolicy {
    /// Open non-http(s)/mailto schemes when explicitly enabled (default off).
    pub allow_unknown_schemes: bool,
}

/// Classification of a hyperlink URI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UriOutcome {
    /// Scheme is in the default allowlist (`http`, `https`, `mailto`).
    Allowed,
    /// Scheme is not allowlisted; rejected unless `allow_unknown_schemes`.
    UnknownScheme,
    /// URI embeds credentials (`user:pass@`); requires explicit confirmation.
    EmbeddedCredentials,
    /// Empty or control-only URI.
    Empty,
}

/// Classify a URI per the OSC 8 policy. Control characters are stripped
/// before analysis (they are never stored or opened).
pub fn classify_uri(uri: &str) -> UriOutcome {
    let clean = sanitize_text(uri);
    if clean.is_empty() {
        return UriOutcome::Empty;
    }
    let Some(scheme_end) = clean.find(':') else {
        return UriOutcome::UnknownScheme;
    };
    let scheme = clean[..scheme_end].to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "mailto") {
        return UriOutcome::UnknownScheme;
    }
    // Credentials look like scheme://user[:pass]@host.
    if let Some(rest) = clean[scheme_end + 1..].strip_prefix("//") {
        let authority_end = rest.find('/').unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        if authority.contains('@') {
            return UriOutcome::EmbeddedCredentials;
        }
    }
    UriOutcome::Allowed
}

/// Whether opening `uri` is permitted for the given click/policy state.
/// Links are never auto-opened (MP-10): an explicit modified click or
/// context-menu action is required.
pub fn may_open_uri(
    uri: &str,
    modified_click: bool,
    confirmed: bool,
    policy: HyperlinkPolicy,
) -> bool {
    if !modified_click {
        return false;
    }
    match classify_uri(uri) {
        UriOutcome::Allowed => true,
        UriOutcome::UnknownScheme => policy.allow_unknown_schemes,
        UriOutcome::EmbeddedCredentials => confirmed,
        UriOutcome::Empty => false,
    }
}

/// OSC 133 shell-integration hook record delivered to history capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptHookEvent {
    pub kind: char,
    pub exit_code: Option<i64>,
    pub duration_ms: Option<i64>,
}

/// Collects OSC 133 marks surfaced by a terminal for the history capture
/// stream (HIST-1).
#[derive(Debug, Default)]
pub struct PromptHook {
    events: Vec<PromptHookEvent>,
    /// Current prompt/command window state: `C` marks command start.
    command_active: bool,
}

impl PromptHook {
    /// Feed the terminal's pending OSC 133 mark, if any.
    pub fn poll(&mut self, terminal: &mut Terminal) -> Option<PromptHookEvent> {
        let mark = terminal.take_prompt_mark()?;
        self.record(&mark)
    }

    /// Record a mark directly (used by tests and the app loop).
    pub fn record(&mut self, mark: &PromptMark) -> Option<PromptHookEvent> {
        match mark.kind {
            'A' => self.command_active = false,
            'C' => self.command_active = true,
            'D' => self.command_active = false,
            _ => {}
        }
        let event = PromptHookEvent {
            kind: mark.kind,
            exit_code: mark.exit_code,
            duration_ms: mark.duration_ms,
        };
        self.events.push(event.clone());
        Some(event)
    }

    /// Whether a command is currently running (`C` seen, no `D` yet).
    pub fn command_active(&self) -> bool {
        self.command_active
    }

    /// Draining iterator over recorded events.
    pub fn events(&self) -> &[PromptHookEvent] {
        &self.events
    }
}

/// OSC 52 clipboard write policy: `allow` by default, `deny` to refuse writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Osc52Policy {
    /// Selection name → bounded payload of the last allowed write.
    last_write: Option<(String, String)>,
    pub write_allowed: bool,
    pub read_allowed: bool,
}

impl Default for Osc52Policy {
    fn default() -> Self {
        Self {
            last_write: None,
            write_allowed: true,
            read_allowed: false,
        }
    }
}

impl Osc52Policy {
    /// Handle a clipboard write from OSC 52 (payload already bounded by the
    /// core). Returns the payload to place on the system clipboard when the
    /// policy allows it.
    pub fn on_write(&mut self, selection: &str, payload: &str) -> Option<String> {
        if !self.write_allowed {
            return None;
        }
        self.last_write = Some((selection.to_string(), payload.to_string()));
        Some(payload.to_string())
    }

    /// Last allowed write `(selection, payload)`.
    pub fn last_write(&self) -> Option<&(String, String)> {
        self.last_write.as_ref()
    }
}

/// Collect hyperlink open/close events from a terminal into a log (for
/// hover/status-line binding).
#[derive(Debug, Default)]
pub struct HyperlinkLog {
    events: Vec<HyperlinkEvent>,
}

impl HyperlinkLog {
    /// Drain pending hyperlink events from `terminal`.
    pub fn poll(&mut self, terminal: &mut Terminal) {
        self.events.extend(terminal.take_hyperlink_events());
    }

    /// Recorded events in emission order.
    pub fn events(&self) -> &[HyperlinkEvent] {
        &self.events
    }

    /// Destination status line for a hovered hyperlink id.
    pub fn status_line(&self, terminal: &Terminal, id: u32) -> Option<String> {
        terminal
            .hyperlinks()
            .get(id)
            .map(|entry| format!("{} {}", entry.uri, format_params(&entry.params)))
    }
}

fn format_params(params: &BTreeMap<String, String>) -> String {
    if params.is_empty() {
        return String::new();
    }
    params
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}
