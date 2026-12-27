// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Storage-format documentation verification (task 47): the documented
//! `history.sqlite3` schema objects, PRAGMAs and procedures match a live
//! database; the migration/reset/clear procedure runs end to end on a
//! fixture DB; FTS trigger integrity holds.

use terminal_history::{
    checkpoint_truncate, clear_history, HistoryConfig, HistoryStore, SCHEMA_VERSION,
};

fn doc() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/storage-format.md"),
    )
    .expect("read docs/storage-format.md")
}

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-history-format-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("history.sqlite3")
}

#[test]
fn documented_schema_objects_exist_in_a_live_database() {
    let path = temp_db("objects");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let conn = store.connection();
    let mut stmt = conn
        .prepare("SELECT type, name FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name")
        .unwrap();
    let objects: Vec<(String, String)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let document = doc();
    for (kind, name) in &objects {
        // FTS5 internal shadow tables (history_fts_*) are created by SQLite
        // itself; document the app-owned objects and the FTS table itself.
        if name.starts_with("history_fts_") {
            assert!(document.contains("`history_fts`"));
            continue;
        }
        assert!(
            document.contains(&format!("`{name}`")),
            "storage-format.md does not document {kind} `{name}`"
        );
    }
    // The documented objects all exist.
    for expected in [
        "sessions",
        "panes",
        "history_entries",
        "history_fts",
        "idx_entries_ts",
        "idx_entries_pane_ts",
        "idx_entries_session_pane_ts",
        "idx_entries_hash",
        "history_entries_ai",
        "history_entries_ad",
        "history_entries_au",
    ] {
        assert!(
            objects.iter().any(|(_, name)| name == expected),
            "live DB missing {expected}"
        );
        assert!(document.contains(&format!("`{expected}`")));
    }
    // PRAGMA values documented in the file match the live connection.
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert!(mode.eq_ignore_ascii_case("wal"));
    assert!(document.contains("journal_mode = WAL"));
    assert_eq!(
        conn.query_row::<i64, _, _>("PRAGMA cache_size", [], |r| r.get(0))
            .unwrap(),
        -8192
    );
    assert!(document.contains("cache_size = -8192"));
    assert_eq!(
        conn.query_row::<i64, _, _>("PRAGMA wal_autocheckpoint", [], |r| r.get(0))
            .unwrap(),
        500
    );
    assert!(document.contains("wal_autocheckpoint = 500"));
    assert_eq!(
        conn.query_row::<i64, _, _>("PRAGMA mmap_size", [], |r| r.get(0))
            .unwrap(),
        0
    );
    assert!(document.contains("mmap_size = 0"));
    assert_eq!(
        conn.query_row::<i64, _, _>("PRAGMA user_version", [], |r| r.get(0))
            .unwrap(),
        SCHEMA_VERSION
    );
    assert!(document.contains("SCHEMA_VERSION"));
}

#[test]
fn trigger_integrity_and_migration_reset_clear_procedure_on_fixture() {
    let path = temp_db("procedure");
    {
        let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
        let conn = store.connection();
        conn.execute_batch(
            "INSERT INTO sessions(session_id, created_at) VALUES ('s1', 't');
             INSERT INTO panes(pane_id, session_id, created_at) VALUES ('p1', 's1', 't');
             INSERT INTO history_entries(pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, text_hash)
             VALUES ('p1','s1','command','t','t',0,1,'procedure test',x'00');",
        )
        .unwrap();
        // Trigger integrity holds after inserts.
        conn.execute_batch("INSERT INTO history_fts(history_fts) VALUES('integrity-check');")
            .unwrap();
        let hits: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM history_fts WHERE history_fts MATCH 'procedure'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hits, 1);
        // Update/delete keep the external-content FTS in sync.
        conn.execute("UPDATE history_entries SET text = 'updated text'", [])
            .unwrap();
        conn.execute_batch("INSERT INTO history_fts(history_fts) VALUES('integrity-check');")
            .unwrap();
        // Checkpoint before backup/clear (procedure step).
        let (_, after) = checkpoint_truncate(conn, &path).unwrap();
        assert_eq!(after, 0);
    }
    // Clear the database and sidecars (reset procedure).
    assert!(clear_history(&path).unwrap());
    assert!(!path.exists());
    // Reopen: a fresh empty schema v1 database is created.
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let count: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM history_entries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);
    let version: i64 = store
        .connection()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    // Document covers the procedures, backup/export and per-OS paths.
    let document = doc();
    for needle in [
        "## Backup, export and restore",
        "clear_history",
        "quarantine_corrupt",
        "wal_checkpoint(TRUNCATE)",
        "export-layout",
        "import-layout",
        "$XDG_DATA_HOME/terminal",
        "$XDG_CONFIG_HOME/terminal",
        "0600",
        "0700",
    ] {
        assert!(
            document.contains(needle),
            "storage-format.md missing {needle}"
        );
    }
}
