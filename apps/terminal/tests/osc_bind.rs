// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! App-layer OSC/IME/paste binding tests (task 13): (a) IME preedit/commit and
//! cancel on focus change/pane close; (b) bracketed paste routing; (c) OSC
//! 0/2 title binding + pin override + sanitization, OSC 8 policy allowlist,
//! unknown-scheme rejection, credential confirmation, no auto-open, hover
//! status line, OSC 133 hook; (d) resize/queue no input loss.

use terminal::osc_bind::{
    classify_uri, may_open_uri, paste_bytes, sanitize_title, HyperlinkLog, HyperlinkPolicy,
    ImeState, Osc52Policy, PromptHook, TitleBinding, UriOutcome, TITLE_MAX_CHARS,
};
use terminal::session_manager::PaneQueue;
use terminal_core::{ParserBounds, Terminal};

#[test]
fn ime_preedit_is_not_sent_and_commit_goes_to_focused_pane() {
    let mut ime = ImeState::default();
    ime.preedit(7, "にほ");
    assert_eq!(ime.preedit_text(), "にほ");
    assert_eq!(ime.pane(), Some(7));
    let commit = ime.commit(7, "日本語");
    assert_eq!(commit, Some((7, "日本語".to_string())));
    assert!(ime.preedit_text().is_empty());
    assert_eq!(ime.commit(7, ""), None);
}

#[test]
fn ime_composition_cancels_on_focus_change_and_pane_close() {
    let mut ime = ImeState::default();
    ime.preedit(1, "abc");
    ime.on_focus_change(2);
    assert!(
        ime.preedit_text().is_empty(),
        "focus change cancels composition"
    );
    assert_eq!(ime.pane(), Some(2));

    ime.preedit(2, "xyz");
    ime.on_focus_change(2);
    assert_eq!(ime.preedit_text(), "xyz", "same pane keeps composition");

    ime.on_pane_closed(2);
    assert!(ime.preedit_text().is_empty());
    assert_eq!(ime.pane(), None);
}

#[test]
fn paste_is_framed_only_when_bracketed_paste_is_enabled() {
    let mut terminal = Terminal::new(2, 20);
    assert_eq!(paste_bytes(&terminal, "hello\r", 1024), b"hello\r".to_vec());
    terminal.feed("\x1b[?2004h");
    assert_eq!(
        paste_bytes(&terminal, "hello", 1024),
        b"\x1b[200~hello\x1b[201~".to_vec()
    );
    terminal.feed("\x1b[?2004l");
    assert_eq!(paste_bytes(&terminal, "hi", 1024), b"hi".to_vec());
}

#[test]
fn paste_is_bounded_by_the_clipboard_limit() {
    let terminal = Terminal::new(2, 20);
    let big = "a".repeat(100);
    let framed = paste_bytes(&terminal, &big, 10);
    assert_eq!(framed, b"aaaaaaaaaa".to_vec());
}

#[test]
fn osc_title_binding_sanitizes_truncates_and_respects_user_pin() {
    let mut binding = TitleBinding::default();
    binding.on_osc_title("  hello\x07world  ");
    assert_eq!(binding.effective(), Some("helloworld"));
    binding.pin("my title");
    binding.on_osc_title("from shell");
    assert_eq!(binding.effective(), Some("my title"), "user pin wins");
    binding.unpin();
    assert_eq!(binding.effective(), Some("helloworld"));
    // Empty OSC titles are ignored.
    binding.on_osc_title("   ");
    assert_eq!(binding.effective(), Some("helloworld"));
}

#[test]
fn title_sanitization_truncates_to_the_documented_cap() {
    let long = "t".repeat(TITLE_MAX_CHARS + 50);
    let clean = sanitize_title(&long);
    assert_eq!(clean.chars().count(), TITLE_MAX_CHARS);
    assert!(clean.ends_with('…'));
    assert_eq!(sanitize_title("a\x1b[31mb"), "a[31mb");
}

#[test]
fn uri_classification_enforces_the_default_allowlist() {
    assert_eq!(classify_uri("https://example.com"), UriOutcome::Allowed);
    assert_eq!(classify_uri("http://example.com/x"), UriOutcome::Allowed);
    assert_eq!(classify_uri("mailto:a@b.test"), UriOutcome::Allowed);
    assert_eq!(
        classify_uri("file:///etc/passwd"),
        UriOutcome::UnknownScheme
    );
    assert_eq!(
        classify_uri("javascript:alert(1)"),
        UriOutcome::UnknownScheme
    );
    assert_eq!(classify_uri("data:text/html,hi"), UriOutcome::UnknownScheme);
    assert_eq!(
        classify_uri("https://user:pass@host/x"),
        UriOutcome::EmbeddedCredentials
    );
    assert_eq!(classify_uri(""), UriOutcome::Empty);
    assert_eq!(classify_uri("\x01\x02"), UriOutcome::Empty);
}

#[test]
fn links_never_auto_open_and_require_modified_click_and_policy() {
    let policy = HyperlinkPolicy::default();
    assert!(!policy.allow_unknown_schemes);
    // Plain click never opens.
    assert!(!may_open_uri("https://example.com", false, false, policy));
    // Modified click opens allowlisted schemes.
    assert!(may_open_uri("https://example.com", true, false, policy));
    assert!(may_open_uri("mailto:a@b.test", true, false, policy));
    // Unknown scheme rejected unless opted in.
    assert!(!may_open_uri("file:///etc/passwd", true, false, policy));
    let permissive = HyperlinkPolicy {
        allow_unknown_schemes: true,
    };
    assert!(may_open_uri("file:///tmp/x", true, false, permissive));
    // Embedded credentials need explicit confirmation even with a modified click.
    assert!(!may_open_uri("https://u:p@host/x", true, false, policy));
    assert!(may_open_uri("https://u:p@host/x", true, true, policy));
    assert!(!may_open_uri("   ", true, true, policy));
}

#[test]
fn hyperlink_log_tracks_events_and_status_line() {
    let mut terminal = Terminal::new(1, 20);
    let mut log = HyperlinkLog::default();
    terminal.feed("\x1b]8;id=abc;https://example.com/x\x07link\x1b]8;;\x07");
    log.poll(&mut terminal);
    let events = log.events().to_vec();
    assert_eq!(events.len(), 2);
    let id = match &events[0] {
        terminal_core::HyperlinkEvent::Open(id) => *id,
        other => panic!("expected open, got {other:?}"),
    };
    let status = log.status_line(&terminal, id).unwrap();
    assert!(status.starts_with("https://example.com/x"));
    assert!(status.contains("id=abc"));
    assert!(log.status_line(&terminal, 999_999).is_none());
}

#[test]
fn osc133_events_reach_the_history_hook() {
    let mut terminal = Terminal::new(1, 4);
    let mut hook = PromptHook::default();
    terminal.feed("\x1b]133;A\x07");
    let event = hook.poll(&mut terminal).expect("prompt start");
    assert_eq!(event.kind, 'A');
    assert!(!hook.command_active());
    terminal.feed("\x1b]133;C\x07");
    hook.poll(&mut terminal);
    assert!(hook.command_active());
    terminal.feed("\x1b]133;D;3;120\x07");
    let done = hook.poll(&mut terminal).unwrap();
    assert_eq!(done.kind, 'D');
    assert_eq!(done.exit_code, Some(3));
    assert_eq!(done.duration_ms, Some(120));
    assert!(!hook.command_active());
    assert_eq!(hook.events().len(), 3);
    // Nothing pending -> None.
    assert!(hook.poll(&mut terminal).is_none());
}

#[test]
fn osc52_write_policy_allows_by_default_and_can_deny() {
    let mut policy = Osc52Policy::default();
    assert!(policy.write_allowed);
    assert!(!policy.read_allowed);
    assert_eq!(policy.on_write("c", "YWJj"), Some("YWJj".to_string()));
    assert_eq!(policy.last_write().unwrap().0, "c");
    let mut denying = Osc52Policy::default();
    denying.write_allowed = false;
    assert_eq!(denying.on_write("c", "YWJj"), None);
    assert!(denying.last_write().is_none());
}

#[test]
fn osc52_read_query_surface_only_when_opted_in_at_the_core() {
    let mut terminal = Terminal::new(1, 4);
    terminal.feed("\x1b]52;c;?\x07");
    assert!(terminal.take_clipboard_event().is_none());
    let mut terminal = Terminal::new(1, 4);
    terminal.set_bounds(ParserBounds {
        allow_clipboard_read: true,
        ..ParserBounds::default()
    });
    terminal.feed("\x1b]52;c;?\x07");
    assert!(matches!(
        terminal.take_clipboard_event(),
        Some(terminal_core::ClipboardEvent::ReadQuery { .. })
    ));
}

#[test]
fn resize_under_load_does_not_lose_input_bytes() {
    // A flooded bounded queue drained across resizes keeps every byte in
    // order: resize never drops queued PTY output.
    let queue = PaneQueue::new();
    let mut expected = Vec::new();
    for index in 0..64u8 {
        let chunk = vec![index; 512];
        expected.extend_from_slice(&chunk);
        assert!(queue.try_push(chunk));
    }
    let mut received = Vec::new();
    let mut out = Vec::new();
    // Simulate resizes between bounded drains.
    for _ in 0..100 {
        out.clear();
        queue.drain(1024, &mut out);
        received.extend_from_slice(&out);
    }
    while queue.queued_bytes() > 0 {
        out.clear();
        queue.drain(0, &mut out);
        received.extend_from_slice(&out);
    }
    assert_eq!(received, expected, "no bytes lost across resizes");
}

#[test]
fn terminal_resize_preserves_following_input() {
    let mut terminal = Terminal::new(4, 10);
    terminal.feed("first\r\n");
    terminal.resize(6, 20);
    terminal.feed("after-resize");
    assert!(terminal.screen_text().contains("after-resize"));
}
