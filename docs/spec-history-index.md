# Spec: per-pane and global history index

Status: **Draft** (accepted direction) · Last updated: 2026-12-26  
Related: [Multi-pane](spec-multipane.md) · [Memory budget](spec-memory-budget.md) ·
[Layouts and profiles](spec-layouts-and-profiles.md) · [Architecture](architecture.md)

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
command history, no persistence). This spec defines the history model, storage,
ordering, retention and privacy.

**Goals**
- Index two entry kinds by pane and globally:
  - **commands** (command lines entered by the user, with exit code when known), and
  - **output** (scrollback lines / screen content associated with a pane).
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
| `output` | Lines/rows drained from the pane’s terminal state: completed lines when fed, plus a final partial-line snapshot on idle/close (bounded size). | text, stream (stdout/stderr unknown → `output`), timestamp, sequence |
| `mark` (future) | User bookmark/annotation | note |

Every entry carries:

```
id            INTEGER PRIMARY KEY AUTOINCREMENT  (global monotonic)
pane_id       TEXT NOT NULL                      (stable PaneId, MP-1)
session_id    TEXT NOT NULL                      (tab/workspace ID)
window_id     TEXT                               (optional, for window scope)
kind          TEXT NOT NULL CHECK(kind IN ('command','output'))
ts_utc        TEXT NOT NULL                      (RFC3339, milliseconds)
ts_mono_ns    INTEGER NOT NULL                   (monotonic ordering within process)
seq           INTEGER NOT NULL                   (per-pane sequence, monotonic)
text          TEXT NOT NULL
cwd           TEXT                               (pane cwd at time, when known)
exit_code     INTEGER
duration_ms   INTEGER
text_hash     BLOB                               (e.g., blake3/sha256 of normalized text; dedup)
pane_title    TEXT                               (snapshot for search/display)
closed_at     TEXT                               (pane closed time, nullable)
```

Additional in-memory fields (not persisted): `session_active` (current session),
pane title live, scrollback state.

### 3.2 Capturing rules

- **HIST-1** Command capture: prefer OSC 133 marks; when shell integration is not
  installed, capture the line(s) the user sends to the PTY on Enter as a
  `command` entry (bounded to `command_max_bytes = 16 KiB`; truncate with marker).
- **HIST-2** Output capture: feed completed logical lines from the pane output
  stream (after VT parsing, using the terminal formatter/wrapped-line handling)
  into a per-pane ring buffer and the indexer queue. Do not index a line twice
  when it is re-rendered or scrolled. Cap individual entry at
  `output_line_max_bytes = 64 KiB` (truncate with marker).
- **HIST-3** Ordering within a pane: `seq` increments for every entry ever added
  to that pane; entries are unique by `(pane_id, seq)`.
- **HIST-4** Timestamps: store both wall clock (`ts_utc`) and monotonic sequence
  (`ts_mono_ns`/`seq`) so clock changes cannot reorder the same session.
- **HIST-5** Dedup: entries with the same `(pane_id, kind, text_hash)` within
  `dedup_window_ms` (default 1000 ms) are collapsed in query results showing the
  first/last timestamp and count, while raw rows remain for exact recall.
- **HIST-6** Redaction: apply configured regex redactions before storage (e.g.,
  tokens/passwords/Authorization headers) and support `history.store_output =
  false` / `history.enabled = false`; store nothing when disabled. Default:
  store commands + output locally, redaction rules applied; never transmit.

---

## 4. Ordering rules (normative)

The default ranking implements *pane first for the current session, then the
most recent overall*.

### 4.1 Scope rank

For a query with active pane `A` and current session `S`:

```
rank(entry) =
  0  if entry.pane_id == A                      -- active pane
  1  if entry.session_id == S                   -- other panes in current session
  2  otherwise                                  -- other sessions / closed panes
```

### 4.2 Deterministic order

```sql
ORDER BY rank ASC, ts_utc DESC, ts_mono_ns DESC, id DESC
```

- **HIST-7** Default result ordering: `rank` ascending first; within rank,
  entries newest first. For queries spanning multiple panes in rank 1, results
  are **grouped by pane** in the UI (pane groups ordered by the newest entry in
  each group), and within a pane newest first. The underlying flat order is
  equivalent to `(rank, group_latest_ts DESC, pane_id, ts DESC)`.
- **HIST-8** Optional relevance mode (`history.rank = "relevance"`): when the
  user types a search query, results with a text match sort by scope rank first,
  then BM25/relevance within the rank, then recency. The required default remains
  scope-first, recency-second; relevance never promotes an older unrelated scope
  above the current pane/session tier.
- **HIST-9** Global history view (no active session filter): ordering is
  `rank` computed with the current active pane/session as above; i.e., it still
  shows current pane then current session, then all older history newest-first.
  A separate explicit “All history” toggle may disable scope grouping and show
  pure recency (`history.scope_first = false`).
- **HIST-10** Pagination must be stable under concurrent inserts: use a cursor of
  `(rank, ts_utc, ts_mono_ns, id)` and fetch `limit+1`; new entries above the
  cursor do not shift pages.

```text
Example (active pane P2 in session S1; S2 is an older tab):
  P2 (active)  : t=10:05  git status          <- rank 0
  P2 (active)  : t=10:01  cargo test          <- rank 0
  P1 (S1 pane) : t=10:04  ls -la              <- rank 1 (group P1)
  P3 (S1 pane) : t=10:02  vim src/lib.rs      <- rank 1 (group P3)
  P9 (S2 pane) : t=09:59  ssh host            <- rank 2 (most recent overall)
  P7 (S2 pane) : t=09:30  make                <- rank 2
```

### 4.3 Query modes exposed in UI/API

| Mode | Filter/order |
| --- | --- |
| **This pane** | `pane_id = active`; newest first (`seq DESC`). |
| **Current session** (default picker view) | `session_id = current`; active pane group first, then other panes; newest first inside each pane. |
| **All history** (default global search) | all entries; rank per §4.1 then newest first; groups per pane. |
| **Global recency** (toggle) | all entries; `ts_utc DESC, id DESC` only. |
| **Kind filter** | optional `commands` only / `output` only / all. |

---

## 5. Storage schema and queries

### 5.1 SQLite (single local file)

Path: `$XDG_DATA_HOME/terminal/history.sqlite3` (fallback
`~/.local/share/terminal/history.sqlite3`; override `history.db_path`).
Mode `0600`, directory `0700`.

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
  session_id  TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE SET NULL,
  title       TEXT,
  cwd         TEXT,
  profile     TEXT,
  created_at  TEXT NOT NULL,
  closed_at   TEXT
);

CREATE TABLE IF NOT EXISTS history_entries (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  pane_id     TEXT NOT NULL REFERENCES panes(pane_id) ON DELETE CASCADE,
  session_id  TEXT NOT NULL,
  kind        TEXT NOT NULL,
  ts_utc      TEXT NOT NULL,
  ts_mono_ns  INTEGER NOT NULL,
  seq         INTEGER NOT NULL,
  text        TEXT NOT NULL,
  cwd         TEXT,
  exit_code   INTEGER,
  duration_ms INTEGER,
  text_hash   BLOB NOT NULL,
  pane_title  TEXT,
  UNIQUE(pane_id, seq)
);

CREATE INDEX IF NOT EXISTS idx_entries_ts
  ON history_entries(ts_utc DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_entries_pane_ts
  ON history_entries(pane_id, ts_utc DESC, seq DESC);
CREATE INDEX IF NOT EXISTS idx_entries_session_ts
  ON history_entries(session_id, ts_utc DESC, seq DESC);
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

-- Triggers keep history_fts in sync with history_entries inserts/updates/deletes.
```

- **HIST-11** FTS5 is required (bundled SQLite); search uses FTS5 `MATCH` with
  user input sanitized into quoted terms/phrase prefix; if FTS is unavailable or
  a query is malformed, fall back to a bounded `LIKE` query with the same
  ordering, and mark it partial/exact-search in the UI (`history.search_mode`).
- **HIST-12** Query must apply `WHERE` scope filters before ranking, and the
  default ordering uses the rank expression:

```sql
SELECT id, pane_id, session_id, kind, ts_utc, text, cwd, exit_code
FROM history_entries
WHERE  (:query IS NULL OR id IN (SELECT rowid FROM history_fts WHERE history_fts MATCH :query))
ORDER BY
  CASE WHEN pane_id = :active_pane THEN 0
       WHEN session_id = :current_session THEN 1
       ELSE 2 END ASC,
  ts_utc DESC, ts_mono_ns DESC, id DESC
LIMIT :limit;
```

For grouped rank-1 output the UI queries per-pane group summaries:

```sql
SELECT pane_id, MAX(ts_utc) AS latest, COUNT(*) AS n
FROM history_entries
WHERE session_id = :current_session
GROUP BY pane_id
ORDER BY CASE WHEN pane_id = :active_pane THEN 0 ELSE 1 END, latest DESC;
```

- **HIST-13** Database writes are off the UI thread via a bounded writer queue
  (`history.queue_max_bytes` / `max_entries`), batched in transactions of
  `history.batch_entries` (default 256) or `history.flush_ms` (default 250 ms).
  On shutdown, flush the queue within `shutdown_flush_ms` (default 500 ms);
  entries not flushed are dropped (logged in diagnostics), never block exit.
- **HIST-14** On startup: `PRAGMA wal_checkpoint(TRUNCATE)` if a WAL is left,
  verify schema version, run migrations, and never fail startup on a corrupt DB
  (rename corrupt file to `history.sqlite3.corrupt-<ts>` and continue with a fresh
  DB, notifying the user once). See [spec-memory-budget.md](spec-memory-budget.md)
  MEM-8 for bounded WAL/checkpoints.
- **HIST-15** Bulk deletes/updates (`DELETE` for retention) run in bounded chunks
  (e.g., 10,000 rows per transaction) and checkpoints happen between chunks.

### 5.2 Versioning and reset

- `PRAGMA user_version` = schema version (v1 now). Migrations are additive and
  transactional; backup-before-migrate for major bumps.
- CLI/API to reset history: `terminal --clear-history` (confirm; removes DB and
  WAL) and config `history.enabled = false` to disable future capture.
- Export (future): JSONL export command; docs list format in
  `docs/storage-format.md` (planned).

---

## 6. Retention and pruning

Requirements:

- **HIST-16** Per-pane retention: keep at most `history.max_entries_per_pane`
  (default 50,000 entries) or `history.max_bytes_per_pane` (default 8 MiB of
  text, estimated by UTF-8 bytes) — whichever limit triggers first; prune oldest
  entries of that pane first (keep commands preferentially when `history.keep_commands = true`,
  default true).
- **HIST-17** Global retention: database file size target
  `history.max_db_bytes` (default 128 MiB; hard ceiling documented). When the
  DB exceeds the target, prune oldest entries from **closed** panes first, then
  oldest entries from inactive sessions; never prune the active pane’s live
  entries unless its per-pane cap forces it. Prune in bounded chunks.
- **HIST-18** Live in-memory buffer: per-pane scrollback/history ring buffer in
  memory is bounded by `scrollback.max_lines` (default 5,000) and
  `scrollback.max_bytes` (default 2 MiB); older lines are either persisted to
  the DB and dropped from RAM or dropped when history is disabled. Full output
  is never kept in memory beyond the ring.
- **HIST-19** Time-based optional retention: `history.max_age_days` (0 = off).
  When set, prune entries older than the age from closed/inactive panes.
- **HIST-20** Retention runs at startup, after idle or when thresholds cross;
  never on the UI thread; must not delay shell input (see MEM requirements).

---

## 7. UI/UX surface

- **History picker/search** (`Cmd/Ctrl+Shift+H`): overlay with search box and
  sections:
  1. `This pane` — entries in the active pane; typing filters; Up/Down cycles;
     selecting a command copies/inserts it into the focused pane prompt (or
     optionally sends it, requiring a confirm).
  2. `Current session` — other panes in the tab, grouped with pane titles
     (e.g., `pane 2 — ~/src`), newest first in each group.
  3. `Earlier` — rest of history, most recent overall, with pane/tab/time.
  Section headers reflect the required ordering; a toggle switches to a flat
  “Most recent” view.
- **Per-pane history navigation**: Up/Down at an idle prompt navigates that
  pane’s command history (like a shell, but terminal-side only when enabled
  `history.pane_nav = true`; default off to avoid hijacking shell/readline
  history? — see open question).
- **Search result display**: matched terms highlighted; show command/exit code
  and timestamp; output entries show a truncated single line; Enter opens a
  preview pane with full text and actions (“Copy”, “Insert into active pane”,
  “Jump to pane” for live panes).
- **No history mode**: `history.enabled = false` removes captures and hides
  sections; global search reports disabled.
- **Empty states**: explain that history is captured as panes produce output.

---

## 8. Memory and performance budget (summary)

Full budgets live in [spec-memory-budget.md](spec-memory-budget.md). For history:

- In-memory ring per pane ≤ `scrollback.max_bytes` (default 2 MiB); never hold
  duplicate full-screen copies of scrollback.
- Writer queue bounded by bytes+entries; when full, drop oldest **output**
  entries and record a dropped-entry marker; never grow unboundedly or block
  PTY readers.
- SQLite: `cache_size=-8192`, `mmap_size=0`, bounded WAL with
  `wal_autocheckpoint=500` + chunked writes/checkpoints + startup truncate;
  release DB memory after checkpoints when supported.
- Index/search queries run off the UI thread with `LIMIT` and time budget
  (`history.query_timeout_ms`, default 250); cancel stale queries on new input
  (debounce).
- Runtime indexing work that can spike (initial backfill/rebuild) runs in a
  helper subprocess or a low-priority worker, not on the PTY/UI hot path.

---

## 9. Privacy and security

- **HIST-21** Local-only by default; nothing is uploaded. File mode `0600`,
  directory `0700`.
- **HIST-22** Redaction rules run before persistence (config list of regex
  replacements, e.g., `(?i)(password|token|secret|authorization)\s*[:=]\s*\S+` →
  `[REDACTED]`); document that terminal output can still contain secrets and
  provide `history.store_output=false` / `history.enabled=false`.
- **HIST-23** Commands that match `history.exclude_patterns` (e.g., lines with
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
| Disk full | stop indexing, keep terminal usable, show one warning, drop queued entries |
| Writer queue full | drop oldest output entries, counts recorded, no PTY block |
| Clock jumps backward/forward | monotonic seq + id keep within-pane order; display uses ts |
| Pane closed during write | entries before close persisted (or dropped <= flush window); pane row closed_at set |
| App crash mid-transaction | WAL recovery on next startup; no partial rows; queued tail may be lost |
| Very long line/output | truncated at configured max bytes with marker |

---

## 11. Test plan

**Unit**
- Rank/ordering: fixture entries across active pane, other current-session panes,
  other sessions → assert exact order for §4.2; test pagination stability across
  inserts; test `global recency` toggle.
- Dedup window, sequence ordering, clock skew cases.
- Redaction/exclude patterns before write.
- Retention pruning: per-pane/global/age caps prune the right rows; active pane
  protection; chunked delete commit boundaries.

**Integration**
- Fake PTY output + commands → entries recorded with correct pane/session/seq;
  search returns FTS matches and ordered results.
- 3-pane tab + 2-pane tab: default picker shows active pane first, then sibling
  panes, then older tab most recent overall.
- SQLite pragmas verified in a fresh process; WAL recovered/truncated on startup;
  corrupt DB rename path.
- Kill -9 between batches: DB reopens, schema intact, no duplicate `(pane_id, seq)`.
- Memory: flood output into 8 panes with history on → RSS stays within budget;
  queue bounded; DB size reaches cap and prunes.

**Benchmarks**
- Insert throughput (entries/s, MB/s) batched; search latency on 50k/500k rows
  with scope ordering; startup recovery time on capped DB; memory peaks.

---

## 12. Open questions

1. **Per-pane command navigation default**: should Up/Down at an idle prompt use
   terminal-side pane history by default (may conflict with shell/readline)?
   Proposal: default **off**; expose an option and bind to a shortcut/palette.
2. **Command capture without shell integration**: heuristic on submitted lines
   captures password prompts too (mitigated by redaction/exclude). Acceptable
   default or require OSC 133 for command indexing? Proposal: heuristic on,
   with redaction + exclude defaults on.
3. **Output granularity**: line-based vs block-based entries. Proposal: lines for
   v1 with OSC 133 command blocks as grouping metadata; store command block id to
   allow block view later.
4. **Session scope**: tab (proposed) vs window for "current session".
5. **FTS tokenizer**: `unicode61 remove_diacritics 2` for v1; trigram tokenizer
   for substring search is a possible v1.1 if CJK/substring recall is
   insufficient (needs size evaluation).
6. **Retention defaults**: 50k entries / 8 MiB per pane, 128 MiB DB — confirm
   after memory/disk measurements on real workloads.
