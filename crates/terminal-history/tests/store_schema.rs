// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! History store schema, pragmas, FTS triggers and recovery tests (task 20).

use terminal_history::{
    apply_pragmas, default_config_dir, default_db_path, default_db_path_under, ensure_schema,
    open_with_recovery, HistoryConfig, HistoryError, HistoryStore, SCHEMA_VERSION,
};

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-history-test-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("history.sqlite3")
}

#[test]
fn open_creates_schema_and_pragmas() {
    let path = temp_db("pragmas");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let conn = store.connection();
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert!(mode.eq_ignore_ascii_case("wal"), "journal_mode {mode}");
    let sync: i64 = conn
        .query_row("PRAGMA synchronous", [], |row| row.get(0))
        .unwrap();
    assert_eq!(sync, 1, "synchronous NORMAL");
    let fk: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .unwrap();
    assert_eq!(fk, 1);
    let cache: i64 = conn
        .query_row("PRAGMA cache_size", [], |row| row.get(0))
        .unwrap();
    assert_eq!(cache, -8192);
    let mmap: i64 = conn
        .query_row("PRAGMA mmap_size", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mmap, 0);
    let auto: i64 = conn
        .query_row("PRAGMA wal_autocheckpoint", [], |row| row.get(0))
        .unwrap();
    assert_eq!(auto, 500);
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type IN ('table','trigger')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(count >= 8, "expected tables/triggers, got {count}");
}

#[test]
fn fts_triggers_stay_in_sync_across_insert_update_delete() {
    let path = temp_db("fts");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let conn = store.connection();
    conn.execute_batch(
        "INSERT INTO sessions(session_id, created_at) VALUES ('s1', '2026-01-01T00:00:00.000Z');
         INSERT INTO panes(pane_id, session_id, created_at) VALUES ('p1', 's1', '2026-01-01T00:00:00.000Z');
         INSERT INTO history_entries(pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, text_hash)
         VALUES ('p1', 's1', 'command', '2026-01-01T00:00:01.000Z', '2026-01-01T00:00:01.000Z', 1, 1, 'git status', x'00');",
    )
    .unwrap();
    let hits: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM history_fts WHERE history_fts MATCH 'git'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hits, 1);
    conn.execute("UPDATE history_entries SET text = 'cargo test'", [])
        .unwrap();
    let old_hits: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM history_fts WHERE history_fts MATCH 'git'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(old_hits, 0, "update must remove the old FTS row");
    let new_hits: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM history_fts WHERE history_fts MATCH 'cargo'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(new_hits, 1);
    conn.execute("DELETE FROM history_entries", []).unwrap();
    let after_delete: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM history_fts WHERE history_fts MATCH 'cargo'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(after_delete, 0);
    conn.execute_batch("INSERT INTO history_fts(history_fts) VALUES('integrity-check');")
        .unwrap();
}

#[test]
fn foreign_keys_restrict_parent_deletes_before_entries() {
    let path = temp_db("fk");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let conn = store.connection();
    conn.execute_batch(
        "INSERT INTO sessions(session_id, created_at) VALUES ('s1', 't');
         INSERT INTO panes(pane_id, session_id, created_at) VALUES ('p1', 's1', 't');
         INSERT INTO history_entries(pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, text_hash)
         VALUES ('p1', 's1', 'command', 't', 't', 0, 1, 'ls', x'00');",
    )
    .unwrap();
    assert!(conn
        .execute("DELETE FROM panes WHERE pane_id = 'p1'", [])
        .is_err());
    assert!(conn
        .execute("DELETE FROM sessions WHERE session_id = 's1'", [])
        .is_err());
    conn.execute("DELETE FROM history_entries", []).unwrap();
    conn.execute("DELETE FROM panes", []).unwrap();
    conn.execute("DELETE FROM sessions", []).unwrap();
}

#[test]
fn newer_schema_version_is_rejected() {
    let path = temp_db("newer");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        apply_pragmas(&conn).unwrap();
        ensure_schema(&conn).unwrap();
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
    }
    let result = HistoryStore::open(&path, HistoryConfig::default());
    assert!(matches!(
        result,
        Err(HistoryError::NewerSchema {
            found: 99,
            supported: 1
        })
    ));
}

#[test]
fn corrupt_database_is_quarantined_and_fresh_store_opens() {
    let path = temp_db("corrupt");
    std::fs::write(&path, b"this is definitely not a sqlite database file").unwrap();
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let renamed = store.recovered_from.clone().expect("quarantined path");
    assert!(renamed.exists(), "corrupt file moved aside: {renamed:?}");
    let name = renamed.file_name().unwrap().to_string_lossy().to_string();
    assert!(name.contains(".corrupt-"), "renamed to {name}");
    let version: i64 = store
        .connection()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

#[test]
fn wal_truncate_runs_on_open_when_wal_exists() {
    let path = temp_db("wal");
    {
        let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
        store
            .connection()
            .execute_batch(
                "INSERT INTO sessions(session_id, created_at) VALUES ('s1', 't');
                 INSERT INTO panes(pane_id, session_id, created_at) VALUES ('p1', 's1', 't');",
            )
            .unwrap();
    }
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let rows: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM panes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1);
}

#[test]
fn per_os_path_helpers_have_expected_shape() {
    let db = default_db_path();
    assert!(db.ends_with("history.sqlite3"), "{db:?}");
    assert!(db.to_string_lossy().contains("terminal"));
    let cfg = default_config_dir();
    assert!(cfg.to_string_lossy().contains("terminal"));
    assert_eq!(
        default_db_path_under(Some("/xdg"), Some("/home/u")),
        std::path::PathBuf::from("/xdg/terminal/history.sqlite3")
    );
    let expected = if cfg!(target_os = "macos") {
        std::path::PathBuf::from("/home/u/Library/Application Support/terminal/history.sqlite3")
    } else {
        std::path::PathBuf::from("/home/u/.local/share/terminal/history.sqlite3")
    };
    assert_eq!(default_db_path_under(None, Some("/home/u")), expected);
}

#[test]
fn open_with_recovery_sets_private_file_mode_on_unix() {
    let path = temp_db("mode");
    let (_conn, recovered) = open_with_recovery(&path).unwrap();
    assert!(recovered.is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "history db must be 0600");
    }
}
