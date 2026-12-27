// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! `--clear-history` CLI tests (task 27): parsing, confirmation gate and
//! removal of the database + WAL sidecars with a fresh store afterwards.

use terminal::cli::{parse, Mode};
use terminal_history::{clear_history, HistoryConfig, HistoryStore};

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-cli-history-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("history.sqlite3")
}

#[test]
fn clear_history_flag_parses_with_and_without_confirmation() {
    let mode = parse(["--clear-history".to_string()].into_iter());
    assert!(matches!(mode, Mode::ClearHistory { confirmed: false }));
    let mode = parse(["--clear-history".to_string(), "--yes".to_string()].into_iter());
    assert!(matches!(mode, Mode::ClearHistory { confirmed: true }));
    let mode = parse(["--check".to_string()].into_iter());
    assert!(matches!(mode, Mode::Check));
    // Unconfirmed run refuses without touching the database.
    let path = temp_db("refuse");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    drop(store);
    let code = terminal::cli::run_clear_history(false);
    assert_eq!(code, 2);
    assert!(path.exists(), "refused clear must not delete the database");
    // The helper itself removes DB + WAL and allows a fresh store.
    let wal = {
        let mut p = path.as_os_str().to_os_string();
        p.push("-wal");
        std::path::PathBuf::from(p)
    };
    std::fs::write(&wal, b"wal").unwrap();
    assert!(clear_history(&path).unwrap());
    assert!(!path.exists());
    assert!(!wal.exists());
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let count: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}
