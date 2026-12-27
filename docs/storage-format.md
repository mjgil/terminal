# Storage format: history database

Status: **Implemented** (schema v1 verified against a live database by
`crates/terminal-history/tests/storage_format.rs`, task 47) ·
Last updated: 2026-12-26  
Related: [history index](spec-history-index.md) · [memory budget](spec-memory-budget.md) ·
[architecture](architecture.md) · [security and privacy](security-privacy.md) ·
[config reference](config-reference.md) · [docs index](README.md)

This document is the single source of truth for the on-disk layout: the
`history.sqlite3` schema/version/pragmas/FTS triggers, WAL/checkpoint and
write-time coalescing fields, FK prune order and retention, reset/clear and
corrupt recovery, file modes and per-OS paths, and the `layouts.toml` /
`terminal.toml` formats with backup/export procedures. It is kept in sync
with `crates/terminal-history/src/schema.rs` (`SCHEMA_V1`) and the config
schema in `crates/terminal-config/src/schema.rs`.

## Paths

| OS | Data file | Config directory |
| --- | --- | --- |
| Linux | `$XDG_DATA_HOME/terminal/history.sqlite3` else `~/.local/share/terminal/history.sqlite3` | `$XDG_CONFIG_HOME/terminal` else `~/.config/terminal` |
| macOS | `~/Library/Application Support/terminal/history.sqlite3` (or `$XDG_DATA_HOME/terminal/history.sqlite3` when set) | `~/Library/Application Support/terminal` (or `$XDG_CONFIG_HOME/terminal` when set) |

File mode `0600`, directory `0700`. Implemented in
`crates/terminal-history/src/schema.rs` (`default_db_path`,
`default_db_path_under`, `default_config_dir`).

## Pragmas (HIST-15 / B7)

`journal_mode = WAL`, `synchronous = NORMAL`, `foreign_keys = ON`,
`cache_size = -8192` (~8 MiB), `mmap_size = 0`, `wal_autocheckpoint = 500`
(`apply_pragmas`).

## Schema v1

`SCHEMA_V1` in `crates/terminal-history/src/schema.rs` is the exact DDL from
`docs/spec-history-index.md` §5.1:

- Tables `sessions`, `panes`, `history_entries` (with `first_ts_utc`,
  `dup_count`, `text_hash BLOB`, `UNIQUE(pane_id, seq)` and `CHECK(kind IN
  ('command','output'))`), `ON DELETE RESTRICT` foreign keys.
- Indexes `idx_entries_ts`, `idx_entries_pane_ts`,
  `idx_entries_session_pane_ts`, `idx_entries_hash`.
- FTS5 external-content virtual table `history_fts` (`unicode61
  remove_diacritics 2`) with the exact insert/delete/update triggers
  `history_entries_ai`, `history_entries_ad`, `history_entries_au`. SQLite
  creates its own internal shadow tables (`history_fts_data`,
  `history_fts_idx`, `history_fts_docsize`, `history_fts_config`) for the
  virtual table; they are not modified directly.
- `PRAGMA user_version` = 1 (`SCHEMA_VERSION`); newer versions are rejected
  with `HistoryError::NewerSchema`.

## Migrations and recovery (HIST-15)

- `ensure_schema` applies the DDL, sets `user_version`, and runs
  `INSERT INTO history_fts(history_fts) VALUES('integrity-check')`.
- `truncate_wal` runs `PRAGMA wal_checkpoint(TRUNCATE)` on open when a WAL
  sidecar is present.
- A corrupt database is renamed to `<db>.corrupt-<unix_secs>` (plus `-wal`/
  `-shm` sidecars) by `quarantine_corrupt`, then a fresh database is created;
  `HistoryStore::recovered_from` records the quarantined path. Corrupt DBs
  never fail startup.

## Entry/hash fields (task 21)

Command entries are built by `crates/terminal-history/src/capture.rs`:
`text_hash` is the 32-byte SHA-256 of the normalized text (trailing `\r`,
spaces and tabs stripped via `normalize_text`; internal whitespace and case
kept); `ts_utc`/`first_ts_utc` are fixed-width `YYYY-MM-DDTHH:MM:SS.sssZ`
(`format_ts_utc`); `seq` is per pane; `text` is truncated to
`command_max_bytes` (16 KiB) with a `…` marker; exclude patterns and redactions
are applied **before** hashing and storage.

## Write-time coalescing fields (task 22)

Coalescing is done by the writer (`output::write_entry`), never by queries.
When the new entry has the same `(pane_id, kind, text_hash)` as the last row
of that pane within `dedup_window_ms` (1000 ms, compared via same-pane
`ts_mono_ns`), the existing row is updated: `ts_utc` and `ts_mono_ns` move to
the latest occurrence and `dup_count` increments; `first_ts_utc` and `seq`
stay at the first occurrence. `InsertOutcome::{Inserted(id), Coalesced(id,
dup_count)}` reports the outcome. Outside the window (or for a different
kind/hash) a new row is inserted.

## Writer queue and flush (task 23)

`crates/terminal-history/src/writer.rs`: `WriterQueue` is a bounded in-memory
queue (`queue_max_bytes` 2 MiB / `queue_max_entries` 4096, B5). `enqueue`
never blocks the producer; when full it drops the oldest `output` entries
first (commands kept when possible) and counts `dropped_output` /
`dropped_command` / `dropped_closed`. `HistoryWriter::spawn` runs a reader
thread that pops up to `batch_entries` (256) entries or waits `flush_ms`
(250 ms), writes the batch inside one transaction with write-time coalescing,
and `shutdown()` closes the queue, drains everything still queued in one
transaction and **joins** the writer thread, reporting whether it finished
within `SHUTDOWN_FLUSH_MS` (500 ms). The budget is a report, never a reason to
detach: the writer owns the SQLite connection and a detach would drop the
final flush. A disk-full or read-only SQLite error calls `note_disk_full()`:
indexing stops, one `disk_full_warnings` is recorded and the remaining queue
is dropped (the writer thread still exits promptly on `close()`).

## Query/index semantics (task 24)

`run_query` uses the indexes exactly as ordered tuples:
`idx_entries_pane_ts(pane_id, ts_utc DESC, id DESC)` for tier 0,
`idx_entries_pane_ts`/`idx_entries_session_pane_ts` for tier 1 group entry
fetches, and `idx_entries_ts(ts_utc DESC, id DESC)` for tier 2/global.
Cursors encode `tier:ts_utc|id[|pane]`; FTS queries go through
`history_fts MATCH` (quoted terms) with a `LIKE` fallback marked `partial`.
`EXPLAIN QUERY PLAN` assertions in `crates/terminal-history/tests/ordering.rs`
confirm index use and no full table scan for the ordered tiers.

## Retention and prune order (task 26)

`run_retention` applies, in order: per-pane caps (`max_entries_per_pane` 50k
or `max_bytes_per_pane` 8 MiB, whichever first; `keep_commands` prunes output
rows before command rows), the global DB cap (`max_db_bytes` 128 MiB measured
as DB + `-wal` + `-shm`; closed panes first, then inactive sessions, active
pane protected), and optional age pruning (`max_age_days`, active pane
protected). Deletes always follow the FK-safe order entries → orphan panes →
orphan sessions under `ON DELETE RESTRICT`, run in ~10k-row chunks
(`RETENTION_CHUNK_ROWS`) with `PRAGMA wal_checkpoint(PASSIVE)` between chunks,
and report `RetentionStats { pruned_entries, pruned_panes, pruned_sessions,
chunks }`. Retention runs at startup, on idle and at threshold crossings on
the writer path, never on the UI thread.

## Reset and clear (task 27)

`terminal --clear-history --yes` calls `privacy::clear_history(db_path)`,
which removes `<db>`, `<db>-wal` and `<db>-shm`; without `--yes` it prints a
refusal and exits 2. After clearing, opening the store creates a fresh empty
database with the v1 schema.

## Config paths and modes (task 30)

`layouts.toml` defaults to `$XDG_CONFIG_HOME/terminal/layouts.toml` (Linux)
or `~/Library/Application Support/terminal/layouts.toml` (macOS), with
`terminal.toml` beside it
(`crates/terminal-config/src/layouts.rs` `default_layouts_path` /
`default_terminal_config_path`). Recommended mode `0600` for the file and
`0700` for the directory (starting locations may reveal filesystem paths).

## layouts.toml format, mode and atomic save (task 32)

`layouts.toml` is TOML schema v1 saved by a whole-document serialize after an
edit round-trip (`save_layouts`, `save_layout`, `delete_layout`); the write is
atomic (temp file in the same directory, fsync, rename) with mode `0600` and
directory `0700`; a failed write leaves the original unchanged and no temp
files behind. Other layouts in the file are preserved. Command provenance is
preserved only from layout-origin commands and only when opted in.

## WAL, checkpoint and maintenance (task 42)

`crates/terminal-history/src/maintenance.rs`: `wal_size_bytes`,
`checkpoint_truncate` (`PRAGMA wal_checkpoint(TRUNCATE)`, returns before/after
WAL size), `release_memory` (`PRAGMA shrink_memory`),
`periodic_maintenance` (truncate + release only when the WAL reaches
`WAL_CHECKPOINT_THRESHOLD_BYTES = 2 MiB`), and `backfill_batched` (transactions
of `batch_entries` rows with a checkpoint between batches when the WAL
threshold is reached, reporting `BackfillStats { inserted, coalesced, batches,
checkpoints, peak_wal_bytes }`). The history writer thread runs
`periodic_maintenance` after every batch. All DB work stays on the writer
thread; no helper subprocess was needed (measured RSS settles after the crawl
and stays flat while idle — see task 42 evidence in
[docs/spec-memory-budget.md](spec-memory-budget.md)).

## Backup, export and restore

- **History database (local-only):** stop the app (or let the writer thread
  flush on shutdown — `SHUTDOWN_FLUSH_MS = 500`), then copy
  `history.sqlite3` together with its `-wal` and `-shm` sidecars (or run
  `PRAGMA wal_checkpoint(TRUNCATE)` first so the main file is complete).
  Restore by copying the files back with mode `0600` in a `0700` directory. A
  copied WAL is truncated/checkpointed automatically on the next open.
- **Reset/clear:** `terminal --clear-history --yes` (library:
  `terminal_history::clear_history`) removes the database and its `-wal`/
  `-shm` sidecars; without `--yes` the CLI refuses (exit 2) and touches
  nothing. A fresh store with schema v1 is created on the next open.
- **Migration procedure:** `PRAGMA user_version` is the schema version (v1).
  On open, `ensure_schema` applies the additive DDL, bumps `user_version`
  when lower, and runs the FTS integrity check; a database with a newer
  version is rejected with `HistoryError::NewerSchema` (never downgraded).
  Back up the database before a major version bump.
- **Corrupt recovery:** a corrupt database is renamed to
  `<db>.corrupt-<unix_secs>` (with its sidecars) and a fresh database is
  created; startup never fails and `HistoryStore::recovered_from` reports the
  quarantined path.
- **Layouts and profiles:** `layouts.toml` and `terminal.toml` are plain TOML
  text under the per-OS config directory (mode `0600`/`0700`). Back them up by
  copying the files; export a single layout with
  `terminal --export-layout NAME PATH` and import with
  `terminal --import-layout PATH [--rename ID]`. Saves are atomic (temp file
  + fsync + rename) and preserve other layouts; a corrupt/invalid file is
  rejected with a clear parse error rather than partially applied.

### Executed procedure check (task 47)

`crates/terminal-history/tests/storage_format.rs` runs on a fixture database:
creates a store, verifies the `sqlite_master` objects and PRAGMA values match
this document, checks FTS trigger integrity, runs a checkpoint, clears the
database with `clear_history`, reopens a fresh store and confirms an empty
schema. The `layouts.toml`/`terminal.toml` formats are covered by
`crates/terminal-config/tests/{save,schema,profiles,config_reference}.rs`.

## Tests

`crates/terminal-history/tests/store_schema.rs`: pragmas/migrations, FTS
trigger sync + integrity-check after insert/update/delete, FK RESTRICT delete
order, newer-version rejection, corrupt rename + fresh open, WAL truncate on
reopen, per-OS path helpers, 0600 file mode.
