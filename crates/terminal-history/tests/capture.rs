// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Command-capture pipeline tests (task 21): OSC 133 boundaries/exit/duration,
//! fallback submitted-line capture, truncation marker, fixed-width timestamp
//! ordering, hash normalization, exclude/redaction before hashing and the
//! disabled switch.

use terminal_history::{
    format_ts_utc, normalized_hash, prepare_command, text_hash, truncate_with_marker,
    CaptureContext, CapturedCommand, CommandCapture, HistoryConfig, PromptMarkKind, TextPolicy,
    TRUNCATION_MARKER,
};

fn context(now_ms: u64) -> CaptureContext {
    CaptureContext {
        cwd: Some("/home/u".to_string()),
        pane_title: Some("shell".to_string()),
        now_epoch_ms: now_ms,
        ts_mono_ns: 42,
    }
}

#[test]
fn osc133_command_window_produces_a_captured_command_with_exit_and_duration() {
    let mut capture = CommandCapture::new("p1", "s1");
    assert!(capture.on_mark(PromptMarkKind::PromptStart).is_none());
    capture.push_typed("ls -la");
    assert!(capture.on_mark(PromptMarkKind::CommandStart).is_none());
    let command = capture
        .on_mark(PromptMarkKind::CommandEnd {
            exit_code: Some(2),
            duration_ms: Some(150),
        })
        .expect("captured command");
    assert_eq!(command.text, "ls -la");
    assert_eq!(command.exit_code, Some(2));
    assert_eq!(command.duration_ms, Some(150));
    assert!(capture.has_shell_integration());
    // A second window with no typed text captures nothing.
    capture.on_mark(PromptMarkKind::PromptStart);
    assert!(capture
        .on_mark(PromptMarkKind::CommandEnd {
            exit_code: None,
            duration_ms: None
        })
        .is_none());
}

#[test]
fn osc133_empty_window_is_not_captured_and_suppresses_fallback() {
    let mut capture = CommandCapture::new("p1", "s1");
    capture.on_mark(PromptMarkKind::PromptStart);
    assert!(capture
        .on_mark(PromptMarkKind::CommandEnd {
            exit_code: Some(0),
            duration_ms: None
        })
        .is_none());
    // With shell integration seen, fallback submitted-line capture is off.
    assert!(capture.on_submitted_line("echo hi").is_none());
}

#[test]
fn fallback_capture_records_submitted_lines_without_osc133() {
    let mut capture = CommandCapture::new("p1", "s1");
    assert!(!capture.has_shell_integration());
    let command = capture.on_submitted_line("  echo hi  ").expect("fallback");
    assert_eq!(command.text, "echo hi");
    assert_eq!(command.exit_code, None);
    assert_eq!(command.duration_ms, None);
    assert!(capture.on_submitted_line("   ").is_none());
}

#[test]
fn command_is_truncated_to_the_16k_cap_with_a_marker() {
    let config = HistoryConfig::default();
    assert_eq!(config.command_max_bytes, 16 * 1024);
    let mut capture = CommandCapture::new("p1", "s1");
    let long = "x".repeat(config.command_max_bytes + 100);
    let command = CapturedCommand {
        text: long,
        exit_code: None,
        duration_ms: None,
    };
    let record = prepare_command(
        &config,
        &TextPolicy::default(),
        &mut capture,
        &command,
        &context(1_700_000_000_000),
    )
    .unwrap();
    assert!(record.text.len() <= config.command_max_bytes);
    assert!(record.text.ends_with(TRUNCATION_MARKER));
    // Exact boundary unchanged.
    let exact = "y".repeat(config.command_max_bytes);
    assert_eq!(
        truncate_with_marker(&exact, config.command_max_bytes),
        exact
    );
}

#[test]
fn timestamps_are_fixed_width_utc_with_milliseconds_and_sort_lexicographically() {
    let a = format_ts_utc(1_700_000_000_123);
    let b = format_ts_utc(1_700_000_000_456);
    let c = format_ts_utc(1_700_000_001_000);
    assert_eq!(a.len(), 24);
    assert!(a.ends_with('Z'));
    assert!(a.contains('.'));
    assert!(a < b, "{a} < {b}");
    assert!(b < c, "{b} < {c}");
    // Known epoch.
    assert_eq!(format_ts_utc(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(format_ts_utc(1_000), "1970-01-01T00:00:01.000Z");
    assert_eq!(format_ts_utc(86_400_000), "1970-01-02T00:00:00.000Z");
}

#[test]
fn hash_normalizes_trailing_whitespace_and_keeps_internal_case() {
    // Trailing CR/space/tab stripped.
    assert_eq!(
        normalized_hash("git status \t\r"),
        normalized_hash("git status")
    );
    assert_eq!(text_hash("ls  -la "), text_hash("ls  -la"));
    // Internal whitespace and case preserved.
    assert_ne!(
        normalized_hash("git status"),
        normalized_hash("git  status")
    );
    assert_ne!(normalized_hash("git status"), normalized_hash("GIT status"));
    assert_eq!(normalized_hash("x").len(), 32);
}

#[test]
fn exclude_and_redaction_apply_before_hashing_and_storage() {
    let config = HistoryConfig::default();
    let policy = TextPolicy {
        exclude_patterns: vec!["*secret*".to_string(), "history".to_string()],
        redactions: vec![("token=abc".to_string(), "token=***".to_string())],
    };
    // Excluded command stores nothing.
    let mut capture = CommandCapture::new("p1", "s1");
    let excluded = CapturedCommand {
        text: "export secret=1".to_string(),
        exit_code: None,
        duration_ms: None,
    };
    assert!(prepare_command(&config, &policy, &mut capture, &excluded, &context(1)).is_none());
    // Redacted command is stored redacted and hashed after redaction.
    let command = CapturedCommand {
        text: "curl token=abc".to_string(),
        exit_code: None,
        duration_ms: None,
    };
    let record = prepare_command(&config, &policy, &mut capture, &command, &context(2)).unwrap();
    assert_eq!(record.text, "curl token=***");
    assert_eq!(record.text_hash, text_hash("curl token=***"));
    assert_ne!(record.text_hash, text_hash("curl token=abc"));
}

#[test]
fn disabled_capture_stores_nothing() {
    let config = HistoryConfig {
        enabled: false,
        ..HistoryConfig::default()
    };
    let mut capture = CommandCapture::new("p1", "s1");
    let command = CapturedCommand {
        text: "ls".to_string(),
        exit_code: None,
        duration_ms: None,
    };
    assert!(prepare_command(
        &config,
        &TextPolicy::default(),
        &mut capture,
        &command,
        &context(1)
    )
    .is_none());
    // Sequence numbers are not consumed by a refused capture.
    let enabled = HistoryConfig::default();
    let record = prepare_command(
        &enabled,
        &TextPolicy::default(),
        &mut capture,
        &command,
        &context(1),
    )
    .unwrap();
    assert_eq!(record.seq, 0);
}

#[test]
fn per_pane_sequences_increment_and_records_carry_context() {
    let config = HistoryConfig::default();
    let policy = TextPolicy::default();
    let mut capture = CommandCapture::new("p1", "s1");
    let mut seqs = Vec::new();
    for index in 0..3 {
        let command = CapturedCommand {
            text: format!("cmd{index}"),
            exit_code: None,
            duration_ms: None,
        };
        let record = prepare_command(
            &config,
            &policy,
            &mut capture,
            &command,
            &context(1_000 + index),
        )
        .unwrap();
        assert_eq!(record.pane_id, "p1");
        assert_eq!(record.session_id, "s1");
        assert_eq!(record.cwd.as_deref(), Some("/home/u"));
        assert_eq!(record.first_ts_utc, record.ts_utc);
        assert_eq!(record.ts_mono_ns, 42);
        assert_eq!(record.kind().as_str(), "command");
        seqs.push(record.seq);
    }
    assert_eq!(seqs, vec![0, 1, 2]);
}
