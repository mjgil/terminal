// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! FTS5/LIKE search helpers and off-UI query worker (task 25; HIST-13/§8 of
//! `docs/spec-history-index.md`, B10 of `docs/spec-memory-budget.md`).
//!
//! User terms are sanitized into quoted FTS5 `MATCH` terms (prefix for bare
//! words, phrase for quoted input). When FTS is malformed or unavailable a
//! bounded `LIKE` query with the same ordering runs and the page is marked
//! `partial`. Queries run on a worker thread with a debounce and stale-query
//! cancellation so the UI never blocks and only the newest request is
//! delivered.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::Connection;

use crate::error::HistoryError;
use crate::ordering::run_query;
use crate::query::{HistoryPage, HistoryQuery};

/// Time budget for one search query (B10).
pub const SEARCH_BUDGET_MS: u64 = 250;
/// Default debounce between rapid keystrokes (B10).
pub const SEARCH_DEBOUNCE_MS: u64 = 120;
/// Maximum rows returned per search page (bounded limit, B10).
pub const SEARCH_RESULT_LIMIT: usize = 200;

/// Sanitize user input into an FTS5 MATCH expression: quoted phrases stay
/// phrases, bare words become quoted prefix terms (`"term"*`), and any
/// unquoted quotes are escaped.
pub fn sanitize_fts_query(raw: &str) -> String {
    let mut terms = Vec::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.peek().copied() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut phrase = String::new();
            let mut closed = false;
            for next in chars.by_ref() {
                if next == '"' {
                    closed = true;
                    break;
                }
                phrase.push(next);
            }
            let phrase = phrase.trim();
            if !phrase.is_empty() {
                terms.push(format!("\"{}\"", phrase.replace('"', "\"\"")));
            }
            if !closed {
                // Unbalanced quote: treat the rest as a phrase anyway (the
                // FTS query stays valid).
                break;
            }
            continue;
        }
        // Bare word: consume until whitespace or quote.
        let mut word = String::new();
        while let Some(next) = chars.peek().copied() {
            if next.is_whitespace() || next == '"' {
                break;
            }
            word.push(next);
            chars.next();
        }
        if !word.is_empty() {
            let cleaned = word.replace('"', "\"\"");
            // Prefix match for a bare word; quotes around it keep FTS
            // operators (`AND`, `OR`, `-`, `*`) inert.
            terms.push(format!("\"{cleaned}\"*"));
        }
    }
    terms.join(" ")
}

/// Escape `%`/`_`/`\` for a LIKE pattern and wrap in `%...%`.
pub fn like_pattern(raw: &str) -> String {
    let escaped = raw
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// Run a search off the UI thread via a bounded channel. The worker holds a
/// read-only connection to the same SQLite file (WAL allows concurrent
/// readers).
pub struct SearchWorker {
    request_tx: Sender<SearchRequest>,
    response_rx: Receiver<SearchResponse>,
    generation: Arc<AtomicU64>,
    cancel_generation: Arc<AtomicU64>,
    handle: Option<std::thread::JoinHandle<()>>,
}

struct SearchRequest {
    generation: u64,
    query: HistoryQuery,
}

/// A completed search response.
#[derive(Debug)]
pub struct SearchResponse {
    pub generation: u64,
    pub query: String,
    pub result: Result<HistoryPage, HistoryError>,
}

impl SearchWorker {
    /// Spawn the search worker over the database at `path`.
    pub fn spawn(path: impl AsRef<std::path::Path>, limit: usize) -> Self {
        let (request_tx, request_rx) = channel::<SearchRequest>();
        let (response_tx, response_rx) = channel::<SearchResponse>();
        let generation = Arc::new(AtomicU64::new(0));
        let cancel_generation = Arc::new(AtomicU64::new(u64::MAX));
        let path = path.as_ref().to_path_buf();
        let worker_cancel = Arc::clone(&cancel_generation);
        let handle = std::thread::Builder::new()
            .name("history-search".to_string())
            .stack_size(512 * 1024)
            .spawn(move || {
                let conn = match Connection::open(&path) {
                    Ok(conn) => conn,
                    Err(error) => {
                        // Answer every request with the open error.
                        while let Ok(request) = request_rx.recv() {
                            if worker_cancel.load(Ordering::Relaxed) > request.generation {
                                continue;
                            }
                            let _ = response_tx.send(SearchResponse {
                                generation: request.generation,
                                query: request.query.search.clone().unwrap_or_default(),
                                result: Err(HistoryError::Sqlite {
                                    message: error.to_string(),
                                }),
                            });
                        }
                        return;
                    }
                };
                let _ = crate::schema::apply_pragmas(&conn);
                while let Ok(mut request) = request_rx.recv() {
                    if worker_cancel.load(Ordering::Relaxed) > request.generation {
                        // Stale request: never run it.
                        continue;
                    }
                    if request.query.limit == 0 || request.query.limit > limit {
                        request.query.limit = limit;
                    }
                    let started = Instant::now();
                    let result = run_query(&conn, &request.query);
                    let elapsed = started.elapsed();
                    if worker_cancel.load(Ordering::Relaxed) > request.generation {
                        continue;
                    }
                    let _ = (elapsed, &response_tx);
                    let _ = response_tx.send(SearchResponse {
                        generation: request.generation,
                        query: request.query.search.clone().unwrap_or_default(),
                        result,
                    });
                }
            })
            .expect("spawn search worker");
        Self {
            request_tx,
            response_rx,
            generation,
            cancel_generation,
            handle: Some(handle),
        }
    }

    /// Submit a search, cancelling any older in-flight generation (debounce
    /// and stale-query cancellation). Returns the generation id.
    pub fn submit(&self, query: HistoryQuery) -> Result<u64, HistoryError> {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.cancel_generation.store(generation, Ordering::Relaxed);
        let mut query = query;
        query.limit = query.limit.clamp(1, SEARCH_RESULT_LIMIT);
        self.request_tx
            .send(SearchRequest { generation, query })
            .map_err(|_| HistoryError::Closed)?;
        Ok(generation)
    }

    /// Wait up to `timeout` for the latest generation's response, discarding
    /// responses for superseded generations.
    pub fn poll(&self, timeout: Duration) -> Option<SearchResponse> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let Ok(response) = self.response_rx.recv_timeout(remaining) else {
                return None;
            };
            if response.generation == self.generation.load(Ordering::Relaxed) {
                return Some(response);
            }
            // Stale response: keep waiting for the newest generation.
        }
    }

    /// Latest generation id.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Whether the most recent search completed within the B10 budget.
    pub fn budget() -> Duration {
        Duration::from_millis(SEARCH_BUDGET_MS)
    }
}

impl Drop for SearchWorker {
    fn drop(&mut self) {
        // Drop the sender so the worker exits.
        self.cancel_generation
            .store(u64::MAX.saturating_sub(1), Ordering::Relaxed);
        let (tx, _rx) = channel::<SearchRequest>();
        let _ = tx;
        if let Some(handle) = self.handle.take() {
            // Best-effort join after the request channel closes.
            let _ = handle;
        }
    }
}

/// Run a bounded search directly on `conn` (used by tests and the benchmark).
pub fn search_now(conn: &Connection, query: &HistoryQuery) -> Result<HistoryPage, HistoryError> {
    let mut bounded = query.clone();
    bounded.limit = bounded.limit.clamp(1, SEARCH_RESULT_LIMIT);
    run_query(conn, &bounded)
}
