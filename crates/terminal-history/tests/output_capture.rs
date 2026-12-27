// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Opt-in output capture, echo/CR/alt-screen rules and write-time coalescing
//! tests (task 22).

use terminal_history::{
    output_entry, prepare_output, should_coalesce, write_entry, EntryKind, HistoryConfig,
    HistoryStore, InsertOutcome, NewEntry, OutputCapture, TextPolicy,
};

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-history-output-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("history.sqlite3")
}

fn seed(store: &HistoryStore) {
    store
        .connection()
        .execute_batch(
            "INSERT INTO sessions(session_id, created_at) VALUES ('s1', 't');
             INSERT INTO panes(pane_id, session_id, created_at) VALUES ('p1', 's1', 't');",
        )
        .unwrap();
}

#[test]
fn output_capture_is_off_by_default() {
    let config = HistoryConfig::default();
    assert!(
        !config.store_output,
        "output capture must default off (HIST-2)"
    );
    assert!(prepare_output(&config, &TextPolicy::default(), "line").is_none());
    let enabled = HistoryConfig {
        store_output: true,
        ..config
    };
    assert!(prepare_output(&enabled, &TextPolicy::default(), "line").is_some());
}

#[test]
fn echoed_command_and_osc133_command_window_are_suppressed() {
    let mut capture = OutputCapture::new();
    capture.set_last_command(Some("ls -la"));
    // Echo of the submitted command is not stored.
    assert!(capture.finalized_line("ls -la").is_none());
    // Other output is stored.
    assert_eq!(
        capture.finalized_line("total 42"),
        Some("total 42".to_string())
    );
    // Inside the OSC 133 command window nothing is captured.
    capture.command_window_started();
    assert!(capture.finalized_line("echo hi").is_none());
    assert!(!capture.is_capturing());
    capture.command_window_ended();
    assert_eq!(capture.finalized_line("hi"), Some("hi".to_string()));
    // Empty lines are not stored.
    assert!(capture.finalized_line("   ").is_none());
}

#[test]
fn cr_progress_rewrites_collapse_into_one_line() {
    let mut capture = OutputCapture::new();
    capture.rewrite_line("10%");
    capture.rewrite_line("50%");
    capture.rewrite_line("100%");
    let config = HistoryConfig::default();
    let snapshot = capture.partial_snapshot(&config).unwrap();
    assert_eq!(snapshot, "100%");
    // After the snapshot the line is cleared (one entry per completed line).
    assert!(capture.partial_snapshot(&config).is_none());
}

#[test]
fn alt_screen_output_is_ignored() {
    let mut capture = OutputCapture::new();
    capture.set_alt_screen(true);
    assert!(!capture.is_capturing());
    assert!(capture.finalized_line("tui frame").is_none());
    assert!(capture
        .partial_snapshot(&HistoryConfig::default())
        .is_none());
    capture.set_alt_screen(false);
    assert_eq!(capture.finalized_line("back").as_deref(), Some("back"));
}

#[test]
fn partial_snapshot_is_bounded_by_the_output_line_cap() {
    let config = HistoryConfig {
        store_output: true,
        ..HistoryConfig::default()
    };
    let mut capture = OutputCapture::new();
    let long = "z".repeat(config.output_line_max_bytes + 50);
    capture.append(&long);
    let snapshot = capture.partial_snapshot(&config).unwrap();
    assert!(snapshot.len() <= config.output_line_max_bytes);
    assert!(snapshot.ends_with('…'));
}

#[test]
fn history_entry_truncation_is_64k_and_leaves_the_line_intact() {
    let config = HistoryConfig {
        store_output: true,
        ..HistoryConfig::default()
    };
    let long = "q".repeat(config.output_line_max_bytes + 10);
    let (text, hash) = prepare_output(&config, &TextPolicy::default(), &long).unwrap();
    assert!(text.len() <= config.output_line_max_bytes);
    assert!(text.ends_with('…'));
    assert_eq!(hash.len(), 32);
    // The caller's original string is never mutated/truncated (display grid
    // and scrollback keep the full line).
    assert_eq!(long.len(), config.output_line_max_bytes + 10);
    // An exactly-sized line is stored unchanged.
    let exact = "q".repeat(config.output_line_max_bytes);
    let (text, _) = prepare_output(&config, &TextPolicy::default(), &exact).unwrap();
    assert_eq!(text.len(), exact.len());
}

#[test]
fn write_time_coalescing_updates_counts_timestamp_and_keeps_first_and_seq() {
    let path = temp_db("coalesce");
    let mut store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    let config = store.config().clone();
    let entry1 = output_entry(
        "p1",
        "s1",
        0,
        "same output",
        Some("/x"),
        1_700_000_000_000,
        1_000_000,
    );
    let (outcome, mut last) = {
        let (outcome, id, kind, hash, mono) =
            write_entry(store.connection(), &config, &entry1, None).unwrap();
        (outcome, (id, kind, hash, mono))
    };
    assert!(matches!(outcome, InsertOutcome::Inserted(_)));
    let first_id = last.0;
    // Same text 500 ms later: coalesces (no new row).
    let entry2 = output_entry(
        "p1",
        "s1",
        1,
        "same output",
        Some("/x"),
        1_700_000_000_500,
        501_000_000,
    );
    assert!(should_coalesce(&(last.1, last.2, last.3), &entry2, 1000));
    let (outcome2, id2, _, _, _) =
        write_entry(store.connection(), &config, &entry2, Some(last)).unwrap();
    assert_eq!(outcome2, InsertOutcome::Coalesced(first_id, 2));
    assert_eq!(id2, first_id);
    let (dup, ts, first_ts, seq): (u32, String, String, i64) = store
        .connection()
        .query_row(
            "SELECT dup_count, ts_utc, first_ts_utc, seq FROM history_entries WHERE id = ?1",
            [first_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(dup, 2);
    assert_eq!(seq, 0, "seq of the first occurrence is kept");
    assert_eq!(first_ts, entry1.first_ts_utc, "first_ts_utc stays at first");
    assert_ne!(ts, first_ts, "ts_utc updated to the latest occurrence");
    let rows: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1, "row count stable after coalescing");
    // A fresh last row reference for the next test step.
    last = (first_id, EntryKind::Output, entry2.text_hash, 501_000_000);
    // Beyond the 1000 ms window: a new row is inserted.
    let entry3 = output_entry(
        "p1",
        "s1",
        2,
        "same output",
        Some("/x"),
        1_700_000_002_000,
        2_001_000_000,
    );
    assert!(!should_coalesce(&(last.1, last.2, last.3), &entry3, 1000));
    let (outcome3, id3, ..) =
        write_entry(store.connection(), &config, &entry3, Some(last)).unwrap();
    assert!(matches!(outcome3, InsertOutcome::Inserted(id) if id == id3));
    assert_ne!(id3, first_id);
    let rows: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 2);
    let _ = &mut store;
}

#[test]
fn coalescing_requires_same_pane_kind_and_hash() {
    let a = output_entry("p1", "s1", 0, "text", None, 0, 0);
    let b: NewEntry = output_entry("p1", "s1", 1, "text", None, 500, 500_000_000);
    assert!(should_coalesce(
        &(EntryKind::Output, a.text_hash, 0),
        &b,
        1000
    ));
    // Different kind (command vs output) never coalesces.
    assert!(!should_coalesce(
        &(EntryKind::Command, a.text_hash, 0),
        &b,
        1000
    ));
    // Different text never coalesces.
    let c = output_entry("p1", "s1", 1, "other", None, 500, 500_000_000);
    assert!(!should_coalesce(
        &(EntryKind::Output, c.text_hash, 0),
        &b,
        1000
    ));
    // Backwards monotonic clock is outside the window.
    assert!(!should_coalesce(
        &(EntryKind::Output, a.text_hash, 900_000_000),
        &b,
        1000
    ));
}

#[test]
fn queries_never_collapse_rows() {
    let path = temp_db("rows");
    let mut store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    let config = store.config().clone();
    // Two output rows with different text (not coalesced) both exist.
    let e1 = output_entry("p1", "s1", 0, "one", None, 1000, 1_000_000);
    let e2 = output_entry("p1", "s1", 1, "two", None, 2000, 2_000_000);
    let (_, _, k1, h1, m1) = write_entry(store.connection(), &config, &e1, None).unwrap();
    let (_, _, _, _, _) =
        write_entry(store.connection(), &config, &e2, Some((1, k1, h1, m1))).unwrap();
    let ids: Vec<i64> = store
        .connection()
        .prepare("SELECT id FROM history_entries ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(ids.len(), 2, "rows are already collapsed at write time");
    let _ = &mut store;
}
