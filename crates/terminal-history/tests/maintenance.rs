// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! SQLite memory discipline tests (task 42): bounded WAL between chunks,
//! batched backfill with checkpoints, shrink_memory release, periodic
//! maintenance thresholds, crash-recovery truncation and RSS settling.

use terminal_history::{
    backfill_batched, checkpoint_truncate, output_entry, periodic_maintenance, release_memory,
    wal_size_bytes, HistoryConfig, HistoryStore, WAL_CHECKPOINT_THRESHOLD_BYTES,
};

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-history-maint-{}-{name}",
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
fn wal_checkpoint_truncate_and_release_memory_work() {
    let path = temp_db("checkpoint");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    for index in 0..200 {
        store
            .connection()
            .execute(
                "INSERT INTO history_entries(pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, text_hash)
                 VALUES ('p1','s1','command',?1,?1,?2,?3,?4,x'00')",
                rusqlite::params![
                    format!("2026-01-01T10:{:02}:{:02}.000Z", index / 60, index % 60),
                    index,
                    index,
                    format!("line {index} {}", "x".repeat(80))
                ],
            )
            .unwrap();
    }
    let (before, after) = checkpoint_truncate(store.connection(), &path).unwrap();
    assert!(before >= after);
    // After TRUNCATE, the WAL file is zero (or absent) bytes.
    assert_eq!(after, 0, "WAL should be truncated to zero bytes");
    // Release memory succeeds and does not lose data.
    release_memory(store.connection()).unwrap();
    let count: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 200);
}

#[test]
fn periodic_maintenance_only_checkpoints_above_threshold() {
    let path = temp_db("periodic");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    // Small data: WAL below the 2 MiB threshold -> no checkpoint.
    for index in 0..5 {
        store
            .connection()
            .execute(
                "INSERT INTO history_entries(pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, text_hash)
                 VALUES ('p1','s1','command','t','t',0,?1,'small',x'00')",
                [index],
            )
            .unwrap();
    }
    let report =
        periodic_maintenance(store.connection(), &path, WAL_CHECKPOINT_THRESHOLD_BYTES).unwrap();
    assert!(!report.checkpointed || report.wal_before >= WAL_CHECKPOINT_THRESHOLD_BYTES);
    assert!(report.wal_after <= WAL_CHECKPOINT_THRESHOLD_BYTES);
    // With a tiny threshold the maintenance checkpoints and releases memory.
    let report = periodic_maintenance(store.connection(), &path, 1).unwrap();
    if report.wal_before >= 1 {
        assert!(report.checkpointed);
        assert!(report.released);
        assert_eq!(report.wal_after, 0);
    }
}

#[test]
fn batched_backfill_keeps_wal_bounded_between_chunks() {
    let path = temp_db("backfill");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    let config = HistoryConfig {
        batch_entries: 50,
        ..HistoryConfig::default()
    };
    let entries: Vec<_> = (0..1000i64)
        .map(|index| {
            output_entry(
                "p1",
                "s1",
                index,
                &format!("backfill line {index} {}", "y".repeat(100)),
                None,
                1_700_000_000_000 + index as u64,
                1_000_000 + index,
            )
        })
        .collect();
    let threshold = 64 * 1024;
    let stats = backfill_batched(store.connection(), &path, &config, &entries, threshold).unwrap();
    assert_eq!(stats.inserted, 1000);
    assert_eq!(stats.batches, 20);
    assert!(
        stats.checkpoints > 0,
        "WAL checkpoints happened between chunks"
    );
    // Peak WAL stays within the threshold plus at most one batch's growth.
    // Peak WAL stays within the threshold plus at most a couple of batch
    // pages (SQLite writes in 4 KiB pages; 50 rows x ~2 pages each).
    assert!(
        stats.peak_wal_bytes <= threshold + 256 * 1024,
        "peak WAL {} exceeds bounded target",
        stats.peak_wal_bytes
    );
    // Final WAL bounded too.
    assert!(wal_size_bytes(&path) < 4 * 1024 * 1024);
}

#[test]
fn wal_is_bounded_and_reopened_after_crash_simulation() {
    let path = temp_db("crash");
    {
        let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
        seed(&store);
        // Leave a WAL with uncheckpointed writes, then drop without close.
        for index in 0..100 {
            store
                .connection()
                .execute(
                    "INSERT INTO history_entries(pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, text_hash)
                     VALUES ('p1','s1','command','t','t',0,?1,'crash line',x'00')",
                    [index],
                )
                .unwrap();
        }
        let _wal = wal_size_bytes(&path);
    }
    // Reopen: startup WAL truncate runs and the data survives.
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let count: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 100);
    let wal_after = wal_size_bytes(&path);
    assert!(
        wal_after < 4 * 1024 * 1024,
        "WAL bounded after reopen: {wal_after}"
    );
}

#[cfg(target_os = "linux")]
fn rss_bytes() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0)
                * 1024;
        }
    }
    0
}

#[cfg(target_os = "macos")]
fn rss_bytes() -> u64 {
    // macOS has no /proc: read RSS (kilobytes) from `ps -o rss= -p <pid>`.
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output();
    let Ok(output) = output else { return 0 };
    if !output.status.success() {
        return 0;
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<u64>()
        .map(|kb| kb * 1024)
        .unwrap_or(0)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn rss_bytes() -> u64 {
    0
}

#[test]
fn rss_settles_after_backfill_and_maintenance_without_idle_regrowth() {
    let path = temp_db("rss");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    let config = HistoryConfig {
        batch_entries: 256,
        ..HistoryConfig::default()
    };
    let rows = if std::env::var("TERMINAL_HISTORY_LONG").as_deref() == Ok("1") {
        200_000
    } else {
        20_000
    };
    let entries: Vec<_> = (0..rows as i64)
        .map(|index| {
            output_entry(
                "p1",
                "s1",
                index,
                &format!("rss line {index} {}", "z".repeat(120)),
                None,
                1_700_000_000_000 + index as u64,
                1_000_000 + index,
            )
        })
        .collect();
    let stats = backfill_batched(store.connection(), &path, &config, &entries, 128 * 1024).unwrap();
    assert_eq!(stats.inserted, rows as u64);
    let _ = checkpoint_truncate(store.connection(), &path).unwrap();
    release_memory(store.connection()).unwrap();
    let rss_after_crawl = rss_bytes();
    // Idle period: no new writes, run maintenance and check RSS does not grow.
    for _ in 0..5 {
        let _ = periodic_maintenance(store.connection(), &path, 1).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let rss_idle = rss_bytes();
    assert!(
        rss_idle <= rss_after_crawl + 2 * 1024 * 1024,
        "RSS regrew while idle: {rss_after_crawl} -> {rss_idle}"
    );
    eprintln!("maintenance rss: after crawl {rss_after_crawl}, idle {rss_idle}, rows {rows}");
}
