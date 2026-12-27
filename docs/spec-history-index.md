# Spec: per-pane and global history index

Status: **Implemented** (spec accepted; implementation complete, see status notes below) · Last updated: 2026-12-26 (review revision)  
Related: [Multi-pane](spec-multipane.md) · [Memory budget](spec-memory-budget.md) · [Security and privacy](security-privacy.md) · · [ADR-0002-history-storage.md](decisions/ADR-0002-history-storage.md)
[Layouts and profiles](spec-layouts-and-profiles.md) · [Architecture](architecture.md) ·
[Memory lessons from chat logs](memory-lessons-from-chat-logs.md)

---

## 1. Problem and non-goals

Users need history that works both **within a pane** and **across all panes**.
The required default ordering is:

1. **Pane first for the current session**: entries from the current session’s
   panes rank first, with the active pane first and its own history grouped ahead
   of the other panes in the current session.
2. **Then the most recent overall**: everything else (other tabs/windows/closed
   panes) follows, newest first.

Today the app has only the live **viewport** in `terminal-core` (no scrollback, no
command history, no persistence, and OSC payloads are discarded). This spec
defines the history model, storage, ordering, retention and privacy.

**Goals**
- Index two entry kinds by pane and globally:
  - **commands** (command lines entered by the user, with exit code when known), and
  - **output** (opt-in scrollback lines/screen content associated with a pane).
- Query surfaces: in-app history picker/search, per-pane history navigation, and
  global search across all panes/sessions.
- Deterministic ordering: current-session panes first (active pane first), then
  the most recent entries overall.
- Bounded memory and disk usage; survives low-memory conditions
  ([spec-memory-budget.md](spec-memory-budget.md)).

**Non-goals (v1)**
- Cross-machine sync/cloud history; team sharing.
- Full-text indexing of scrollback images/graphics or binary output.
- Replacing the shell’s own history file (`~/.bash_history`, `zsh` history);
  the terminal index is independent and can optionally import shell history later.
- Perfect command-boundary detection without shell integration (v1 uses OSC 133
  when available plus a conservative heuristic fallback).

**Privacy default (changed in review):** command capture is enabled by default
(local, redacted); **output capture is opt-in** (`history.store_output = false`
default) because arbitrary terminal output commonly contains secrets that regex
redaction cannot reliably catch.

---

## 2. Concepts and scope levels

| Term | Meaning |
| --- | --- |
| **History entry** | One persisted record: a command or a line/block of output, tied to a pane and timestamp. |
| **Pane stream** | Ordered append-only stream of entries for one `PaneId`. |
| **Session** | For ordering, the current **tab/workspace** (config `history.session_scope = "tab"` default; `"window"` optional). |
| **Current pane** | The focused pane. |
| **Global index** | All entries across all panes/sessions (open and closed). |

Hierarchy: `Window → Tab(session) → Pane → History entries`.

---

## 3. Entry model

### 3.1 Entry kinds

| Kind | Source | Fields |
| --- | --- | --- |
| `command` | OSC 133 shell integration (`A` prompt start, `C` command start, `D;exit` command end) preferred; fallback: bytes the user submits to the PTY ending in `\r`/`\n`, captured per pane and trimmed. | text (command line), cwd, exit_code (optional), duration_ms (optional), timestamp, sequence |
| `output` | Opt-in (`history.store_output = true`): completed logical lines drained from the pane’s output stream (post-VT plain text), excluding echo/alternate-screen/rewritten lines per §3.2. | text, cwd (when known), timestamp, sequence |
| `mark` (future) | User bookmark/annotation | note |

Every entry carries:

```
id            INTEGER PRIMARY KEY AUTOINCREMENT  (global monotonic)
pane_id       TEXT NOT NULL                      (stable PaneId, MP-1)
session_id    TEXT NOT NULL                      (tab/workspace ID)
window_id     TEXT                               (optional, for window scope)
kind          TEXT NOT NULL CHECK(kind IN ('command','output'))
ts_utc        TEXT NOT NULL                      (fixed-width RFC3339 UTC: YYYY-MM-DDTHH:MM:SS.sssZ)
first_ts_utc  TEXT NOT NULL                      (first occurrence for coalesced duplicates)
ts_mono_ns    INTEGER NOT NULL                   (same-pane/process ordering only)
seq           INTEGER NOT NULL                   (per-pane sequence, monotonic)
text          TEXT NOT NULL
cwd           TEXT
exit_code     INTEGER
duration_ms   INTEGER
text_hash     BLOB NOT NULL                      (32-byte SHA-256 of normalized text, §3.2)
pane_title    TEXT
dup_count     INTEGER NOT NULL DEFAULT 1
closed_at     TEXT                               (pane closed time, nullable)
```

### 3.2 Capturing rules

*(Task 22 status: `crates/terminal-history/src/output.rs` implements opt-in
output capture (`OutputCapture`, default `store_output = false`): finalized LF
lines only, echo/OSC 133 command-window suppression, CR rewrite collapsing
(`rewrite_line`), alternate-screen ignore (`set_alt_screen`), bounded partial
snapshot on idle/close, 64 KiB history-entry truncation (`prepare_output`)
without touching the display line; write-time coalescing `should_coalesce`/
`write_entry`/`InsertOutcome` updates `ts_utc`/`ts_mono_ns`/`dup_count` while
keeping `seq`/`first_ts_utc`; tests in
`crates/terminal-history/tests/output_capture.rs`.)*

*(Task 21 status: `crates/terminal-history/src/capture.rs` implements the
command-capture pipeline — `CommandCapture::on_mark` for OSC 133 `A/C/D;exit`
windows (exit code + duration), `on_submitted_line` fallback when no shell
integration is seen, `truncate_with_marker` at `command_max_bytes` (16 KiB),
`format_ts_utc` fixed-width UTC with ms, `text_hash`/`normalized_hash`
(normalized SHA-256), `TextPolicy` exclude/redaction applied before hashing
and storage, and `prepare_command` returns `None` when `enabled = false`;
tests in `crates/terminal-history/tests/capture.rs`.)*

- **HIST-1 Command capture:** prefer OSC 133 marks dispatched from
  `terminal-core`; when shell integration is not installed, capture the line(s)
  the user sends to the PTY on Enter as a `command` entry (bounded to
  `command_max_bytes = 16 KiB`; truncate with marker). OSC payload limits are
  per-class per [spec-memory-budget.md](spec-memory-budget.md) MEM-1 (do not use
  the small default OSC cap for OSC 52 clipboard).
- **HIST-2 Output capture (opt-in):** `history.store_output` defaults to
  `false`; when enabled, a **completed logical line** commits an `output` entry
  only when it is finalized by LF/newline (or a final bounded partial-line
  snapshot on pane idle/close). Rules:
  - do not store the echoed command line that duplicates a just-submitted
    command (compare against the captured command text for that pane; OSC 133
    marks give the exact command window);
  - CR-rewritten progress/prompt lines replace the current unfinished line and
    do not emit one history entry per redraw;
  - do not capture output while the pane is in alternate-screen mode
    (`?47`/`?1047`/`?1049`) so TUI frames are not indexed;
  - the 64 KiB `output_line_max_bytes` applies to the **history entry only**
    (truncated with a marker); the displayed grid line and scrollback ring are
    never truncated by this cap;
  - if `history.enabled = false`, nothing is captured.
- **HIST-3 Ordering within a pane:** `seq` increments for every raw capture event
  ever added to that pane; entries are unique by `(pane_id, seq)`. The first
  occurrence of a coalesced duplicate keeps its `seq`.
- **HIST-4 Timestamps:** store wall clock as fixed-width UTC RFC3339 with
  milliseconds (`YYYY-MM-DDTHH:MM:SS.sssZ`, lexicographically sortable) plus
  `ts_mono_ns` and `seq`. Clock changes must not reorder the same pane; global
  cross-pane ordering never uses `ts_mono_ns` (monotonic clocks differ per boot
  and process). Global tiebreak is `id DESC` (monotonic AUTOINCREMENT).
- **HIST-5 Dedup and text hash (write-time coalescing):** `text_hash` is the
  32-byte **SHA-256** of the normalized UTF-8 text: strip trailing `\r`, spaces
  and tabs, keep internal whitespace and case, reject/skip invalid UTF-8
  (already decoded by core). Dedup happens **at write time**, not in queries:
  when a new entry has the same `(pane_id, kind, text_hash)` as the last entry
  for that pane within `dedup_window_ms` (default 1000 ms), the writer updates
  that existing row (`ts_utc`/`ts_mono_ns` to the latest occurrence, `dup_count
  += 1`) instead of inserting a new row; `first_ts_utc` stays at the first
  occurrence. Rows are therefore already collapsed: counts, grouping and
  pagination are consistent. (A 1000 ms cooldown update can move a row in a
  live view; cursor pagination uses `(ts_utc, id)` state as defined in HIST-10.)
- **HIST-6 Redaction and exclusions:** apply configured regex redactions and
  `history.exclude_patterns` before hashing/storage; commands matching exclude
  patterns are not stored; output capture is off by default. Redaction is
  best-effort on arbitrary output and must be documented as such. Never
  transmit history; default local-only.

---

## 4. Ordering rules (normative)

*(Task 24 status: `crates/terminal-history/src/ordering.rs` — `run_query`
executes separate per-tier, index-friendly queries for `PaneGrouped`
(HIST-7), `ScopeFlat` (HIST-8) and `GlobalRecency` (HIST-11), with FTS5
`MATCH` variants and a `LIKE ... ESCAPE` fallback (`partial = true`), stable
`(ts_utc, id)` cursors (`Cursor`/`Tier` with an optional group pane), and
per-tier `LIMIT`; tests in `crates/terminal-history/tests/ordering.rs`
include the HIST-7/HIST-8 fixture difference and `EXPLAIN QUERY PLAN` index
assertions.)*

The default ranking implements *pane first for the current session, then the
most recent overall*. There are **two distinct orderings**; they are not
equivalent and both are defined precisely.

### 4.1 Scope rank

For a query with active pane `A` and current session `S`:

```
rank(entry) =
  0  if entry.pane_id == A                      -- active pane
  1  if entry.session_id == S                   -- other panes in current session
  2  otherwise                                  -- other sessions / closed panes
```

### 4.2 Pane-grouped order (default for the Current-session/All-history picker)

Tier 0 (active pane): entries newest first by `(ts_utc DESC, id DESC)`.

Tier 1 (other panes in current session): grouped by `pane_id`.
- Group order: **latest matching entry** in that group (`MAX(ts_utc)` over the
  filtered result set) descending; ties by `pane_id` ascending for determinism.
- Within a group: `(ts_utc DESC, id DESC)`.
- A group header shows pane number/title/cwd; the group’s entries stay contiguous.

Tier 2 (other sessions / closed panes): flat **most recent overall** by
`(ts_utc DESC, id DESC)` — this is the “then the most recent overall” part of
the requirement.

- **HIST-7 Pane-grouped default:** for `history.group_panes = true` (default),
  results follow Tier 0 → Tier 1 (groups ordered by latest matching entry,
  contiguous, newest first inside each) → Tier 2 flat recency. The same rule
  applies to filtered searches using the matching subset for `MAX(ts_utc)`.
- **HIST-8 Scope-flat optional mode (`history.group_panes = false`):** flat
  order over all matched entries:
  `(rank ASC, ts_utc DESC, id DESC)` with rank from §4.1. This interleaves
  entries from different current-session panes by recency. It is **not**
  equivalent to HIST-7: e.g. with P1 entries at 10:04 and 10:00 and P3 at 10:03
  (both current session), grouped order is P1@10:04, P1@10:00, P3@10:03, while
  flat order is P1@10:04, P3@10:03, P1@10:00. The SQL in §5.2 implements the
  two modes separately; neither query claims the other order.
- **HIST-9 Relevance mode (`history.rank = "relevance"`):** within each tier,
  match relevance (FTS5 BM25, then recency) may reorder entries; scope rank
  still precedes relevance so an older unrelated scope never outranks the
  current pane/session tier. Default remains scope-first; relevance applies
  within tier.
- **HIST-10 Pagination (explicit per-tier cursors):** dedup is write-time, so
  rows are stable. Every tier fetches `limit+1` and uses a strict tuple cursor:
  - Tier 0 (active pane): cursor `(cursor_ts, cursor_id)`; predicate
    `(ts_utc < :cursor_ts OR (ts_utc = :cursor_ts AND id < :cursor_id))`.
  - Tier 1 (pane-grouped current session): cursor
    `(cursor_group_latest, cursor_pane, cursor_ts, cursor_id)`. After finishing
    a pane group, skip groups where
    `group_latest < :cursor_group_latest OR (group_latest = :cursor_group_latest AND pane_id <= :cursor_pane)`.
    When continuing inside the same group, apply the Tier 0 entry cursor to that
    group’s rows. This prevents repeating an earlier group on page 2.
  - Tier 2 (other sessions): cursor `(cursor_ts, cursor_id)` as Tier 0.
  New rows inserted above the cursor do not shift later pages. A row updated by
  the 1000 ms dedup cooldown after a page was served may move; clients treat
  pages as an ordered snapshot and may revalidate on refresh.
- **HIST-11 Global/recency views:** “All history” uses HIST-7 with current
  active pane/session; an explicit “Global recency” toggle shows pure
  `(ts_utc DESC, id DESC)` with no scope grouping (`history.scope_first = false`).

```text
Example (active pane P2 in session S1; S2 is an older tab):
  P2 (active)  : 10:05  git status          <- tier 0
  P2 (active)  : 10:01  cargo test          <- tier 0
  P1 (S1 pane) : 10:04  ls -la              <- tier 1 group P1 (latest 10:04)
  P1 (S1 pane) : 10:00  pwd                 <- tier 1 group P1
  P3 (S1 pane) : 10:03  vim src/lib.rs      <- tier 1 group P3 (latest 10:03)
  P9 (S2 pane) : 09:59  ssh host            <- tier 2 most recent overall
  P7 (S2 pane) : 09:30  make                <- tier 2
```

### 4.3 Query modes exposed in UI/API

| Mode | Filter/order |
| --- | --- |
| **This pane** | `pane_id = active`; newest first (`ts_utc DESC, id DESC`). |
| **Current session** | `session_id = current`; tier 0 active pane grouped first, then tier 1 other panes as contiguous groups ordered by latest matching entry, newest first inside each group. |
| **All history** | all entries; tier 0 → tier 1 (grouped) → tier 2 flat recency. |
| **Scope-flat** (`history.group_panes = false`) | all entries; `(rank ASC, ts_utc DESC, id DESC)` after filtering. |
| **Global recency** | all entries; `(ts_utc DESC, id DESC)` only. |
| **Kind filter** | optional `commands` only / `output` only / all (default: both allowed; output exists only when opted in). |

---

## 5. Storage schema and queries

### 5.1 SQLite (single local file)

Per-OS paths (deliberate, with XDG overrides):

| OS | Data file default | Config directory |
| --- | --- | --- |
| Linux | `$XDG_DATA_HOME/terminal/history.sqlite3` else `~/.local/share/terminal/history.sqlite3` | `$XDG_CONFIG_HOME/terminal` else `~/.config/terminal` |
| macOS | `~/Library/Application Support/terminal/history.sqlite3` (if `XDG_DATA_HOME` is explicitly set, `$XDG_DATA_HOME/terminal/history.sqlite3`) | `~/Library/Application Support/terminal` (if `XDG_CONFIG_HOME` is explicitly set, `$XDG_CONFIG_HOME/terminal`) |

Override `history.db_path`; file mode `0600`, directory `0700`.

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA cache_size = -8192;     -- ~8 MiB bounded page cache
PRAGMA mmap_size = 0;          -- ordinary file I/O; no mmap residency
PRAGMA wal_autocheckpoint = 500;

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
```

- **HIST-12 Foreign keys and prune order:** `panes.session_id` and both
  `history_entries` FKs use `ON DELETE RESTRICT` (no `SET NULL`). Retention
  deletes in order: matching `history_entries` → orphan `panes` (no remaining
  entries) → orphan `sessions` (no remaining panes). No contradictory FK action
  is allowed; `session_id` on entries is a real FK, not an unconstrained copy.
- **HIST-13 FTS5 search and fallback:** FTS5 is required (bundled SQLite);
  user input is sanitized into quoted terms/phrase prefixes; malformed FTS or
  unavailable FTS falls back to a bounded `LIKE` query with the same ordering
  and marks results partial/exact in the UI (`history.search_mode`). External-
  content FTS must use the exact insert/delete/update trigger pattern above;
  a test asserts `history_fts` integrity (`INSERT INTO history_fts(history_fts)
  VALUES('integrity-check')`) after inserts/updates/deletes and migrations.
  *(Task 25 status: `crates/terminal-history/src/search.rs` —
  `sanitize_fts_query` (quoted terms with prefix `"term"*`, quoted phrases,
  operators inert), `like_pattern`, `SearchWorker` off-UI thread with
  generation-based debounce/stale-cancel and a bounded anonymous channel,
  `SEARCH_RESULT_LIMIT` (200), `SEARCH_BUDGET_MS` (250); tests in
  `crates/terminal-history/tests/search.rs`.)*
- **HIST-14 Tiered, index-friendly queries:** do not use a bind-dependent
  `CASE` rank or a window function over the whole matched set. Use separate
  index-backed tier queries (FTS match and non-FTS variants prepared separately
  so the planner never sees a nullable `:query` branch). Tier 1 is two bounded
  phases: a group-header query, then per-group entry fetches. The service
  merges tiers in order and stops at `limit`.

```sql
-- Tier 0: active pane (index idx_entries_pane_ts(pane_id, ts_utc DESC, id DESC))
SELECT id, pane_id, session_id, kind, ts_utc, text, cwd, exit_code, dup_count
FROM history_entries
WHERE pane_id = :active_pane
  AND (:cursor_ts IS NULL OR ts_utc < :cursor_ts
       OR (ts_utc = :cursor_ts AND id < :cursor_id))
  /* FTS variant: AND id IN (SELECT rowid FROM history_fts WHERE history_fts MATCH :query) */
ORDER BY ts_utc DESC, id DESC
LIMIT :limit;

-- Tier 1a: current-session pane group headers (bounded by number of panes;
-- index idx_entries_session_pane_ts(session_id, pane_id, ts_utc DESC, id DESC))
SELECT pane_id, MAX(ts_utc) AS group_latest, COUNT(*) AS match_count
FROM history_entries
WHERE session_id = :current_session
  AND pane_id <> :active_pane
  /* FTS variant: AND id IN (SELECT rowid FROM history_fts WHERE history_fts MATCH :query) */
GROUP BY pane_id
HAVING :cursor_group_latest IS NULL
    OR MAX(ts_utc) < :cursor_group_latest
    OR (MAX(ts_utc) = :cursor_group_latest AND pane_id > :cursor_pane)
ORDER BY MAX(ts_utc) DESC, pane_id ASC
LIMIT :group_limit;

-- Tier 1b: entries for one group (uses idx_entries_pane_ts, bounded LIMIT)
SELECT id, pane_id, session_id, kind, ts_utc, text, cwd, exit_code, dup_count
FROM history_entries
WHERE session_id = :current_session
  AND pane_id = :pane_id
  /* FTS variant: AND id IN (SELECT rowid FROM history_fts WHERE history_fts MATCH :query) */
  AND (:cursor_ts IS NULL OR ts_utc < :cursor_ts
       OR (ts_utc = :cursor_ts AND id < :cursor_id))
ORDER BY ts_utc DESC, id DESC
LIMIT :remaining;

-- Tier 2: other sessions, most recent overall (ordered scan of idx_entries_ts
-- with session_id filter; EXPLAIN must confirm no sort)
SELECT id, pane_id, session_id, kind, ts_utc, text, cwd, exit_code, dup_count
FROM history_entries
WHERE session_id <> :current_session
  /* FTS variant: AND id IN (SELECT rowid FROM history_fts WHERE history_fts MATCH :query) */
  AND (:cursor_ts IS NULL OR ts_utc < :cursor_ts
       OR (ts_utc = :cursor_ts AND id < :cursor_id))
ORDER BY ts_utc DESC, id DESC
LIMIT :limit;
```

  For `history.group_panes = false`, tier 1 becomes a single flat query on
  `session_id = :current_session AND pane_id <> :active_pane` ordered by
  `ts_utc DESC, id DESC` with the Tier-0 cursor. Indexes match the ordering
  tuples: `idx_entries_pane_ts(pane_id, ts_utc DESC, id DESC)`,
  `idx_entries_session_pane_ts(session_id, pane_id, ts_utc DESC, id DESC)`, and
  `idx_entries_ts(ts_utc DESC, id DESC)`. Tier 2 uses an ordered index scan with
  a `session_id` filter; if `EXPLAIN QUERY PLAN` does not show ordered scanning
  without a temp sort, add a covering `session_id` column or adjust the index
  and re-benchmark. Every tier query must be verified with `EXPLAIN QUERY PLAN`
  (no full-table scan/sort over the matched set) and stay within the 250 ms
  budget benchmarked at 500k rows. The group-header query is bounded by the
  number of panes in the session (≤ `layout.max_panes`), and per-group entry
  fetches are bounded by `remaining`.
- **HIST-15 Startup/writes:** on startup run `PRAGMA wal_checkpoint(TRUNCATE)` if
  a WAL is left, verify/apply schema version migrations; never fail startup on a
  corrupt DB (rename to `history.sqlite3.corrupt-<ts>`, continue fresh, notify
  once). Writes run off the UI thread in bounded transactions
  (`history.batch_entries = 256` or `flush_ms = 250 ms`); retention bulk deletes
  run in ~10k-row chunks with checkpoints between chunks; shutdown flush budget
  `shutdown_flush_ms = 500`. *(Task 23 status:
  `crates/terminal-history/src/writer.rs` — `WriterQueue` capped at 2 MiB /
  4096 entries (B5) where a full queue drops the oldest **output** entries
  first (`dropped_output`/`dropped_command`/`dropped_closed` counters) and
  `enqueue` never blocks; `HistoryWriter` thread batches up to
  `batch_entries`/`flush_ms` inside one `BEGIN IMMEDIATE`/`COMMIT`,
  `shutdown()` closes, drains the queue in one transaction and joins the
  writer thread, reporting whether it finished within `SHUTDOWN_FLUSH_MS`
  (500 ms) — it never detaches, so the final flush is never dropped; a SQLite
  disk-full/read-only error calls `note_disk_full` (one warning counter,
  remaining queue dropped) and the writer still exits on close; tests in
  `crates/terminal-history/tests/writer_queue.rs`, including
  `shutdown_terminates_after_a_disk_full_episode` and
  `shutdown_completes_the_flush_instead_of_detaching`.)*

### 5.2 Versioning and reset

See [storage-format.md](storage-format.md) for the on-disk format,
backup/export, reset/clear and migration procedures verified against a live
database (task 47; `crates/terminal-history/tests/storage_format.rs`).

*(Task 20 status: `crates/terminal-history/src/schema.rs` implements schema v1
verbatim, the pragmas, `user_version` migration check, startup WAL truncate,
corrupt-DB quarantine and per-OS paths; `HistoryStore::open` uses it; tests in
`crates/terminal-history/tests/store_schema.rs`; see
[storage-format.md](storage-format.md).)*

- `PRAGMA user_version` = schema version (v1 now). Migrations are additive and
  transactional; backup-before-migrate for major bumps; FTS triggers survive
  migrations and integrity-check after them.
- `terminal --clear-history` (confirm; removes DB and WAL) and config
  `history.enabled = false` disable capture; export format is JSONL (future,
  documented in `docs/storage-format.md`).

---

## 6. Retention and pruning

- **HIST-16** Per-pane retention: `history.max_entries_per_pane` (default
  50,000 rows) or `history.max_bytes_per_pane` (default 8 MiB of UTF-8 text) —
  whichever first; prune oldest rows first; when `history.keep_commands = true`
  (default) prefer keeping command rows over output rows for the same pane.
- **HIST-17** Global retention: database target `history.max_db_bytes` (default
  128 MiB). When exceeded, prune oldest entries from closed panes first, then
  inactive sessions; never prune the active pane’s live entries unless its own
  cap forces it. Delete order follows HIST-12 (`entries → orphan panes → orphan
  sessions`) in bounded chunks with checkpoints between chunks.
- **HIST-18** Live in-memory buffer: per-pane scrollback ring bounded by
  `scrollback.max_lines = 5000` and `scrollback.max_bytes = 2 MiB` (whichever
  first; representation frozen in [spec-memory-budget.md](spec-memory-budget.md)
  B3). Older lines are dropped from RAM; if history persistence is enabled they
  are already indexed from the capture stream (output capture only if opted in).
  Implementation (task 7): `terminal-core` `ScrollbackRing` + `ScrollbackEvent::CompletedLine`
  (`take_scrollback_events()`) provide the completed-line capture stream;
  tests in `crates/terminal-core/tests/scrollback.rs`.
- **HIST-19** Optional `history.max_age_days` (0 = off) prunes entries older
  than the age from closed/inactive panes.
- **HIST-20** Retention runs at startup, on idle, and when thresholds cross;
  never on the UI thread; bounded chunks + checkpoints; counters for pruned and
  dropped entries (MEM-9/10). *(Task 26 status: `crates/terminal-history/src/retention.rs`
  — `prune_pane` (HIST-16 entries/bytes, `keep_commands` output-first),
  `prune_global` (HIST-17 DB+WAL size cap, closed panes → inactive sessions,
  active pane protected), `prune_aged` (HIST-19, active pane protected),
  `prune_orphans` (entries → orphan panes → orphan sessions under FK RESTRICT),
  `run_retention` / `retention_after_write` composing the policy, all in
  `RETENTION_CHUNK_ROWS` (10k) chunks with `wal_checkpoint(PASSIVE)` between
  chunks and `RetentionStats` counters; tests in
  `crates/terminal-history/tests/retention.rs`.)*

---

## 7. UI/UX surface

*(Task 29 status: `apps/terminal/src/history_nav.rs` — `PreviewState`
(full-text preview, scroll clamp, display truncation, `copy` to clipboard
sink, `insert` into the active pane, `jump` to live panes, `send` with
`confirm_send` confirmation), `HistoryNavConfig { pane_nav: false,
confirm_send: true }`, `PaneNav` gated by `pane_nav` and an idle prompt
(Up/Down pass through to the shell when off); app wiring: clickable picker
rows open the preview overlay with Insert/Copy/Close, `Alt+Up/Down` reserved
for pane navigation when enabled; tests in
`apps/terminal/tests/history_nav.rs`; guide in
[user-guide/history-search.md](user-guide/history-search.md).)*

*(Task 28 status: `apps/terminal/src/history_ui.rs` — `HistoryPicker`
(sections `ThisPane`/`CurrentSession`/`Earlier`, `organize` with contiguous
pane groups ordered by latest match, scope toggle PaneGrouped/ScopeFlat/
GlobalRecency, `truncate_display` single-line truncation, `highlight_ranges`,
keyboard `select_up`/`select_down`/`activate`/`insert_selected`, disabled
state with reason, `to_query`), wired into `app.rs` behind `Ctrl+Shift+H` with
an overlay window; tests in `apps/terminal/tests/history_ui.rs`; user guide in
[user-guide/history-search.md](user-guide/history-search.md).)*

- **History picker/search** (`Cmd/Ctrl+Shift+H`): overlay with search box:
  1. **This pane** — active pane entries, newest first; typing filters; Up/Down
     cycles; selecting inserts/copies into the active pane prompt (optional
     send requires confirm).
  2. **Current session** — other panes in the tab as contiguous groups ordered
     by latest matching entry, each with pane title/cwd, newest first inside.
  3. **Earlier** — rest of history, most recent overall with pane/tab/time.
  A toggle switches to flat scope order or global recency.
- **Per-pane history navigation**: optional Up/Down at an idle prompt navigates
  that pane’s command history only when enabled (`history.pane_nav = true`);
  default **off** to avoid hijacking shell/readline history.
- **Result display**: matched terms highlighted; command/exit code/timestamp;
  output entries show truncated single line; Enter opens preview with Copy,
  Insert into active pane, Jump to pane (live panes).
- **Disabled/empty states**: `history.enabled = false` hides sections and
  reports disabled; otherwise explain user how capture works.

---

## 8. Memory and performance budget (summary)

Full budgets live in [spec-memory-budget.md](spec-memory-budget.md). For history:

- In-memory ring per pane ≤ `scrollback.max_bytes` (default 2 MiB representation
  bytes, see B3); never hold duplicate full-screen copies.
- Writer queue bounded by bytes+entries; when full, drop oldest **output**
  entries (commands retained if possible) and record dropped-entry counters;
  never grow unboundedly or block PTY readers.
- SQLite: `cache_size=-8192`, `mmap_size=0`, `wal_autocheckpoint=500`,
  startup WAL truncate, chunked writes/deletes + checkpoints, release DB memory
  after checkpoints where supported; all DB work on writer thread; initial
  backfill/rebuild runs in a helper subprocess or low-priority worker if
  measurements require (MEM-8).
- Query/search off the UI thread with LIMIT and 250 ms time budget; debounce and
  cancel stale queries; tiered queries must use indexes (HIST-14).
- Output capture defaults off, reducing both memory and privacy exposure.

---

## 9. Privacy and security

*(Task 27 status: `crates/terminal-history/src/privacy.rs` — `default_policy`
exclude/redaction applied before hashing/storage for commands and opt-in
output, `default_private_config` (`store_output = false`), `clear_history`
removes DB + WAL/SHM (`terminal --clear-history --yes` in
`apps/terminal/src/cli.rs`), `HistoryDiagnostics` counts-only rendering,
`unix_mode` 0600/0700 assertions; tests in
`crates/terminal-history/tests/privacy.rs` and
`apps/terminal/tests/cli_clear_history.rs`.)*

- **HIST-21** Local-only by default; nothing uploaded. File mode `0600`,
  directory `0700`.
- **HIST-22** Redaction rules run before hashing/persistence (config list of
  regex replacements, e.g. `(?i)(password|token|secret|authorization)\s*[:=]\s*\S+`
  → `[REDACTED]`); document regex redaction is best-effort and output capture is
  opt-in (`store_output = false` default).
- **HIST-23** Commands matching `history.exclude_patterns` (e.g., lines with
  `export TOKEN=`) are excluded from storage; default patterns documented.
- **HIST-24** Crash/error logs must not dump history text; diagnostics show
  counts/sizes only.
- **HIST-25** Export/clear operations require explicit user action.

---

## 10. Failure modes

| Failure | Required behavior |
| --- | --- |
| DB corrupt/unopenable | rename corrupt DB, start fresh, notify; terminal works without history |
| FTS unavailable/malformed query | bounded `LIKE` fallback or clear error; ordering preserved |
| FTS trigger/integrity drift | integrity-check test fails; startup/migration recheck/rebuild FTS index |
| Disk full | stop indexing, keep terminal usable, one warning, drop queued entries |
| Writer queue full | drop oldest output entries, record counts, no PTY block |
| Clock jumps backward/forward | fixed-width UTC + global `id` tiebreak; within-pane `seq`; no cross-session monotonic compare |
| Pane closed during write | entries before close persisted (or dropped within flush window); pane row `closed_at` set |
| App crash mid-transaction | WAL recovery next startup; no partial rows; queued tail may be lost |
| Very long line/output | display grid unaffected; history entry truncated at 64 KiB with marker; command at 16 KiB |
| Echo/progress/alt-screen output | not captured as separate history rows per §3.2 |

---

## 11. Test plan

**Unit**
- Ordering: fixture reproducing §4.2 example for grouped order and the separate
  flat-order example (assert they differ and both match specs); relevance within
  tier; global recency; pagination cursor across inserts; dedup cooldown update
  counts/`first_ts_utc`/`dup_count`; text hash normalization (trailing CR/space/
  tab, case preserved); fixed-width UTC string compare.
- Query SQL: verify tier queries use indexes (`EXPLAIN QUERY PLAN`) and exact
  ordering for FTS and non-FTS variants; pane-grouped groups contiguous with
  latest-match ordering; empty/one-pane/closed-pane cases.
- Retention pruning order with FK RESTRICT (entries → panes → sessions);
  active-pane protection; commands kept when `keep_commands`; chunk boundaries;
  FTS integrity check after inserts/updates/deletes.
- Output capture rules: default off; echo suppression; CR progress; alt-screen
  exclusion; completed line boundary; partial-line snapshot; display unaffected.
- Redaction/exclude before write; permissions 0600/0700; disabled/clear paths.

**Integration**
- Fake PTY output + commands → entries recorded with correct pane/session/seq;
  OSC 133 command boundaries/exit codes; fallback submitted-line capture.
- 3-pane tab + 2-pane tab: picker sections reflect required ordering; grouped
  current session then most-recent global.
- SQLite pragmas verified; WAL left by kill -9 truncated at startup; corrupt DB
  rename path; disk-full simulation.
- Kill between batches: no duplicate `(pane_id, seq)`, WAL recovery intact.
- Memory: 8-pane output flood with output capture on stays within budgets;
  queue bounded; DB reaches cap and prunes.

**Benchmarks**
- Insert throughput (entries/s, MB/s) batched; search latency on 50k/500k rows
  with tiered queries and `EXPLAIN QUERY PLAN`; startup recovery on capped DB.

---

## 12. Open questions

*(Resolved in task 55: no helper subprocess in v1 (ADR-0002); retention defaults 50k entries / 8 MiB per pane / 128 MiB DB stay configurable; FTS5 external-content with LIKE fallback verified; search p95 20.88 ms at 50k rows.)*

1. **Session scope:** tab (default) vs window for “current session”.
2. **Output capture default:** now opted out (`store_output=false`); confirm
   users can enable per-profile/pane later.
3. **Dedup window/cooldown:** 1000 ms and last-row coalescing; adjust after
   measuring real shell/tool output (progress bars/retries).
4. **Retention defaults:** 50k entries / 8 MiB per pane, 128 MiB DB — confirm
   after measurements.
5. **Per-pane history navigation:** default off; expose optional binding.
6. **FTS tokenizer:** `unicode61 remove_diacritics 2` for v1; evaluate trigram
   tokenizer for CJK/substring recall in v1.1 (size/performance).
