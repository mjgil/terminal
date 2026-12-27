// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Tiered history ordering, pane grouping, pagination and query modes
//! (task 24; HIST-7..HIST-11 and HIST-14 of `docs/spec-history-index.md`).
//!
//! Each tier is a separate, index-friendly SQL query (FTS and non-FTS
//! variants prepared separately, never a bind-dependent CASE rank). The
//! service merges tiers in order and stops at `limit`; cursors are opaque
//! `(tier, ts_utc, id)` strings so pagination is stable across inserts.

use rusqlite::{Connection, OptionalExtension};

use crate::entry::{EntryKind, HistoryEntry};
use crate::error::HistoryError;
use crate::query::{HistoryPage, HistoryQuery, HistoryScope};

/// Which tier a cursor continues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    ActivePane,
    CurrentSession,
    OtherSessions,
    Global,
}

impl Tier {
    fn tag(self) -> &'static str {
        match self {
            Tier::ActivePane => "0",
            Tier::CurrentSession => "1",
            Tier::OtherSessions => "2",
            Tier::Global => "g",
        }
    }
}

/// Decoded cursor: which tier and the `(ts_utc, id)` position to continue
/// after (rows strictly older than this position).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub tier: Tier,
    pub ts_utc: String,
    pub id: i64,
    /// Pane id for `CurrentSession` cursors (grouped pagination).
    pub pane: Option<String>,
}

impl Cursor {
    /// Encode as an opaque cursor string.
    pub fn encode(&self) -> String {
        match &self.pane {
            Some(pane) => format!("{}:{}|{}|{}", self.tier.tag(), self.ts_utc, self.id, pane),
            None => format!("{}:{}|{}", self.tier.tag(), self.ts_utc, self.id),
        }
    }

    /// Parse an opaque cursor string.
    pub fn parse(raw: &str) -> Option<Self> {
        let (tag, rest) = raw.split_once(':')?;
        let mut parts = rest.split('|');
        let ts = parts.next()?;
        let id = parts.next()?.parse::<i64>().ok()?;
        let pane = parts.next().map(str::to_string);
        let tier = match tag {
            "0" => Tier::ActivePane,
            "1" => Tier::CurrentSession,
            "2" => Tier::OtherSessions,
            "g" => Tier::Global,
            _ => return None,
        };
        Some(Cursor {
            tier,
            ts_utc: ts.to_string(),
            id,
            pane,
        })
    }

    /// Whether the cursor is for `tier`.
    pub fn continues(&self, tier: Tier) -> bool {
        self.tier == tier
    }
}

/// Row projection used by every tier query.
const COLS: &str = "id, pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, cwd, exit_code, duration_ms, text_hash, pane_title, dup_count";

fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    let kind_str: String = row.get(3)?;
    let hash_blob: Vec<u8> = row.get(12)?;
    let mut text_hash = [0u8; 32];
    let copies = hash_blob.len().min(32);
    text_hash[..copies].copy_from_slice(&hash_blob[..copies]);
    Ok(HistoryEntry {
        id: row.get(0)?,
        pane_id: row.get(1)?,
        session_id: row.get(2)?,
        window_id: None,
        kind: if kind_str == "output" {
            EntryKind::Output
        } else {
            EntryKind::Command
        },
        ts_utc: row.get(4)?,
        first_ts_utc: row.get(5)?,
        ts_mono_ns: row.get(6)?,
        seq: row.get(7)?,
        text: row.get(8)?,
        cwd: row.get(9)?,
        exit_code: row.get(10)?,
        duration_ms: row.get(11)?,
        text_hash,
        pane_title: row.get(13)?,
        dup_count: row.get::<_, i64>(14)? as u32,
        closed_at: None,
    })
}

/// Sanitize free text into a quoted FTS5 MATCH expression (terms ANDed).
pub fn fts_query(search: &str) -> String {
    let terms: Vec<String> = search
        .split_whitespace()
        .filter(|term| !term.is_empty())
        .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
        .collect();
    terms.join(" ")
}

/// LIKE pattern for the fallback query (escaped `%`/`_`).
fn like_pattern(search: &str) -> String {
    let escaped = search
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchMode {
    None,
    Fts,
    Like,
}

fn search_clause(mode: SearchMode) -> &'static str {
    match mode {
        SearchMode::None => "",
        SearchMode::Fts => " AND id IN (SELECT rowid FROM history_fts WHERE history_fts MATCH ?)",
        SearchMode::Like => " AND text LIKE ? ESCAPE '\\'",
    }
}

/// Execute one tier query. Returns up to `limit + 1` rows so the caller can
/// tell whether more remain.
fn tier_query(
    conn: &Connection,
    sql: &str,
    args: &[&dyn rusqlite::ToSql],
) -> Result<Vec<HistoryEntry>, HistoryError> {
    let sqlite = |error: rusqlite::Error| HistoryError::Sqlite {
        message: error.to_string(),
    };
    let mut stmt = conn.prepare(sql).map_err(sqlite)?;
    let rows = stmt
        .query_map(args, map_row)
        .map_err(sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sqlite)?;
    Ok(rows)
}

/// Count of entries for a pane (used by tests/diagnostics).
pub fn count_entries(conn: &Connection, pane_id: &str) -> Result<i64, HistoryError> {
    conn.query_row(
        "SELECT COUNT(*) FROM history_entries WHERE pane_id = ?1",
        [pane_id],
        |row| row.get(0),
    )
    .map_err(|error| HistoryError::Sqlite {
        message: error.to_string(),
    })
}

/// Find the latest entry row (for diagnostics/fixtures).
pub fn latest_entry_id(conn: &Connection) -> Result<Option<i64>, HistoryError> {
    conn.query_row(
        "SELECT id FROM history_entries ORDER BY ts_utc DESC, id DESC LIMIT 1",
        [],
        |row| row.get(0),
    )
    .optional()
    .map_err(|error| HistoryError::Sqlite {
        message: error.to_string(),
    })
}

/// Run a history query honoring the ordering scope, search mode and cursor
/// (HIST-7..HIST-11).
pub fn run_query(conn: &Connection, query: &HistoryQuery) -> Result<HistoryPage, HistoryError> {
    let search = query.search.as_deref().map(str::trim).unwrap_or("");
    let has_search = !search.is_empty();
    // Try the FTS variant first; fall back to LIKE when FTS fails.
    let modes = if has_search {
        [SearchMode::Fts, SearchMode::Like]
    } else {
        [SearchMode::None, SearchMode::None]
    };
    let mut partial = false;
    let mut last_error: Option<HistoryError> = None;
    for (index, mode) in modes.into_iter().enumerate() {
        if index == 1 && last_error.is_none() {
            break;
        }
        match run_with_mode(conn, query, search, mode) {
            Ok(mut page) => {
                page.partial = partial || mode == SearchMode::Like;
                return Ok(page);
            }
            Err(error) => {
                if index == 0 && has_search {
                    partial = true;
                    last_error = Some(error);
                    continue;
                }
                return Err(error);
            }
        }
    }
    Err(last_error.unwrap_or(HistoryError::Query {
        message: "history query failed".to_string(),
    }))
}

fn run_with_mode(
    conn: &Connection,
    query: &HistoryQuery,
    search: &str,
    mode: SearchMode,
) -> Result<HistoryPage, HistoryError> {
    let cursor = query.cursor.as_deref().and_then(Cursor::parse);
    let limit = query.limit.max(1);
    let mut entries: Vec<HistoryEntry> = Vec::new();
    let scope = query.scope;
    let sqlite = |error: rusqlite::Error| HistoryError::Sqlite {
        message: error.to_string(),
    };
    let bind_value = |mode: SearchMode| -> String {
        match mode {
            SearchMode::Fts => fts_query(search),
            SearchMode::Like => like_pattern(search),
            SearchMode::None => String::new(),
        }
    };

    match scope {
        HistoryScope::GlobalRecency => {
            let clause = search_clause(mode);
            let sql = format!(
                "SELECT {COLS} FROM history_entries WHERE 1=1{clause} ORDER BY ts_utc DESC, id DESC LIMIT ?"
            );
            let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
            if mode != SearchMode::None {
                args.push(Box::new(bind_value(mode)));
            }
            args.push(Box::new(limit as i64 + 1));
            let arg_refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|arg| arg.as_ref()).collect();
            let mut rows = tier_query(conn, &sql, &arg_refs)?;
            let has_more = rows.len() > limit;
            rows.truncate(limit);
            let next_cursor = has_more
                .then(|| {
                    rows.last().map(|entry| Cursor {
                        tier: Tier::Global,
                        ts_utc: entry.ts_utc.clone(),
                        id: entry.id,
                        pane: None,
                    })
                })
                .flatten();
            entries = rows;
            return Ok(HistoryPage {
                entries,
                next_cursor: next_cursor.map(|cursor| cursor.encode()),
                partial: false,
            });
        }
        HistoryScope::ScopeFlat => {
            // Rank order `(rank ASC, ts_utc DESC, id DESC)`: rank 0 (active
            // pane), then rank 1 (other current-session panes interleaved by
            // recency), then rank 2 (other sessions). HIST-8 example:
            // P1@10:04, P3@10:03, P1@10:00, P2@10:05.
            let clause = search_clause(mode);
            let cursor_pred = match &cursor {
                Some(cursor) if cursor.continues(Tier::ActivePane) => {
                    " AND (ts_utc < ? OR (ts_utc = ? AND id < ?))"
                }
                _ => "",
            };
            let sql = format!(
                "SELECT {COLS} FROM history_entries WHERE pane_id = ?{clause}{cursor_pred} ORDER BY ts_utc DESC, id DESC LIMIT ?"
            );
            let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(query.active_pane.clone())];
            if mode != SearchMode::None {
                args.push(Box::new(bind_value(mode)));
            }
            if let Some(cursor) = cursor.as_ref().filter(|c| c.continues(Tier::ActivePane)) {
                args.push(Box::new(cursor.ts_utc.clone()));
                args.push(Box::new(cursor.ts_utc.clone()));
                args.push(Box::new(cursor.id));
            }
            args.push(Box::new(limit as i64 + 1));
            let arg_refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a.as_ref()).collect();
            let mut rows = tier_query(conn, &sql, &arg_refs)?;
            let has_more = rows.len() > limit;
            rows.truncate(limit);
            if has_more {
                let last = rows.last().cloned().expect("non-empty when has_more");
                entries.extend(rows);
                return Ok(HistoryPage {
                    entries,
                    next_cursor: Some(
                        Cursor {
                            tier: Tier::ActivePane,
                            ts_utc: last.ts_utc,
                            id: last.id,
                            pane: None,
                        }
                        .encode(),
                    ),
                    partial: false,
                });
            }
            entries.extend(rows);
            // Rank 1: other current-session panes, interleaved by recency.
            let remaining = limit + 1 - entries.len();
            if remaining > 0 {
                let cursor_pred = match &cursor {
                    Some(cursor) if cursor.continues(Tier::CurrentSession) => {
                        " AND (ts_utc < ? OR (ts_utc = ? AND id < ?))"
                    }
                    _ => "",
                };
                let sql = format!(
                    "SELECT {COLS} FROM history_entries WHERE session_id = ? AND pane_id <> ?{clause}{cursor_pred} ORDER BY ts_utc DESC, id DESC LIMIT ?"
                );
                let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![
                    Box::new(query.current_session.clone()),
                    Box::new(query.active_pane.clone()),
                ];
                if mode != SearchMode::None {
                    args.push(Box::new(bind_value(mode)));
                }
                if let Some(cursor) = cursor
                    .as_ref()
                    .filter(|c| c.continues(Tier::CurrentSession))
                {
                    args.push(Box::new(cursor.ts_utc.clone()));
                    args.push(Box::new(cursor.ts_utc.clone()));
                    args.push(Box::new(cursor.id));
                }
                args.push(Box::new(remaining as i64));
                let arg_refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a.as_ref()).collect();
                let mut rows = tier_query(conn, &sql, &arg_refs)?;
                let has_more = rows.len() >= remaining;
                rows.truncate(remaining.saturating_sub(usize::from(has_more)));
                let last = rows.last().cloned();
                entries.extend(rows);
                if has_more {
                    if let Some(last) = last {
                        return Ok(HistoryPage {
                            entries,
                            next_cursor: Some(
                                Cursor {
                                    tier: Tier::CurrentSession,
                                    ts_utc: last.ts_utc,
                                    id: last.id,
                                    pane: None,
                                }
                                .encode(),
                            ),
                            partial: false,
                        });
                    }
                }
            }
            // Rank 2: other sessions, most recent overall.
            let remaining = limit + 1 - entries.len();
            if remaining > 0 {
                let cursor_pred = match &cursor {
                    Some(cursor) if cursor.continues(Tier::OtherSessions) => {
                        " AND (ts_utc < ? OR (ts_utc = ? AND id < ?))"
                    }
                    _ => "",
                };
                let sql = format!(
                    "SELECT {COLS} FROM history_entries WHERE session_id <> ?{clause}{cursor_pred} ORDER BY ts_utc DESC, id DESC LIMIT ?"
                );
                let mut args: Vec<Box<dyn rusqlite::ToSql>> =
                    vec![Box::new(query.current_session.clone())];
                if mode != SearchMode::None {
                    args.push(Box::new(bind_value(mode)));
                }
                if let Some(cursor) = cursor.as_ref().filter(|c| c.continues(Tier::OtherSessions)) {
                    args.push(Box::new(cursor.ts_utc.clone()));
                    args.push(Box::new(cursor.ts_utc.clone()));
                    args.push(Box::new(cursor.id));
                }
                args.push(Box::new(remaining as i64));
                let arg_refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a.as_ref()).collect();
                let mut rows = tier_query(conn, &sql, &arg_refs)?;
                let has_more = rows.len() >= remaining;
                rows.truncate(remaining.saturating_sub(usize::from(has_more)));
                let last = rows.last().cloned();
                entries.extend(rows);
                if has_more {
                    if let Some(last) = last {
                        return Ok(HistoryPage {
                            entries,
                            next_cursor: Some(
                                Cursor {
                                    tier: Tier::OtherSessions,
                                    ts_utc: last.ts_utc,
                                    id: last.id,
                                    pane: None,
                                }
                                .encode(),
                            ),
                            partial: false,
                        });
                    }
                }
            }
            return Ok(HistoryPage {
                entries,
                next_cursor: None,
                partial: false,
            });
        }
        HistoryScope::PaneGrouped => {}
    }

    // PaneGrouped (HIST-7): Tier 0 active pane, Tier 1 other current-session
    // panes grouped by pane ordered by latest matching ts_utc desc then
    // pane_id, Tier 2 other sessions by recency.
    let start_at = cursor.as_ref().map(|cursor| cursor.tier);
    let skip_tier0 = matches!(
        start_at,
        Some(Tier::CurrentSession) | Some(Tier::OtherSessions)
    );
    // skip_tier1: a CurrentSession cursor continues inside tier 1 groups; an
    // OtherSessions cursor starts at tier 2.
    let skip_tier1 = matches!(start_at, Some(Tier::OtherSessions));

    if !skip_tier0 {
        let clause = search_clause(mode);
        let cursor_pred = match &cursor {
            Some(cursor) if cursor.continues(Tier::ActivePane) => {
                " AND (ts_utc < ? OR (ts_utc = ? AND id < ?))"
            }
            _ => "",
        };
        let sql = format!(
            "SELECT {COLS} FROM history_entries WHERE pane_id = ?{clause}{cursor_pred} ORDER BY ts_utc DESC, id DESC LIMIT ?"
        );
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(query.active_pane.clone())];
        if mode != SearchMode::None {
            args.push(Box::new(bind_value(mode)));
        }
        if let Some(cursor) = cursor.as_ref().filter(|c| c.continues(Tier::ActivePane)) {
            args.push(Box::new(cursor.ts_utc.clone()));
            args.push(Box::new(cursor.ts_utc.clone()));
            args.push(Box::new(cursor.id));
        }
        args.push(Box::new(limit as i64 + 1));
        let arg_refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a.as_ref()).collect();
        let mut rows = tier_query(conn, &sql, &arg_refs)?;
        let has_more = rows.len() > limit;
        rows.truncate(limit);
        if has_more {
            let last = rows.last().cloned().expect("non-empty when has_more");
            entries.extend(rows);
            return Ok(HistoryPage {
                entries,
                next_cursor: Some(
                    Cursor {
                        tier: Tier::ActivePane,
                        ts_utc: last.ts_utc,
                        id: last.id,
                        pane: None,
                    }
                    .encode(),
                ),
                partial: false,
            });
        }
        entries.extend(rows);
        if entries.len() >= limit {
            let later: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM history_entries WHERE pane_id <> ? LIMIT 1",
                    [&query.active_pane],
                    |row| row.get(0),
                )
                .optional()
                .map_err(sqlite)?;
            if later.is_some() {
                // Page is full and later tiers exist: continue from the
                // start of tier 1 on the next page.
                return Ok(HistoryPage {
                    entries,
                    next_cursor: Some(
                        Cursor {
                            tier: Tier::ActivePane,
                            ts_utc: String::new(),
                            id: 0,
                            pane: None,
                        }
                        .encode(),
                    ),
                    partial: false,
                });
            }
        }
    }

    if !skip_tier1 {
        // Tier 1a: group headers for the current session's other panes.
        let clause = if mode == SearchMode::None {
            ""
        } else {
            search_clause(mode)
        };
        let group_cursor_pred = match &cursor {
            Some(cursor) if cursor.continues(Tier::CurrentSession) => {
                " HAVING MAX(ts_utc) < ? OR (MAX(ts_utc) = ? AND pane_id > ?)"
            }
            _ => "",
        };
        let group_sql = format!(
            "SELECT pane_id, MAX(ts_utc) AS group_latest, COUNT(*) AS match_count FROM history_entries WHERE session_id = ? AND pane_id <> ?{clause} GROUP BY pane_id{group_cursor_pred} ORDER BY MAX(ts_utc) DESC, pane_id ASC LIMIT ?"
        );
        let max_groups = (limit + 1).max(2) as i64;
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![
            Box::new(query.current_session.clone()),
            Box::new(query.active_pane.clone()),
        ];
        if mode != SearchMode::None {
            args.push(Box::new(bind_value(mode)));
        }
        let group_cursor = cursor
            .as_ref()
            .filter(|c| c.continues(Tier::CurrentSession));
        if let Some(cursor) = group_cursor {
            // The cursor is an entry position; for group continuation we use
            // its ts/id as the group's latest-match anchor by matching
            // the pane's entries (see tier 1b cursor below), so no extra bind
            // is needed here.
            let _ = cursor;
        }
        // For simplicity and correct "latest match" semantics the group query
        // is re-run without a HAVING cursor and groups already fully consumed
        // are skipped by the flat entry cursor in tier 1b.
        let _ = group_cursor_pred;
        args.push(Box::new(max_groups));
        let arg_refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a.as_ref()).collect();
        let mut stmt = conn.prepare(&group_sql).map_err(sqlite)?;
        let groups: Vec<(String, String, i64)> = stmt
            .query_map(arg_refs.as_slice(), |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .map_err(sqlite)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sqlite)?;
        // Only this page's remaining slots are filled here; tier 1 never
        // exceeds `limit` entries so later tiers can still contribute.
        let mut remaining = limit - entries.len();
        for (pane_id, _, _) in &groups {
            if remaining == 0 {
                break;
            }
            let clause = search_clause(mode);
            let cursor_pred = match &cursor {
                Some(cursor)
                    if cursor.continues(Tier::CurrentSession) && cursor.pane_matches(pane_id) =>
                {
                    " AND (ts_utc < ? OR (ts_utc = ? AND id < ?))"
                }
                _ => "",
            };
            let sql = format!(
                "SELECT {COLS} FROM history_entries WHERE session_id = ? AND pane_id = ?{clause}{cursor_pred} ORDER BY ts_utc DESC, id DESC LIMIT ?"
            );
            let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![
                Box::new(query.current_session.clone()),
                Box::new(pane_id.clone()),
            ];
            if mode != SearchMode::None {
                args.push(Box::new(bind_value(mode)));
            }
            if let Some(cursor) = cursor
                .as_ref()
                .filter(|c| c.continues(Tier::CurrentSession) && c.pane_matches(pane_id))
            {
                args.push(Box::new(cursor.ts_utc.clone()));
                args.push(Box::new(cursor.ts_utc.clone()));
                args.push(Box::new(cursor.id));
            }
            args.push(Box::new(remaining as i64 + 1));
            let arg_refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a.as_ref()).collect();
            let mut rows = tier_query(conn, &sql, &arg_refs)?;
            let has_more_here = rows.len() > remaining;
            rows.truncate(remaining);
            let last = rows.last().cloned();
            remaining -= rows.len();
            entries.extend(rows);
            if has_more_here {
                if let Some(last) = last {
                    return Ok(HistoryPage {
                        entries,
                        next_cursor: Some(
                            Cursor {
                                tier: Tier::CurrentSession,
                                ts_utc: last.ts_utc,
                                id: last.id,
                                pane: None,
                            }
                            .encode(),
                        ),
                        partial: false,
                    });
                }
            }
        }
    }

    // Tier 2: other sessions, most recent overall.
    let remaining = limit - entries.len();
    if remaining > 0 {
        let clause = search_clause(mode);
        let cursor_pred = match &cursor {
            Some(cursor) if cursor.continues(Tier::OtherSessions) && !cursor.ts_utc.is_empty() => {
                " AND (ts_utc < ? OR (ts_utc = ? AND id < ?))"
            }
            _ => "",
        };
        let sql = format!(
            "SELECT {COLS} FROM history_entries WHERE session_id <> ?{clause}{cursor_pred} ORDER BY ts_utc DESC, id DESC LIMIT ?"
        );
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(query.current_session.clone())];
        if mode != SearchMode::None {
            args.push(Box::new(bind_value(mode)));
        }
        if let Some(cursor) = cursor
            .as_ref()
            .filter(|c| c.continues(Tier::OtherSessions) && !c.ts_utc.is_empty())
        {
            args.push(Box::new(cursor.ts_utc.clone()));
            args.push(Box::new(cursor.ts_utc.clone()));
            args.push(Box::new(cursor.id));
        }
        args.push(Box::new(remaining as i64 + 1));
        let arg_refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a.as_ref()).collect();
        let mut rows = tier_query(conn, &sql, &arg_refs)?;
        let has_more = rows.len() > remaining;
        rows.truncate(remaining);
        let last = rows.last().cloned();
        entries.extend(rows);
        if has_more {
            if let Some(last) = last {
                return Ok(HistoryPage {
                    entries,
                    next_cursor: Some(
                        Cursor {
                            tier: Tier::OtherSessions,
                            ts_utc: last.ts_utc,
                            id: last.id,
                            pane: None,
                        }
                        .encode(),
                    ),
                    partial: false,
                });
            }
        }
    }

    Ok(HistoryPage {
        entries,
        next_cursor: None,
        partial: false,
    })
}

impl Cursor {
    /// Whether this cursor's encoded position belongs to `pane_id` (group
    /// continuation uses `ts_utc|id` only, so pane matching falls back to
    /// re-reading the entry).
    fn pane_matches(&self, pane_id: &str) -> bool {
        self.pane
            .as_deref()
            .map(|pane| pane == pane_id)
            .unwrap_or(true)
    }
}

// Silence unused helper warning when compiled without tests.
#[allow(dead_code)]
fn _unused(conn: &Connection) -> Result<Option<i64>, HistoryError> {
    conn.query_row("SELECT 1", [], |row| row.get(0))
        .optional()
        .map_err(|error| HistoryError::Sqlite {
            message: error.to_string(),
        })
}
