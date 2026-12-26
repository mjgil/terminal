// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! History query parameters, scope and pagination types
//! (`docs/spec-history-index.md` §4).

/// Which ordering scope a query uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryScope {
    /// Pane-grouped default (HIST-7): active pane, then current-session pane
    /// groups ordered by latest match, then other sessions by recency.
    PaneGrouped,
    /// Scope-flat order `(rank ASC, ts_utc DESC, id DESC)` (HIST-8).
    ScopeFlat,
    /// Pure global recency `(ts_utc DESC, id DESC)` (HIST-11).
    GlobalRecency,
}

/// Parameters for a history query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryQuery {
    /// Active pane id (Tier 0).
    pub active_pane: String,
    /// Current session id (Tier 1).
    pub current_session: String,
    /// Optional free-text search (FTS5 with LIKE fallback).
    pub search: Option<String>,
    /// Restrict to one pane when set.
    pub pane_id: Option<String>,
    /// Ordering scope.
    pub scope: HistoryScope,
    /// Maximum entries to return.
    pub limit: usize,
    /// Opaque pagination cursor for the tier being continued.
    pub cursor: Option<String>,
}

/// One page of query results plus the cursor for the next page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryPage {
    /// Matched entries in spec order.
    pub entries: Vec<crate::HistoryEntry>,
    /// Cursor to pass for the next page, if any.
    pub next_cursor: Option<String>,
    /// Whether results came from the FTS index or the LIKE fallback.
    pub partial: bool,
}
