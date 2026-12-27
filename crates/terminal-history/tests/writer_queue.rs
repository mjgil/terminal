// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Bounded history writer queue tests (task 23): saturation drops oldest
//! output with counters and the producer stays non-blocking, batched
//! transactions, shutdown flush within the 500 ms budget, reopen without
//! duplicate `(pane_id, seq)`, disk-full stop + warning, and bounded WAL.

use std::time::{Duration, Instant};

use terminal_history::{
    output_entry, EntryKind, HistoryConfig, HistoryStore, WriterQueue, QUEUE_MAX_BYTES,
    QUEUE_MAX_ENTRIES,
};

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-history-writer-{}-{name}",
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
fn queue_defaults_match_b5_and_short_batch_drops_oldest_output_first() {
    let _queue = WriterQueue::with_defaults();
    assert_eq!(QUEUE_MAX_BYTES, 2 * 1024 * 1024);
    assert_eq!(QUEUE_MAX_ENTRIES, 4096);
    let small = WriterQueue::new(4096, 4);
    // Fill with 4 output entries then push a command.
    for index in 0..4 {
        let e = output_entry(
            "p1",
            "s1",
            index,
            &format!("out{index}"),
            None,
            index as u64,
            index,
        );
        assert!(small.enqueue(e));
    }
    assert_eq!(small.len(), 4);
    let command_entry = output_entry("p1", "s1", 9, "make test", None, 9, 9);
    // Turn it into a command kind.
    let mut command_entry = command_entry;
    command_entry.kind = EntryKind::Command;
    assert!(
        small.enqueue(command_entry),
        "command accepted by dropping oldest output"
    );
    assert_eq!(small.len(), 4);
    let counters = small.counters();
    assert_eq!(counters.dropped_output, 1);
    assert_eq!(counters.dropped_command, 0);
    // The command is still queued and the oldest output is gone.
    let batch = small.next_batch(10, Duration::from_millis(1));
    let texts: Vec<&str> = batch.iter().map(|q| q.entry.text.as_str()).collect();
    assert!(texts.contains(&"make test"));
    assert!(!texts.contains(&"out0"));
}

#[test]
fn queue_saturation_is_non_blocking_and_counts_drops() {
    let queue = std::sync::Arc::new(WriterQueue::new(1024, 8));
    let start = Instant::now();
    for index in 0..50 {
        let e = output_entry(
            "p1",
            "s1",
            index,
            &format!("line-{index}"),
            None,
            index as u64,
            index,
        );
        let _ = queue.enqueue(e);
    }
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_millis(200),
        "enqueue must never block: {elapsed:?}"
    );
    assert!(queue.len() <= 8);
    let counters = queue.counters();
    assert!(counters.dropped_output > 0);
}

#[test]
fn writer_batches_persist_and_shutdown_flushes_within_budget() {
    let path = temp_db("flush");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    let (writer, queue) = terminal_history::HistoryWriter::spawn(store);
    assert_eq!(writer.batch_size(), 256);
    assert_eq!(writer.flush_interval(), Duration::from_millis(250));
    assert_eq!(writer.shutdown_budget(), Duration::from_millis(500));
    for index in 0..20 {
        let e = output_entry(
            "p1",
            "s1",
            index,
            &format!("entry {index}"),
            None,
            index as u64 * 1000,
            index * 1_000_000,
        );
        assert!(queue.enqueue(e));
    }
    let start = Instant::now();
    let flushed = writer.shutdown();
    let elapsed = start.elapsed();
    assert!(flushed, "writer must join within shutdown_flush_ms");
    assert!(
        elapsed <= Duration::from_millis(500) + Duration::from_millis(200),
        "{elapsed:?}"
    );
    // Reopen and check the rows.
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let count: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 20);
    let batches = queue.counters();
    assert!(batches.written >= 20);
    // No duplicate (pane_id, seq) after reopen/write.
    let dup: i64 = store
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM (SELECT pane_id, seq, COUNT(*) c FROM history_entries GROUP BY pane_id, seq HAVING c > 1)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(dup, 0);
}

#[test]
fn disk_full_stops_indexing_with_one_warning_and_drops_queue() {
    let path = temp_db("diskfull");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let queue = std::sync::Arc::new(WriterQueue::new(1024 * 1024, 100));
    let e = output_entry("p1", "s1", 0, "queued", None, 0, 0);
    assert!(queue.enqueue(e));
    queue.note_disk_full();
    assert!(queue.is_disk_full());
    assert_eq!(queue.len(), 0, "queued entries dropped on disk-full");
    assert_eq!(queue.counters().disk_full_warnings, 1);
    assert_eq!(queue.counters().dropped_closed, 1);
    // New entries are refused while disk-full.
    let e = output_entry("p1", "s1", 1, "after", None, 0, 0);
    assert!(!queue.enqueue(e));
    // Clearing resumes indexing.
    queue.clear_disk_full();
    assert!(!queue.is_disk_full());
    assert!(queue.enqueue(output_entry("p1", "s1", 2, "ok", None, 0, 0)));
    let _ = store;
}

#[test]
fn wal_and_db_size_stay_bounded_after_many_writes() {
    let path = temp_db("wal");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    let (writer, queue) = terminal_history::HistoryWriter::spawn(store);
    for index in 0..300 {
        let e = output_entry(
            "p1",
            "s1",
            index,
            &format!("bounded line {index} {}", "x".repeat(120)),
            None,
            index as u64 * 1000,
            index * 1_000_000,
        );
        let _ = queue.enqueue(e);
    }
    assert!(writer.shutdown());
    let wal = {
        let mut p = path.as_os_str().to_os_string();
        p.push("-wal");
        let p = std::path::PathBuf::from(p);
        std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0)
    };
    let db = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    // Autocheckpoint 500 pages bounds the WAL well below the 2 MiB target
    // after the shutdown flush.
    assert!(wal < 4 * 1024 * 1024, "WAL grew to {wal}");
    assert!(db < 8 * 1024 * 1024, "DB grew to {db}");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let count: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 300);
}

#[test]
fn coalescing_still_applies_through_the_writer_queue() {
    let path = temp_db("coalesce-writer");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    let (writer, queue) = terminal_history::HistoryWriter::spawn(store);
    // Same text within 1000 ms -> one row with dup_count 3.
    for index in 0..3 {
        let e = output_entry(
            "p1",
            "s1",
            index,
            "repeat me",
            None,
            1_700_000_000_000 + index as u64 * 100,
            index * 100_000_000,
        );
        assert!(queue.enqueue(e));
    }
    assert!(writer.shutdown());
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let (rows, dup): (i64, u32) = store
        .connection()
        .query_row(
            "SELECT COUNT(*), MAX(dup_count) FROM history_entries",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(rows, 1);
    assert_eq!(dup, 3);
}

#[test]
fn shutdown_returns_quickly_on_an_empty_queue() {
    let path = temp_db("empty-shutdown");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let (writer, _queue) = terminal_history::HistoryWriter::spawn(store);
    let start = Instant::now();
    assert!(writer.shutdown());
    assert!(start.elapsed() < Duration::from_millis(500));
}

#[test]
fn shutdown_terminates_after_a_disk_full_episode() {
    // Regression: after `note_disk_full()` the writer loop must still exit on
    // close. Previously the empty-batch guard skipped the closed check while
    // disk-full was set, so the writer thread spun forever and `shutdown()`
    // detached at the budget and returned false.
    let path = temp_db("diskfull-shutdown");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    let (writer, queue) = terminal_history::HistoryWriter::spawn(store);
    queue.note_disk_full();
    let start = Instant::now();
    assert!(
        writer.shutdown(),
        "shutdown must join within the budget after a disk-full episode"
    );
    assert!(start.elapsed() < Duration::from_millis(500));
}

#[test]
fn shutdown_completes_the_flush_instead_of_detaching() {
    // Regression: `shutdown()` must never detach a writer thread that still
    // owes a flush. With the documented 500 ms budget reported as the return
    // value, all queued rows must still be durably committed by the time
    // `shutdown()` returns, even under load.
    let path = temp_db("no-detach");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    let (writer, queue) = terminal_history::HistoryWriter::spawn(store);
    for index in 0..300 {
        let e = output_entry(
            "p1",
            "s1",
            index,
            &format!("no detach line {index} {}", "y".repeat(80)),
            None,
            index as u64 * 1000,
            index * 1_000_000,
        );
        let _ = queue.enqueue(e);
    }
    let _ = writer.shutdown();
    // Whether or not the budget was met, the flush must be complete: the
    // writer must have joined before returning, so the rows are readable now.
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let count: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 300, "shutdown must flush every queued row");
}
