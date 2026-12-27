# ADR-0002: History storage, ordering, dedup and FTS schema

Status: **Accepted** (reviewed and finalized in task 52) · Last updated: 2026-12-26  
Related: [history index spec](../spec-history-index.md) (HIST-1..25) ·
[storage format](../storage-format.md) · [security and privacy](../security-privacy.md) ·
[architecture](../architecture.md)

## Context

The terminal needs local command/output history that is searchable, bounded,
privacy-safe by default, and ordered by *current pane → current session pane
groups → most recent overall*. It must survive crashes, corrupt files and
retention pressure without growing unbounded memory, and it must never block
the PTY or the UI thread.

## Decision

- **Storage:** a single local SQLite database in WAL mode at the per-OS data
  directory (`$XDG_DATA_HOME/terminal/history.sqlite3` or
  `~/.local/share/terminal/history.sqlite3`; macOS
  `~/Library/Application Support/terminal/history.sqlite3`), file mode `0600`,
  directory `0700`. `PRAGMA journal_mode = WAL`, `synchronous = NORMAL`,
  `foreign_keys = ON`, `cache_size = -8192` (~8 MiB), `mmap_size = 0`,
  `wal_autocheckpoint = 500`. Schema v1 is `SCHEMA_V1` in
  `crates/terminal-history/src/schema.rs` (`PRAGMA user_version = 1`; newer
  versions rejected with `HistoryError::NewerSchema`).
- **Tables/FKs:** `sessions`, `panes`, `history_entries` with
  `ON DELETE RESTRICT` foreign keys, `UNIQUE(pane_id, seq)`, `first_ts_utc`,
  `dup_count`, `text_hash BLOB`, `CHECK(kind IN ('command','output'))`, and the
  four ordered indexes (`idx_entries_ts`, `idx_entries_pane_ts`,
  `idx_entries_session_pane_ts`, `idx_entries_hash`). Deletes follow the
  FK-safe order entries → orphan panes → orphan sessions.
- **FTS:** external-content FTS5 table `history_fts` (`unicode61
  remove_diacritics 2`) with the exact insert/delete/update triggers
  `history_entries_ai/ad/au`; `integrity-check` runs after schema creation and
  migrations. Searches sanitize user terms into quoted prefix/phrase terms
  (`sanitize_fts_query`) and fall back to bounded `LIKE ... ESCAPE` with the
  same ordering, marking the page `partial`.
- **Capture and privacy:** OSC 133 command windows (`A`/`C`/`D;exit`) with a
  submitted-line fallback; commands truncated to 16 KiB, output entries to
  64 KiB (display grid never truncated); exclude patterns and literal
  redactions applied before hashing/storage; output capture is **off** by
  default (`store_output = false`); history is local-only.
- **Fields and dedup:** fixed-width UTC `ts_utc`/`first_ts_utc`
  (`YYYY-MM-DDTHH:MM:SS.sssZ`), same-pane `ts_mono_ns` (never compared across
  panes), per-pane `seq`; `text_hash` is SHA-256 of the normalized text
  (trailing CR/space/tab stripped, internal case/whitespace kept). Write-time
  coalescing: same `(pane_id, kind, text_hash)` as the last row within
  `dedup_window_ms` (1000 ms) updates `ts_utc`/`ts_mono_ns` and increments
  `dup_count`, keeping `seq` and `first_ts_utc`; queries never collapse rows.
- **Ordering:** separate per-tier index-friendly SQL for `PaneGrouped`
  (HIST-7: active pane → current-session panes grouped by pane ordered by
  latest matching `ts_utc` desc then `pane_id` → other sessions), `ScopeFlat`
  (HIST-8: `(rank, ts_utc DESC, id DESC)`) and `GlobalRecency` (HIST-11); FTS
  and non-FTS variants prepared separately; opaque `(tier, ts_utc, id[, pane])`
  cursors for stable pagination across inserts.
- **Writer:** a bounded in-memory queue (B5: 2 MiB / 4096 entries, drop oldest
  output first with counters, never block the PTY), batched transactions
  (`batch_entries = 256`, `flush_ms = 250`) on a dedicated writer thread
  (512 KiB stack), periodic WAL truncate checkpoint at a 2 MiB threshold plus
  `PRAGMA shrink_memory`, shutdown flush budget 500 ms, disk-full stops
  indexing with one warning. All DB work stays on the writer thread (no helper
  subprocess in v1).
- **Retention:** per-pane caps (50k entries / 8 MiB text, `keep_commands`
  output-first), global DB cap (128 MiB across DB + WAL + SHM; closed panes
  then inactive sessions, active pane protected), optional `max_age_days`, in
  10k-row chunks with `wal_checkpoint(PASSIVE)` between chunks, reporting
  `RetentionStats`.
- **Recovery/reset:** startup WAL truncate when a WAL exists; corrupt DB
  renamed to `<db>.corrupt-<unix_secs>` and a fresh DB created;
  `terminal --clear-history --yes` removes the DB and its sidecars.

## Consequences

- Queries are index-backed and bounded by `LIMIT` (search result cap 200,
  250 ms budget; measured 50k-row p95 20.88 ms / 56.38 ms).
- Memory stays bounded by the B5 queue, B7 cache/WAL and pagination; measured
  RSS settles after backfill and stays flat while idle (16,744,448 B for 20k
  rows).
- Write-time coalescing changes row counts only at insert time; cursor
  pagination stays stable because cursors use `(ts_utc, id)`.
- A helper subprocess is deferred: measurements showed the in-process writer
  sufficed for the B5/B7/B10 budgets.

## Alternatives considered

- Storing history as JSONL/plain files — rejected: no indexes/FTS, hard to
  bound and query in tiers.
- Dedup at query time — rejected: counts/grouping/pagination would be
  inconsistent and expensive at 500k rows.
- Single blanket `LIKE` search — rejected: FTS5 external-content with a
  fallback gives fast term/phrase matching with a safe degraded path.
- Using wall-clock timestamps across panes — rejected: `ts_mono_ns` is not
  comparable across processes/boots; global ties use `id DESC`.

## Requirement and test traceability

| Requirement | Implementation | Tests |
| --- | --- | --- |
| HIST-1..6 (capture, dedup, redaction) | `capture.rs`, `output.rs`, `privacy.rs` | `terminal-history/tests/{capture,output_capture,privacy}.rs` |
| HIST-7..11, 13, 14 (ordering, FTS, tiers) | `ordering.rs`, `search.rs` | `terminal-history/tests/{ordering,search}.rs` |
| HIST-12 (FKs/prune order) | `retention.rs`, schema | `terminal-history/tests/{store_schema,retention}.rs` |
| HIST-15 (startup/writes, WAL) | `schema.rs`, `writer.rs`, `maintenance.rs` | `tests/{store_schema,writer_queue,maintenance}.rs` |
| HIST-16..20 (retention) | `retention.rs` | `tests/retention.rs` |
| HIST-21..25 / B5-B7, MEM-8 | `writer.rs`, `maintenance.rs`, `retention.rs` | `tests/{writer_queue,maintenance,memory_soak}.rs` |

## Review sign-off (task 52)

Reviewed against the implementation, tests and measured results on
2026-12-26: schema/pragmas/triggers match `SCHEMA_V1` (live-DB check in
`tests/storage_format.rs`), ordering and pagination tests pass, privacy
defaults and clear/reset verified, search/render/maintenance baselines are
recorded in `docs/testing-and-benchmarks.md`. No contradictions with the open
questions (helper subprocess deferred with measurements; retention defaults
remain configurable).
