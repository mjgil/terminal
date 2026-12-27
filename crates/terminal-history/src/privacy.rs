// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Privacy helpers (task 27; §9 of `docs/spec-history-index.md`,
//! `docs/security-privacy.md`): default redaction/exclude policy applied
//! before hashing/storage, explicit clear/reset of the database and its WAL,
//! diagnostics that report counts only (never history text) and permission
//! checks. History is local-only; nothing here touches the network.

use std::path::Path;

use crate::capture::TextPolicy;
use crate::config::HistoryConfig;
use crate::error::HistoryError;

/// Default exclude patterns (best-effort): commands containing these markers
/// are not stored.
pub fn default_exclude_patterns() -> Vec<String> {
    vec![
        "*password=*".to_string(),
        "*PASSWORD=*".to_string(),
        "*--password*".to_string(),
        "*Bearer *".to_string(),
        "*SECRET=*".to_string(),
        "*TOKEN=*".to_string(),
        "*api_key=*".to_string(),
        "*PRIVATE KEY*".to_string(),
    ]
}

/// Default literal redactions (best-effort): replaced before hashing/storage.
pub fn default_redactions() -> Vec<(String, String)> {
    vec![
        ("--password=".to_string(), "--password=***".to_string()),
        ("Bearer ".to_string(), "Bearer ***".to_string()),
        (
            "ANTHROPIC_API_KEY=".to_string(),
            "ANTHROPIC_API_KEY=***".to_string(),
        ),
        (
            "OPENAI_API_KEY=".to_string(),
            "OPENAI_API_KEY=***".to_string(),
        ),
        ("GITHUB_TOKEN=".to_string(), "GITHUB_TOKEN=***".to_string()),
    ]
}

/// The default privacy policy applied to both command capture and (when
/// opted in) output capture, before hashing and storage.
pub fn default_policy() -> TextPolicy {
    TextPolicy {
        exclude_patterns: default_exclude_patterns(),
        redactions: default_redactions(),
    }
}

/// Default privacy-safe configuration: capture enabled, **output capture
/// off** (`store_output = false`).
pub fn default_private_config() -> HistoryConfig {
    HistoryConfig::default()
}

/// Remove the history database and its WAL/SHM sidecars (`--clear-history`).
/// Returns true when any file existed. A fresh store can be opened afterwards.
pub fn clear_history(db_path: &Path) -> Result<bool, HistoryError> {
    let mut removed = false;
    for suffix in ["", "-wal", "-shm"] {
        let mut path = db_path.as_os_str().to_os_string();
        path.push(suffix);
        let path = std::path::PathBuf::from(path);
        if path.exists() {
            std::fs::remove_file(&path).map_err(|error| HistoryError::Io {
                message: format!("remove {}: {error}", path.display()),
            })?;
            removed = true;
        }
    }
    Ok(removed)
}

/// Counts-only diagnostics: safe to log/dump without exposing any command or
/// output text (log hygiene, task 27).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryDiagnostics {
    pub entries: i64,
    pub panes: i64,
    pub sessions: i64,
    pub db_bytes: u64,
    /// Whether output capture is enabled (privacy default off).
    pub store_output: bool,
    /// Whether capture is enabled.
    pub enabled: bool,
}

impl HistoryDiagnostics {
    /// Collect counts from the database and file sizes (no text).
    pub fn collect(conn: &rusqlite::Connection, db_path: &Path, config: &HistoryConfig) -> Self {
        let count = |sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get(0)).unwrap_or(0) };
        let mut db_bytes = std::fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
        for suffix in ["-wal", "-shm"] {
            let mut side = db_path.as_os_str().to_os_string();
            side.push(suffix);
            db_bytes += std::fs::metadata(std::path::PathBuf::from(side))
                .map(|m| m.len())
                .unwrap_or(0);
        }
        Self {
            entries: count("SELECT COUNT(*) FROM history_entries"),
            panes: count("SELECT COUNT(*) FROM panes"),
            sessions: count("SELECT COUNT(*) FROM sessions"),
            db_bytes,
            store_output: config.store_output,
            enabled: config.enabled,
        }
    }

    /// Render diagnostics that contain ONLY counts and flags (no text).
    pub fn render(&self) -> String {
        format!(
            "history: enabled={} store_output={} entries={} panes={} sessions={} db_bytes={}",
            self.enabled, self.store_output, self.entries, self.panes, self.sessions, self.db_bytes
        )
    }
}

/// File/directory permission bits (unix only; `None` elsewhere or when the
/// path does not exist).
#[cfg(unix)]
pub fn unix_mode(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .ok()
        .map(|meta| meta.permissions().mode() & 0o777)
}

/// File/directory permission bits (non-unix: always `None`).
#[cfg(not(unix))]
pub fn unix_mode(_path: &Path) -> Option<u32> {
    None
}

/// Whether a string could be an error/log line carrying history text. The
/// history crate never formats entry text into `HistoryError`; this helper
/// checks a rendered error string for the given secret text (tests).
pub fn error_mentions_text(error: &HistoryError, text: &str) -> bool {
    error.to_string().contains(text)
}
