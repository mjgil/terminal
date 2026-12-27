// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! SQLite schema v1, pragmas and recovery for the history store
//! (task 20; `docs/spec-history-index.md` §5.1/§5.2, `docs/storage-format.md`).

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::error::HistoryError;

/// Schema version written to `PRAGMA user_version`.
pub const SCHEMA_VERSION: i64 = 1;

/// Full v1 schema DDL (tables, indexes, FTS5 external-content table and the
/// exact insert/delete/update triggers required by HIST-13).
pub const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS sessions (
  session_id TEXT PRIMARY KEY,
  window_id  TEXT,
  title      TEXT,
  created_at TEXT NOT NULL,
  closed_at  TEXT
);

CREATE TABLE IF NOT EXISTS panes (
  pane_id     TEXT PRIMARY KEY,
  session_id  TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE RESTRICT,
  title       TEXT,
  cwd         TEXT,
  profile     TEXT,
  created_at  TEXT NOT NULL,
  closed_at   TEXT
);

CREATE TABLE IF NOT EXISTS history_entries (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  pane_id      TEXT NOT NULL REFERENCES panes(pane_id) ON DELETE RESTRICT,
  session_id   TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE RESTRICT,
  kind         TEXT NOT NULL CHECK(kind IN ('command','output')),
  ts_utc       TEXT NOT NULL,
  first_ts_utc TEXT NOT NULL,
  ts_mono_ns   INTEGER NOT NULL,
  seq          INTEGER NOT NULL,
  text         TEXT NOT NULL,
  cwd          TEXT,
  exit_code    INTEGER,
  duration_ms  INTEGER,
  text_hash    BLOB NOT NULL,
  pane_title   TEXT,
  dup_count    INTEGER NOT NULL DEFAULT 1,
  UNIQUE(pane_id, seq)
);

CREATE INDEX IF NOT EXISTS idx_entries_ts
  ON history_entries(ts_utc DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_entries_pane_ts
  ON history_entries(pane_id, ts_utc DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_entries_session_pane_ts
  ON history_entries(session_id, pane_id, ts_utc DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_entries_hash
  ON history_entries(pane_id, kind, text_hash);

CREATE VIRTUAL TABLE IF NOT EXISTS history_fts USING fts5(
  text,
  cwd,
  pane_title,
  content='history_entries',
  content_rowid='id',
  tokenize='unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS history_entries_ai AFTER INSERT ON history_entries BEGIN
  INSERT INTO history_fts(rowid, text, cwd, pane_title)
  VALUES (new.id, new.text, new.cwd, new.pane_title);
END;

CREATE TRIGGER IF NOT EXISTS history_entries_ad AFTER DELETE ON history_entries BEGIN
  INSERT INTO history_fts(history_fts, rowid, text, cwd, pane_title)
  VALUES ('delete', old.id, old.text, old.cwd, old.pane_title);
END;

CREATE TRIGGER IF NOT EXISTS history_entries_au AFTER UPDATE ON history_entries BEGIN
  INSERT INTO history_fts(history_fts, rowid, text, cwd, pane_title)
  VALUES ('delete', old.id, old.text, old.cwd, old.pane_title);
  INSERT INTO history_fts(rowid, text, cwd, pane_title)
  VALUES (new.id, new.text, new.cwd, new.pane_title);
END;
"#;

/// Pure per-OS path selection used by [`default_db_path`] so it can be
/// tested with explicit `XDG_DATA_HOME`/`HOME` values.
pub fn default_db_path_under(xdg_data_home: Option<&str>, home: Option<&str>) -> PathBuf {
    if let Some(xdg) = xdg_data_home {
        return PathBuf::from(xdg).join("terminal").join("history.sqlite3");
    }
    if let Some(home) = home {
        if cfg!(target_os = "macos") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("terminal")
                .join("history.sqlite3");
        }
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("terminal")
            .join("history.sqlite3");
    }
    PathBuf::from("history.sqlite3")
}

/// Resolve the per-OS default history database path (HIST-15 / §5.1).
///
/// Linux: `$XDG_DATA_HOME/terminal/history.sqlite3`, else
/// `~/.local/share/terminal/history.sqlite3`.
/// macOS: `~/Library/Application Support/terminal/history.sqlite3`, unless
/// `XDG_DATA_HOME` is explicitly set.
pub fn default_db_path() -> PathBuf {
    let env = |key: &str| std::env::var_os(key).filter(|value| !value.is_empty());
    let home = env("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        if let Some(xdg) = env("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("terminal").join("history.sqlite3");
        }
        if let Some(home) = home {
            return home
                .join("Library")
                .join("Application Support")
                .join("terminal")
                .join("history.sqlite3");
        }
    } else {
        if let Some(xdg) = env("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("terminal").join("history.sqlite3");
        }
        if let Some(home) = home {
            return home
                .join(".local")
                .join("share")
                .join("terminal")
                .join("history.sqlite3");
        }
    }
    PathBuf::from("history.sqlite3")
}

/// Resolve the per-OS default config directory (§5.1).
pub fn default_config_dir() -> PathBuf {
    let env = |key: &str| std::env::var_os(key).filter(|value| !value.is_empty());
    let home = env("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        if let Some(xdg) = env("XDG_CONFIG_HOME") {
            return PathBuf::from(xdg).join("terminal");
        }
        if let Some(home) = home {
            return home
                .join("Library")
                .join("Application Support")
                .join("terminal");
        }
    } else {
        if let Some(xdg) = env("XDG_CONFIG_HOME") {
            return PathBuf::from(xdg).join("terminal");
        }
        if let Some(home) = home {
            return home.join(".config").join("terminal");
        }
    }
    PathBuf::from("terminal")
}

/// Apply the connection pragmas (HIST-15, B7): WAL, NORMAL, foreign_keys ON,
/// `cache_size = -8192` (8 MiB), `mmap_size = 0`, `wal_autocheckpoint = 500`.
pub fn apply_pragmas(conn: &Connection) -> Result<(), HistoryError> {
    let sqlite = |error: rusqlite::Error| HistoryError::Sqlite {
        message: error.to_string(),
    };
    // journal_mode returns a row: use pragma_update for the scalar ones and
    // query for WAL.
    let mode: String = conn
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .map_err(sqlite)?;
    if mode.to_lowercase() != "wal" {
        // In-memory databases cannot use WAL; keep going.
        if !mode.eq_ignore_ascii_case("memory") {
            return Err(HistoryError::Sqlite {
                message: format!("journal_mode is {mode}, expected wal"),
            });
        }
    }
    conn.execute_batch(
        "PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA cache_size = -8192;
         PRAGMA mmap_size = 0;
         PRAGMA wal_autocheckpoint = 500;",
    )
    .map_err(sqlite)?;
    Ok(())
}

/// Ensure the schema exists and `PRAGMA user_version` is current; apply
/// additive migrations and verify FTS integrity.
pub fn ensure_schema(conn: &Connection) -> Result<(), HistoryError> {
    let sqlite = |error: rusqlite::Error| HistoryError::Sqlite {
        message: error.to_string(),
    };
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(sqlite)?;
    if version > SCHEMA_VERSION {
        return Err(HistoryError::NewerSchema {
            found: version,
            supported: SCHEMA_VERSION,
        });
    }
    conn.execute_batch(SCHEMA_V1).map_err(sqlite)?;
    if version < SCHEMA_VERSION {
        conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))
            .map_err(sqlite)?;
    }
    // HIST-13: FTS integrity must hold after schema creation/migrations.
    conn.execute_batch("INSERT INTO history_fts(history_fts) VALUES('integrity-check');")
        .map_err(sqlite)?;
    Ok(())
}

/// Run a startup WAL truncate checkpoint when a WAL file is left behind
/// (HIST-15). Returns the SQLite busy/log/checkpointed row count.
pub fn truncate_wal(conn: &Connection) -> Result<(), HistoryError> {
    let sqlite = |error: rusqlite::Error| HistoryError::Sqlite {
        message: error.to_string(),
    };
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(sqlite)?;
    Ok(())
}

/// Rename a corrupt database (and its `-wal`/`-shm` sidecars) to
/// `history.sqlite3.corrupt-<unix_secs>` and let the caller open fresh
/// (HIST-15). Returns the renamed main file path.
pub fn quarantine_corrupt(path: &Path) -> Result<PathBuf, HistoryError> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut base = path.as_os_str().to_os_string();
    base.push(format!(".corrupt-{stamp}"));
    let renamed = PathBuf::from(base);
    std::fs::rename(path, &renamed).map_err(|error| HistoryError::Io {
        message: format!("rename {}: {error}", path.display()),
    })?;
    for suffix in ["-wal", "-shm"] {
        let mut side = path.as_os_str().to_os_string();
        side.push(suffix);
        let side = PathBuf::from(side);
        if side.exists() {
            let mut target = renamed.as_os_str().to_os_string();
            target.push(suffix);
            let _ = std::fs::rename(&side, PathBuf::from(target));
        }
    }
    Ok(renamed)
}

/// Open a connection at `path` applying pragmas; on a corrupt database,
/// quarantine it and open a fresh file (HIST-15: never fail startup on a
/// corrupt DB).
pub fn open_with_recovery(path: &Path) -> Result<(Connection, Option<PathBuf>), HistoryError> {
    let io = |error: std::io::Error| HistoryError::Io {
        message: error.to_string(),
    };
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(io)?;
            set_dir_mode(parent)?;
        }
    }
    let connect = |p: &Path| -> Result<Connection, HistoryError> {
        Connection::open(p).map_err(|error| HistoryError::Sqlite {
            message: error.to_string(),
        })
    };
    let conn = match connect(path) {
        Ok(conn) => conn,
        Err(_) => {
            // Opening itself failed (corrupt header): quarantine and retry
            // fresh (HIST-15).
            let renamed = quarantine_corrupt(path)?;
            let conn = connect(path)?;
            apply_pragmas(&conn)?;
            ensure_schema(&conn)?;
            set_file_mode(path)?;
            return Ok((conn, Some(renamed)));
        }
    };
    if apply_pragmas(&conn).is_err() {
        drop(conn);
        let renamed = quarantine_corrupt(path)?;
        let conn = connect(path)?;
        apply_pragmas(&conn)?;
        ensure_schema(&conn)?;
        set_file_mode(path)?;
        return Ok((conn, Some(renamed)));
    }
    match ensure_schema(&conn) {
        Ok(()) => {
            // Startup WAL truncate when a WAL sidecar is left behind.
            let mut wal = path.as_os_str().to_os_string();
            wal.push("-wal");
            if Path::new(&wal).exists() {
                truncate_wal(&conn)?;
            }
            set_file_mode(path)?;
            Ok((conn, None))
        }
        Err(HistoryError::NewerSchema { found, supported }) => {
            Err(HistoryError::NewerSchema { found, supported })
        }
        Err(_) => {
            drop(conn);
            let renamed = quarantine_corrupt(path)?;
            let conn = connect(path)?;
            apply_pragmas(&conn)?;
            ensure_schema(&conn)?;
            set_file_mode(path)?;
            Ok((conn, Some(renamed)))
        }
    }
}

#[cfg(unix)]
fn set_file_mode(path: &Path) -> Result<(), HistoryError> {
    use std::os::unix::fs::PermissionsExt;
    if path.exists() {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| {
            HistoryError::Io {
                message: format!("chmod {}: {e}", path.display()),
            }
        })?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_file_mode(_path: &Path) -> Result<(), HistoryError> {
    Ok(())
}

#[cfg(unix)]
fn set_dir_mode(path: &Path) -> Result<(), HistoryError> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(|e| {
        HistoryError::Io {
            message: format!("chmod {}: {e}", path.display()),
        }
    })
}

#[cfg(not(unix))]
fn set_dir_mode(_path: &Path) -> Result<(), HistoryError> {
    Ok(())
}
