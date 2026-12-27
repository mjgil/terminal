# Security and privacy policy (OSC 8, clipboard, history)

Status: **Implemented** (v1 policy verified against tests, task 48; final hardening in beta) · Last updated: 2026-12-26  
Related: [multipane spec](spec-multipane.md) (MP-9, MP-10) ·
[storage format](storage-format.md) ·
[history index](spec-history-index.md) · [memory budget](spec-memory-budget.md) ·
[architecture](architecture.md)

## Threat model and scope

In scope for v1:

- **Malicious or buggy terminal output** — escape-sequence payloads (OSC 8
  hyperlinks, OSC 52 clipboard, over-cap OSC/CSI/UTF-8), large floods and
  resize storms must be bounded and never crash or grow memory unboundedly
  (`docs/spec-memory-budget.md` MEM-1..MEM-14).
- **Accidental local data exposure** — the history database, shell command
  lines, working directories in layouts/profiles and clipboard contents are
  protected by file modes (`0600`/`0700`), default-off output capture,
  best-effort redaction/exclusion before storage, and counts-only diagnostics.
- **Resource exhaustion on a shared host** — bounded queues, scrollback and
  cache caps; the optional `--memory-max` launcher isolates the app in a
  systemd user scope so the calling shell survives exhaustion.

Out of scope / explicit boundaries:

- **Network exposure:** v1 has no network listeners, no remote control plane,
  no telemetry and no history sync — all data is local-only. A future UNIX
  socket / control-plane API (agent surface, session server) is out of scope
  for v1 and must define its own authentication/authorization, per-user socket
  location and opt-in defaults before shipping.
- **Sibling processes and child shells:** memory budgets cover the app process
  only; shell children and GPU drivers are measured separately (and are
  outside the macOS RSS watchdog).
- **Physical access / root:** file modes and local SQLite storage are not a
  defense against an attacker with root or physical disk access.
- **Best-effort redaction limits:** exclude patterns and literal redactions
  cannot catch every secret form in arbitrary shell text; users who need
  stronger guarantees should disable output capture (the default) and clear
  history as needed.

## Data and actions

| Concern | Default | Action / control |
| --- | --- | --- |
| Command capture | on (local-only) | `history.enabled = false` disables capture entirely |
| Output capture | **off** | opt in with `history.store_output = true` (64 KiB entry cap, echo/alt-screen/CR rules) |
| Redaction / exclusion | default policy | `default_policy()` excludes `*password=*`, `*Bearer *`, `*TOKEN=*`, `*SECRET=*`, `*api_key=*`, `*PRIVATE KEY*` and masks `--password=`, `Bearer `, API-key assignments before hashing/storage |
| History DB | local SQLite, `0600`/`0700` | clear with `terminal --clear-history --yes` (`clear_history`), export/backup per `storage-format.md` |
| Layouts/profiles | `0600`/`0700` TOML | `--export-layout`/`--import-layout`, atomic saves, no commands captured live |
| Clipboard (OSC 52) | writes allowed ≤ 1 MiB, reads denied | `Osc52Policy`/`Osc52Config` toggles, `osc_refused` counter |
| Clipboard (copy buffer) | bounded to 1 MiB | `bound_copy`, trailing-space trim |
| OSC 8 hyperlinks | never auto-open, allowlist http/https/mailto | modified click + confirmation for credentials; unknown schemes rejected |
| Logs / diagnostics | counts/flags only | `HistoryDiagnostics`, `format_transition`, no history/secret text |
| Memory cap | opt-in | `--memory-max SIZE` systemd user scope (caller shell outside), macOS sampled RSS watchdog |

## OSC 8 hyperlinks (MP-10)

Implemented in `crates/terminal-core/src/osc.rs` (bounded intern table/spans)
and `apps/terminal/src/osc_bind.rs` (`classify_uri`, `may_open_uri`,
`HyperlinkPolicy`); tests in `crates/terminal-core/tests/osc.rs` and
`apps/terminal/tests/osc_bind.rs`.

- **Never auto-open.** A link opens only on an explicit modified click
  (`Cmd+click` macOS, `Ctrl+click` Linux) or the pane context-menu "Open Link".
- **Default allowlist:** `http`, `https`, `mailto`. Other schemes (`file:`,
  `javascript:`, `data:`, custom) are rejected unless
  `hyperlinks.allow_unknown_schemes = true` (default `false`).
- **Embedded credentials** (`scheme://user[:pass]@host`) require an explicit
  confirmation before opening.
- **Control characters** are stripped before storage, display and opening
  (`sanitize_text`); URIs are capped at 2 KiB and params at 256 B in the core.
- **Hover status line** shows the destination URI (`HyperlinkLog::status_line`)
  without opening it.
- **Opener:** the platform default opener is invoked directly (no shell).

## OSC 52 clipboard (MP-9)

- Writes are allowed by default up to `clipboard_max_bytes` (1 MiB); oversize
  payloads are refused by the core with `osc_refused`.
- Read queries (`52;<sel>;?`) are denied by default and never answered by the
  core; an app that opts in surfaces a `ClipboardEvent::ReadQuery` instead.
- `Osc52Policy` lets the app deny writes (`write_allowed = false`).
- `apps/terminal/src/selection.rs` (`Osc52Config { write_allowed: true,
  read_allowed: false }`, `Osc52Stats` counters, `osc52_write`/`osc52_read`)
  enforces the same boundary at the app layer: oversize or denied writes are
  counted in `writes_denied`, read queries in `reads_denied`. Copy buffers are
  bounded to `COPY_MAX_BYTES` (1 MiB).

## Titles (OSC 0/2)

- Titles are control-character-stripped, trimmed and truncated to 256
  characters (`sanitize_title`); a user-pinned title overrides OSC titles
  (`TitleBinding::pin`/`unpin`).

## Isolation of `--memory-max` launches (task 40)

`terminal --memory-max SIZE` runs the app inside a transient systemd user
scope (`MemoryHigh < MemoryMax`, `MemorySwapMax=0`, `TasksMax`, `OOMPolicy=kill`)
while the caller shell stays outside the unit, so exhausting the budget kills
only the scoped app, never the invoking shell. Requirements (user manager,
delegated cgroup v2 memory controller, session bus) are verified before launch
and the command refuses with a clear error when unavailable — no silent
unscoped fallback. Only the listed GUI/session environment variables are
forwarded into the scope.

## Log hygiene for memory pressure (task 39)

Pressure transition logs (`apps/terminal/src/pressure.rs::format_transition`)
contain only level names (`normal`/`elevated`/`high`/`critical`), action kinds
and the `lazy_restore` flag — never command or output text, and never secrets.
The `--memory-report` output is counts/bytes only.

## Review checklist (task 48)

- [x] History DB file `0600`, directory `0700` — `tests/privacy.rs` (`unix_mode`), `tests/store_schema.rs` (`open_with_recovery_sets_private_file_mode_on_unix`).
- [x] `history.enabled = false` writes nothing; output capture defaults off — `tests/privacy.rs`, `tests/output_capture.rs`.
- [x] Redaction/exclusion applied before hash/storage for commands and opt-in output — `tests/privacy.rs`, `tests/capture.rs`.
- [x] Clear removes DB + WAL/SHM and leaves a fresh store; unconfirmed CLI refuses — `tests/privacy.rs`, `tests/cli_clear_history.rs`.
- [x] Diagnostics/errors/logs contain counts only, never text — `tests/privacy.rs`, `tests/memory_pressure.rs` (`transcript` log hygiene).
- [x] OSC 52 write ≤ 1 MiB, read denied by default, toggles — `crates/terminal-core/tests/osc.rs`, `crates/terminal-core/tests/osc_bounds.rs`, `apps/terminal/tests/selection.rs`.
- [x] OSC 8 allowlist/credential confirmation/no auto-open — `apps/terminal/tests/osc_bind.rs`.
- [x] `--memory-max` isolation and refusal (no silent fallback) — `apps/terminal/tests/memory_max.rs`.
- [x] No network code in `terminal-history` or the app; local-only — code review (`rg TcpStream`/`reqwest`).
- [x] Links from history, memory and multipane specs resolve — `bash scripts/check-docs.sh`.

## History privacy and log hygiene (task 27)

- **Permissions:** the history database file is `0600` and its directory
  `0700` (`crates/terminal-history/src/schema.rs`; verified with
  `unix_mode` in `tests/privacy.rs`).
- **Defaults:** `history.enabled = true`, **`history.store_output = false`**
  (output capture off). `default_private_config()` returns this default;
  `default_policy()` provides best-effort exclude patterns (`*password=*`,
  `*--password*`, `*Bearer *`, `*SECRET=*`, `*TOKEN=*`, `*api_key=*`,
  `*PRIVATE KEY*`) and literal redactions (`--password=`, `Bearer `,
  `ANTHROPIC_API_KEY=`, `OPENAI_API_KEY=`, `GITHUB_TOKEN=`), applied to both
  command capture and (when opted in) output capture **before hashing and
  storage**. Redaction is best-effort on arbitrary output.
- **Clear/reset:** `terminal --clear-history --yes` (or the library
  `clear_history(db_path)`) removes the DB and its `-wal`/`-shm` sidecars;
  without `--yes` the CLI refuses (exit code 2) and leaves the database
  untouched. A fresh store opens afterwards.
- **Log hygiene:** diagnostics (`HistoryDiagnostics`) and errors report
  counts/flags only — never command or output text; `error_mentions_text`
  checks rendered errors for leaks.
- **Local only:** history stays in the local SQLite file; nothing in
  `terminal-history` performs network I/O.

## History privacy

- Command capture is local-only and redacted; **output capture is off by
  default** (`HistoryConfig::store_output = false`, HIST-2).
- History DB lives in the user's local data directory; see
  [spec-history-index.md](spec-history-index.md) and
  [spec-memory-budget.md](spec-memory-budget.md) B5–B7 for caps and retention.
