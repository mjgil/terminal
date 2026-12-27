// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Retention, pruning, DB cap, FK-safe delete order and active protection
//! tests (task 26).

use terminal_history::{
    prune_aged, prune_global, prune_orphans, prune_pane, run_retention, HistoryConfig,
    HistoryStore, RetentionStats, RETENTION_CHUNK_ROWS,
};

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-history-retention-{}-{name}",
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
            "INSERT INTO sessions(session_id, created_at) VALUES ('s1', 't'), ('s2', 't');
             INSERT INTO panes(pane_id, session_id, created_at) VALUES ('p1', 's1', 't'), ('p2', 's2', 't');
             INSERT INTO panes(pane_id, session_id, created_at, closed_at) VALUES ('p3', 's2', 't', '2026-01-02T00:00:00.000Z');",
        )
        .unwrap();
}

fn insert(
    store: &HistoryStore,
    pane: &str,
    session: &str,
    seq: i64,
    kind: &str,
    text: &str,
    ts: &str,
) {
    store
        .connection()
        .execute(
            "INSERT INTO history_entries(pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, text_hash)
             VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, ?7, x'00')",
            rusqlite::params![pane, session, kind, ts, seq, seq, text],
        )
        .unwrap();
}

#[test]
fn per_pane_entry_cap_prunes_oldest_and_prefers_keeping_commands() {
    let path = temp_db("per-pane-entries");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    // 6 entries: 3 outputs (oldest) then 3 commands.
    for index in 0..3 {
        insert(
            &store,
            "p1",
            "s1",
            index,
            "output",
            &format!("out{index}"),
            &format!("2026-01-01T10:0{index}:00.000Z"),
        );
    }
    for index in 3..6 {
        insert(
            &store,
            "p1",
            "s1",
            index,
            "command",
            &format!("cmd{index}"),
            &format!("2026-01-01T10:0{index}:00.000Z"),
        );
    }
    let mut stats = RetentionStats::default();
    prune_pane(store.connection(), "p1", 4, 1_000_000, true, &mut stats).unwrap();
    assert_eq!(stats.pruned_entries, 2);
    // Oldest two outputs removed; newer output + all 3 commands kept.
    let remaining: Vec<(String, String)> = store
        .connection()
        .prepare("SELECT kind, text FROM history_entries ORDER BY seq")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(remaining.len(), 4);
    assert_eq!(remaining[0], ("output".to_string(), "out2".to_string()));
    assert!(
        remaining
            .iter()
            .filter(|(kind, _)| kind == "command")
            .count()
            == 3
    );

    // keep_commands=false deletes the oldest rows regardless of kind.
    let store2 = HistoryStore::open(temp_db("per-pane-no-keep"), HistoryConfig::default()).unwrap();
    seed(&store2);
    for index in 0..3 {
        insert(
            &store2,
            "p1",
            "s1",
            index,
            "output",
            &format!("out{index}"),
            &format!("2026-01-01T10:0{index}:00.000Z"),
        );
    }
    for index in 3..6 {
        insert(
            &store2,
            "p1",
            "s1",
            index,
            "command",
            &format!("cmd{index}"),
            &format!("2026-01-01T10:0{index}:00.000Z"),
        );
    }
    let mut stats2 = RetentionStats::default();
    prune_pane(store2.connection(), "p1", 4, 1_000_000, false, &mut stats2).unwrap();
    let oldest: String = store2
        .connection()
        .query_row(
            "SELECT text FROM history_entries ORDER BY seq LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(oldest, "out2", "oldest two rows removed regardless of kind");
}

#[test]
fn per_pane_byte_cap_prunes_oldest_rows_until_within_cap() {
    let path = temp_db("per-pane-bytes");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    for index in 0..5 {
        insert(
            &store,
            "p1",
            "s1",
            index,
            "command",
            &"x".repeat(100),
            &format!("2026-01-01T10:0{index}:00.000Z"),
        );
    }
    // 500 bytes total; cap 250 -> at least 3 rows pruned.
    let mut stats = RetentionStats::default();
    let deleted = prune_pane(store.connection(), "p1", 1000, 250, true, &mut stats).unwrap();
    assert!(deleted >= 3, "deleted {deleted}");
    let bytes: i64 = store
        .connection()
        .query_row("SELECT COALESCE(SUM(length(CAST(text AS BLOB))),0) FROM history_entries WHERE pane_id='p1'", [], |row| row.get(0))
        .unwrap();
    assert!(bytes <= 250, "remaining bytes {bytes}");
}

#[test]
fn global_db_cap_prunes_closed_panes_then_inactive_sessions_and_protects_active() {
    let path = temp_db("global");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    // Active pane p1 (session s1), other current-session pane p2 (s2 is
    // inactive here), closed pane p3 (s2).
    for index in 0..40 {
        insert(
            &store,
            "p1",
            "s1",
            index,
            "command",
            &format!("active {index} {}", "a".repeat(80)),
            &format!("2026-01-01T10:{:02}:00.000Z", index),
        );
    }
    for index in 0..40 {
        insert(
            &store,
            "p3",
            "s2",
            100 + index,
            "command",
            &format!("closed {index} {}", "c".repeat(80)),
            &format!("2026-01-01T11:{:02}:00.000Z", index),
        );
    }
    // Cap far below the data size forces pruning.
    let mut stats = RetentionStats::default();
    let deleted = prune_global(store.connection(), &path, 1, "p1", "s1", &mut stats).unwrap();
    assert!(deleted > 0, "global cap must prune entries");
    // Active pane entries are protected.
    let active: i64 = store
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM history_entries WHERE pane_id='p1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(active, 40, "active pane protected from global pruning");
    // Closed pane entries were pruned first.
    let closed_pane_entries: i64 = store
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM history_entries WHERE pane_id='p3'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(closed_pane_entries < 40, "closed pane pruned first");
}

#[test]
fn age_prune_removes_old_entries_from_non_active_panes() {
    let path = temp_db("aged");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    insert(
        &store,
        "p1",
        "s1",
        1,
        "command",
        "active old",
        "2020-01-01T00:00:00.000Z",
    );
    insert(
        &store,
        "p2",
        "s2",
        2,
        "command",
        "inactive old",
        "2020-01-01T00:00:00.000Z",
    );
    insert(
        &store,
        "p2",
        "s2",
        3,
        "command",
        "inactive new",
        "2026-06-01T00:00:00.000Z",
    );
    let mut stats = RetentionStats::default();
    let deleted = prune_aged(
        store.connection(),
        "2025-01-01T00:00:00.000Z",
        "p1",
        &mut stats,
    )
    .unwrap();
    assert_eq!(deleted, 1);
    let texts: Vec<String> = store
        .connection()
        .prepare("SELECT text FROM history_entries ORDER BY seq")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(texts, vec!["active old", "inactive new"]);
}

#[test]
fn orphan_panes_and_sessions_are_deleted_after_entries_in_fk_safe_order() {
    let path = temp_db("orphans");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    store
        .connection()
        .execute_batch(
            "INSERT INTO sessions(session_id, created_at, closed_at) VALUES ('s1', 't', 't'), ('s2', 't', NULL);
             INSERT INTO panes(pane_id, session_id, created_at, closed_at) VALUES ('p1', 's1', 't', 't'), ('p2', 's2', 't', 't');",
        )
        .unwrap();
    insert(
        &store,
        "p1",
        "s1",
        1,
        "command",
        "x",
        "2026-01-01T00:00:00.000Z",
    );
    // p1 still has an entry: orphan prune must not delete it (FK RESTRICT).
    let mut stats = RetentionStats::default();
    prune_orphans(store.connection(), &mut stats).unwrap();
    let panes: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM panes WHERE pane_id='p1'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(panes, 1);
    // p2 has no entries and is closed: orphan pane removed. s2 is not closed
    // so it stays; s1 is closed but still has pane p1 so it stays.
    let p2: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM panes WHERE pane_id='p2'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(p2, 0);
    assert!(stats.pruned_panes >= 1);
    // Now delete the entry and close s2; a second pass removes p1 and both
    // closed sessions.
    store
        .connection()
        .execute_batch(
            "DELETE FROM history_entries; UPDATE sessions SET closed_at='t' WHERE session_id='s2';",
        )
        .unwrap();
    prune_orphans(store.connection(), &mut stats).unwrap();
    let sessions: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(sessions, 0);
    let panes: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM panes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(panes, 0);
}

#[test]
fn chunked_delete_uses_10k_chunks_and_checkpoints() {
    assert_eq!(RETENTION_CHUNK_ROWS, 10_000);
    let path = temp_db("chunks");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    // 25 rows with an entry cap below the chunk size: at least one chunk.
    for index in 0..25 {
        insert(
            &store,
            "p1",
            "s1",
            index,
            "command",
            "row",
            &format!("2026-01-01T10:00:{:02}.000Z", index),
        );
    }
    let mut stats = RetentionStats::default();
    prune_pane(store.connection(), "p1", 20, 1_000_000, true, &mut stats).unwrap();
    assert_eq!(stats.pruned_entries, 5);
    assert!(stats.chunks >= 1);
}

#[test]
fn run_retention_composes_all_steps_and_reports_counters() {
    let path = temp_db("compose");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    seed(&store);
    for index in 0..10 {
        insert(
            &store,
            "p1",
            "s1",
            index,
            "command",
            "same text",
            &format!("2026-01-01T10:00:{:02}.000Z", index),
        );
    }
    let config = HistoryConfig {
        max_entries_per_pane: 5,
        ..HistoryConfig::default()
    };
    let stats = run_retention(store.connection(), &config, &path, "p1", "s1", None).unwrap();
    assert_eq!(stats.pruned_entries, 5);
    assert!(stats.pruned_anything());
    let remaining: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(remaining, 5);
}
