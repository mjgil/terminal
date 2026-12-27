# Security and privacy policy (OSC 8, clipboard, history)

Status: **Draft** (v1 policy; final hardening in beta) · Last updated: 2026-12-26  
Related: [multipane spec](spec-multipane.md) (MP-9, MP-10) ·
[history index](spec-history-index.md) · [memory budget](spec-memory-budget.md) ·
[architecture](architecture.md)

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

## History privacy

- Command capture is local-only and redacted; **output capture is off by
  default** (`HistoryConfig::store_output = false`, HIST-2).
- History DB lives in the user's local data directory; see
  [spec-history-index.md](spec-history-index.md) and
  [spec-memory-budget.md](spec-memory-budget.md) B5–B7 for caps and retention.
