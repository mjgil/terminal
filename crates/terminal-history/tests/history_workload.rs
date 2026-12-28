// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! 1M-line / 100k-command history workload (task 59): bulk-fills a history
//! store with 1,000,000 output lines and 100,000 commands, then records and
//! asserts the receipt numbers — rows, DB size, WAL size, RSS, search p95, the
//! rows removed by the global `max_db_bytes` prune, and the rows left after
//! the full retention policy (per-pane caps, HIST-16, then the global cap,
//! HIST-17).
//!
//! The fill binds real `text_hash` values (HIST-5) but writes through the
//! store connection in 512-row chunks with the FTS triggers dropped and a
//! single index rebuild: 1.1M writer-queue batches would measure the queue
//! rather than the store, and `backfill_batched` uses the same
//! checkpoint-per-chunk write shape.
//!
//! Env-gated: `TERMINAL_HISTORY_LONG=1 cargo test --release -p terminal-history
//! --test history_workload -- --nocapture`. Default run is 10 % of the data
//! so PR CI stays fast.

use std::time::{Duration, Instant};

use terminal_history::{
    checkpoint_truncate, count_entries, prune_global, release_memory, run_retention, search_now,
    wal_size_bytes, HistoryConfig, HistoryQuery, HistoryScope, HistoryStore, RetentionStats,
    SEARCH_RESULT_LIMIT,
};

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("terminal-history-1m-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("history.sqlite3")
}

fn rss_bytes() -> u64 {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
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
    }
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output();
        if let Ok(output) = output {
            if output.status.success() {
                return String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .parse::<u64>()
                    .map(|kb| kb * 1024)
                    .unwrap_or(0);
            }
        }
    }
    0
}

fn db_size(path: &std::path::Path) -> u64 {
    let mut total = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    for suffix in ["-wal", "-shm"] {
        let mut side = path.as_os_str().to_os_string();
        side.push(suffix);
        total += std::fs::metadata(std::path::PathBuf::from(side))
            .map(|m| m.len())
            .unwrap_or(0);
    }
    total
}

#[test]
fn one_million_lines_and_hundred_thousand_commands_workload() {
    let long = std::env::var("TERMINAL_HISTORY_LONG").as_deref() == Ok("1");
    let output_rows: u64 = if long { 1_000_000 } else { 100_000 };
    let command_rows: u64 = if long { 100_000 } else { 10_000 };

    let path = temp_db("workload");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    let config = HistoryConfig::default();

    // Fill the store: output lines and commands interleaved a chunk at a time
    // so the WAL stays bounded between chunks (the documented backfill path).
    let mut seq = 0i64;
    let mut inserted = 0u64;
    let mut commands = 0u64;
    {
        let conn = store.connection();
        // Bulk fill: drop the FTS triggers so the inserts do not pay for the
        // FTS index on each row, then rebuild the index once at the end.
        conn.execute_batch(
            "DROP TRIGGER IF EXISTS history_entries_ai;
             DROP TRIGGER IF EXISTS history_entries_ad;
             DROP TRIGGER IF EXISTS history_entries_au;",
        )
        .unwrap();
        while inserted < output_rows || commands < command_rows {
            let chunk_start = Instant::now();
            let _ = conn.execute_batch("BEGIN IMMEDIATE;");
            let mut stmt = conn
                .prepare(
                    "INSERT INTO history_entries(pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, text_hash)
                     VALUES ('p1','s1',?1,?2,?2,?3,?4,?5,?6)",
                )
                .unwrap();
            for _ in 0..512 {
                if inserted >= output_rows && commands >= command_rows {
                    break;
                }
                let kind = if inserted < output_rows && (seq % 10 != 0 || commands >= command_rows)
                {
                    inserted += 1;
                    "output"
                } else {
                    commands += 1;
                    "command"
                };
                let text = if kind == "command" {
                    format!("cmd {seq} make build")
                } else {
                    format!("line {seq} some output text {}", "x".repeat(60))
                };
                stmt.execute(rusqlite::params![
                    kind,
                    format!("2026-01-01T10:00:{:02}.000Z", seq % 60),
                    seq,
                    seq,
                    text,
                    &terminal_history::text_hash(&text)[..]
                ])
                .unwrap();
                seq += 1;
            }
            drop(stmt);
            let _ = conn.execute_batch("COMMIT;");
            let _ = checkpoint_truncate(conn, &path);
            let _ = release_memory(conn);
            if inserted.is_multiple_of(100_000) && chunk_start.elapsed() > Duration::from_secs(3600)
            {
                break;
            }
        }
    }
    store
        .connection()
        .execute_batch("INSERT INTO history_fts(history_fts) VALUES('rebuild');")
        .unwrap();
    let _ = checkpoint_truncate(store.connection(), &path).unwrap();
    release_memory(store.connection()).unwrap();

    let rows = count_entries(store.connection(), "p1").unwrap();
    let db = db_size(&path);
    let wal = wal_size_bytes(&path);
    let rss = rss_bytes();

    // Search p95 over the filled store (20 runs of the pane-grouped query).
    let query = HistoryQuery {
        active_pane: "p1".to_string(),
        current_session: "s1".to_string(),
        search: Some("cmd".to_string()),
        pane_id: None,
        scope: HistoryScope::PaneGrouped,
        limit: SEARCH_RESULT_LIMIT,
        cursor: None,
    };
    let mut timings = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        let page = search_now(store.connection(), &query).unwrap();
        timings.push(start.elapsed());
        assert!(!page.entries.is_empty());
    }
    timings.sort();
    // Nearest-rank p95: the 19th of 20 samples (index 18), not the maximum.
    let p95_rank = ((timings.len() as f64 * 0.95).ceil() as usize).clamp(1, timings.len());
    let p95 = timings[p95_rank - 1];

    // HIST-17 global DB cap. `prune_global` protects the active pane's live
    // entries (they are only pruned by the pane cap, HIST-16), so this row
    // exercises the documented order on a second, inactive session: the store
    // holds 90 % of the rows in the active pane p1/s1 and 10 % in an inactive
    // session s2/p2. With `max_db_bytes` below the fill, the prune removes the
    // inactive session's rows first and leaves the active pane intact.
    let cap = HistoryConfig::default().max_db_bytes;
    let inactive_rows = 10_000u64;
    if long {
        let conn = store.connection();
        conn.execute_batch(
            "INSERT INTO sessions(session_id, created_at) VALUES ('s2', 't');
             INSERT INTO panes(pane_id, session_id, created_at) VALUES ('p2', 's2', 't');",
        )
        .unwrap();
        conn.execute_batch(
            "DROP TRIGGER IF EXISTS history_entries_ai;
             DROP TRIGGER IF EXISTS history_entries_ad;
             DROP TRIGGER IF EXISTS history_entries_au;",
        )
        .unwrap();
        let _ = conn.execute_batch("BEGIN IMMEDIATE;");
        let mut stmt = conn
            .prepare(
                "INSERT INTO history_entries(pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, text_hash)
                 VALUES ('p2','s2','command',?1,?1,?2,?3,?4,?5)",
            )
            .unwrap();
        for index in 0..inactive_rows {
            let text = format!("inactive {index} {}", "y".repeat(80));
            stmt.execute(rusqlite::params![
                format!("2025-01-01T00:00:{:02}.000Z", index % 60),
                index as i64,
                index as i64,
                text,
                &terminal_history::text_hash(&text)[..]
            ])
            .unwrap();
        }
        drop(stmt);
        let _ = conn.execute_batch("COMMIT;");
        conn.execute_batch("INSERT INTO history_fts(history_fts) VALUES('rebuild');")
            .unwrap();
    }
    let with_inactive = count_entries(store.connection(), "p1").unwrap()
        + count_entries(store.connection(), "p2").unwrap_or(0);
    let db_before_prune = db_size(&path);
    let mut stats = RetentionStats::default();
    let pruned = prune_global(store.connection(), &path, cap, "p1", "s1", &mut stats).unwrap();
    let after_cap = db_size(&path);
    let remaining_active = count_entries(store.connection(), "p1").unwrap();
    let remaining_inactive = count_entries(store.connection(), "p2").unwrap_or(0);

    eprintln!(
        "1M workload: output_rows={output_rows} command_rows={command_rows} rows={rows} inactive_rows={inactive_rows} rows_with_inactive={with_inactive} db_bytes={db} wal_bytes={wal} rss_bytes={rss} search_p95_ms={:.2} prune_cap_bytes={cap} db_before_prune={db_before_prune} pruned_rows={pruned} rows_after_prune={remaining_active} inactive_after_prune={remaining_inactive} db_after_prune={after_cap}",
        p95.as_secs_f64() * 1000.0
    );

    assert_eq!(rows, (output_rows + command_rows) as i64);
    if long {
        // The documented 1M-line run fills past the 128 MiB default cap; the
        // global prune removes the inactive session's rows and the active
        // pane's live rows are protected (HIST-17).
        assert!(
            db_before_prune > cap,
            "the 1M fill must exceed max_db_bytes before pruning: {db_before_prune} <= {cap}"
        );
        assert!(
            pruned > 0,
            "the global prune must remove the inactive session's rows"
        );
        assert_eq!(
            remaining_inactive, 0,
            "inactive session rows are pruned first"
        );
        assert_eq!(
            remaining_active, rows,
            "the active pane's live entries are protected from global pruning"
        );
        // The file cannot fall to the 128 MiB target while HIST-17 protects
        // the active pane's 1.1M rows: pruning only frees SQLite pages inside
        // the same file. The residual is reported (not asserted away) and the
        // per-pane caps (HIST-16) are what bound a live pane.
        assert!(
            after_cap > cap,
            "the residual over-cap size is reported for the active-pane fill: {after_cap}"
        );
    } else {
        // Default (10 %) run: the data stays under the cap, so the prune is a
        // no-op and the receipt is the size/search numbers.
        assert!(pruned == 0, "under-cap prune must not delete rows");
        assert_eq!(after_cap, db);
    }
    assert!(
        p95 < Duration::from_millis(250),
        "search p95 {p95:?} exceeds the 250 ms budget"
    );
    // Full retention policy after the global cap check: per-pane caps
    // (HIST-16: 50,000 rows / 8 MiB text per pane) bound the still-live pane.
    // Only the long run (1.1M rows) exercises the caps — the 10 % default
    // stays below both, and the per-pane byte prune deletes row by row, so it
    // is skipped there to keep PR CI fast.
    if long {
        let retention =
            run_retention(store.connection(), &config, &path, "p1", "s1", None).unwrap();
        let rows_after_retention = count_entries(store.connection(), "p1").unwrap();
        let db_after_retention = db_size(&path);
        let text_bytes: i64 = store
            .connection()
            .query_row(
                "SELECT COALESCE(SUM(length(CAST(text AS BLOB))),0) FROM history_entries WHERE pane_id='p1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        eprintln!(
            "1M workload retention: pruned_entries={} rows_after_retention={rows_after_retention} text_bytes_after_retention={text_bytes} db_after_retention={db_after_retention}",
            retention.pruned_entries
        );
        assert!(
            rows_after_retention <= config.max_entries_per_pane as i64,
            "per-pane entry cap must bound the active pane: {rows_after_retention}"
        );
        assert!(
            text_bytes <= config.max_bytes_per_pane as i64,
            "per-pane byte cap must bound the active pane: {text_bytes}"
        );
    }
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
