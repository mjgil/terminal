# Architecture

```
crates/terminal-core       pure library, no UI, no external dependencies
  src/lib.rs               Terminal, Cell, Color, Attrs, ParseState: VT parser
                           + screen grid + cursor + pen + formatter
  tests/core_api.rs        core behavior tests

crates/terminal-history    SQLite WAL/FTS5 history store, no UI, no PTY
  src/lib.rs               HistoryStore, normalize_text, text_hash
  src/config.rs            HistoryConfig (output capture defaults off)
  src/entry.rs             EntryKind, HistoryEntry
  src/capture.rs           command-capture pipeline: OSC 133 windows,
                           fallback submitted lines, 16 KiB truncation, UTC
                           timestamps, normalized SHA-256, exclude/redaction
  src/privacy.rs           default redaction/exclude policy, clear_history,
                           counts-only diagnostics, unix mode helper
  src/retention.rs         retention/pruning: per-pane caps, global DB cap,
                           10k-row chunks, FK-safe delete order, age prune,
                           RetentionStats counters
  src/maintenance.rs       WAL checkpoint threshold, batched backfill with
                           checkpoints, PRAGMA shrink_memory release
  src/writer.rs            bounded writer queue (B5), batched transactions,
                           shutdown flush, disk-full handling, writer thread
  src/search.rs            FTS5 query sanitization, LIKE fallback pattern,
                           off-UI SearchWorker with debounce/stale cancel
  src/ordering.rs          tiered queries (pane-grouped, scope-flat, global),
                           FTS/LIKE variants, cursors, pagination
  src/output.rs            opt-in output capture (echo/CR/alt-screen rules,
                           64 KiB entry cap) and write-time coalescing
  src/error.rs             HistoryError
  src/query.rs             HistoryQuery, HistoryPage, HistoryScope
  src/retention.rs         retention chunk/shutdown constants
  src/store.rs             HistoryStore handle + writer queue types
  src/schema.rs            schema v1 DDL, pragmas, migrations, WAL truncate,
                           corrupt-DB quarantine, per-OS path helpers
  deps: rusqlite (bundled), sha2

crates/terminal-config     layouts.toml/terminal.toml schema v1, no UI, no PTY
  src/lib.rs               LayoutsFile, Layout, TabSpec, PaneSpec, Profile,
                           StartLocation, LayoutError, ConfigError
  src/schema.rs            versioned TOML schema types
  src/profiles.rs          named launch/appearance profile defaults
  src/terminal_toml.rs     terminal.toml loader, ProfileSet, validation,
                           profile > inherit start-location precedence
  src/resolution.rs        StartLocation parsing + resolution
  src/launch.rs            starting-location resolution, profile launch plan,
                           env merge, argv[0] PATH resolution, hold behavior
  src/layouts.rs           layouts.toml parse, active_pane path resolution,
                           per-OS default paths
  src/validate.rs          strict structural validation
  src/save.rs              provenance-aware atomic save/load, SaveOptions,
                           save_layout/delete_layout/copy_layout
  src/error.rs             LayoutError, ConfigError
  deps: serde (derive), toml

apps/terminal              egui/eframe binary + `terminal` lib for tests
  src/main.rs              CLI mode dispatch, windowed app bootstrap
  src/lib.rs               library surface (session, session_manager)
  src/cli.rs               --help, --version, --check, --clear-history, layout
                           verb dispatch (Mode::Layout / run_layout_cli)
  src/layout_cli.rs        headless layout verbs (list/show/delete/save/
                           export/import) and exit codes
  src/layout_cli_args.rs   layout CLI argument parsing and conflict checks
  src/session.rs           portable-pty session: spawn $SHELL, reader thread,
                           writer, resize, cleanup on drop
  src/arrange.rs           pane swap in the tree, tab reorder, v1.1 move note
  src/pressure.rs          memory pressure monitor: meminfo/cgroup signals,
                           level evaluation, single transition events,
                           lazy restore, status line, log-safe formatting
  src/cache.rs             byte-budgeted LRU caches, admission refusal,
                           MEM-11 eviction order, pressure ladder actions,
                           live registry protection, thread budget
  src/render_scratch.rs    reusable per-frame render buffers, bounded glyph
                           atlas LRU, same-style row runs
  src/memory_max.rs        --memory-max launcher: size parsing, systemd scope
                           args, requirement refusal, cgroup verification,
                           macOS RSS watchdog
  src/memory_gate.rs       RSS regression gate (rolling baseline band + B1
                           ceiling) and baseline JSON parsing
  src/memory.rs            memory counters, pressure level, --memory-report
  src/resize.rs            divider geometry/hit-test, ratio drag + clamp,
                           keyboard resize, equalize, zoom/unzoom layout
  src/lifecycle.rs         pane/tab lifecycle: Failed/Exited states, retry and
                           restart spawn requests, close confirmations,
                           next-pane-close outcomes, starting-location
                           inheritance and missing-cwd fallback warnings
  src/selection.rs         selection state (cell/word/line), plain-text
                           extraction, bounded copy buffer, clipboard sink,
                           OSC 52 policy config/counters (MP-9)
  src/osc_bind.rs          app-layer bindings: IME preedit/commit, bracketed
                           paste framing, OSC 0/2 title binding + pin,
                           OSC 8 policy (allowlist/credentials), OSC 133
                           prompt hook, OSC 52 policy
  src/history_nav.rs       history preview actions (copy/insert/jump/send),
                           gated per-pane Up/Down navigation
  src/history_ui.rs        history picker overlay state: sections, scope
                           toggle, truncation/highlighting, keyboard nav
  src/focus.rs             focus hit-testing, directional/cycle navigation,
                           key/wheel routing, focus_follows_mouse config
  src/scrollback_view.rs   per-pane scrollback viewport state (MP-8):
                           independent offset, wheel/page/key scrolling,
                           follow-tail rules, indicator, viewport window
  src/scrollback_paint.rs  paints the compact ring window + scroll indicator
  src/pane_render.rs       tab bar, pane pixel rects from the layout tree,
                           focus border/accent, per-pane grid painting
                           from borrowed cells, title/cwd header
  src/pane_tree.rs         PaneId/SessionId, binary split tree, SplitAxis
                           action mapping, minimum-size-aware layout,
                           split/close/focus rules (ADR-0001)
  src/session_manager.rs   bounded per-pane queues (B4: 256 KiB queued,
                           64 KiB/frame drain, blocking reader backpressure),
                           round-robin SessionManager drain, 512 KiB reader
                           stacks with ThreadAccounting, close joins reader
  src/app.rs               TerminalApp: drain PTY output into terminal-core,
                           forward keyboard input, paint cells + cursor
  assets/terminal.svg      icon (Linux scalable icon)
  assets/terminal.png      256px icon generated by scripts/make-icon.py
```

## Specifications

- [Multi-pane model](spec-multipane.md) — tabs, split tree, focus, resize, broadcast, iTerm2/Terminator parity.
- [History index](spec-history-index.md) — per-pane and global history, ordering (current-session panes first, then most recent overall), retention.
- [Layouts and profiles](spec-layouts-and-profiles.md) — saved multi-pane layouts and single-pane tabbed configurations with/without starting locations.
- [Memory budget](spec-memory-budget.md) — bounded memory, pressure ladder and SQLite limits.
- [Documentation plan](documentation-plan.md) and [docs index](README.md).

## Pipeline

1. **PTY** — `SessionManager::spawn_pane` opens a PTY with `portable-pty`,
   starts `$SHELL` (default `/bin/sh`) with `TERM=xterm-256color`, clones a
   reader, takes a writer, and starts a reader thread (`stack_size` 512 KiB,
   accounted in `ThreadAccounting`) that pushes into the pane's bounded
   `PaneQueue` (≤256 KiB, blocking when full so the PTY fd provides kernel
   backpressure). `SessionManager::drain_frame` drains at most 64 KiB per pane
   per frame round-robin so one noisy pane cannot starve another;
   `close_pane`/`close_all` close the queue, terminate the child and join the
   reader. `Session::spawn` (mpsc) remains for the single-pane smoke path.
2. **Parsing** — `TerminalApp::update` drains the channel and feeds bytes to
   `terminal_core::Terminal::feed_bytes`. The parser is byte-oriented:
   - ground state handles printable ASCII, UTF-8 decoding across chunks,
     CR/LF/BS/TAB, BEL and ESC;
   - ESC state handles `[` (CSI), `]` (OSC), `7`/`8` (save/restore cursor and
     pen), and `c` (reset);
   - CSI state collects parameters until a final byte and handles cursor
     positioning/movement (`H f A B C a D E F G`, backtick, `d e`), erase
     (`J K X`), insert/delete (`@ P L M`), scroll (`S T`), SGR attributes and
     colours (`m`), cursor save/restore (`s u`), DSR replies (`n` -> queued,
     `take_replies()`), SM/RM modes incl. private `?1/?7/?25/?47/?1047/?1049`
     (`crates/terminal-core/src/modes.rs`, `conformance.rs`), and DECSTBM
     scroll regions (`r`) that constrain `CSI S/T` and bottom-margin line
     feeds;
   - OSC text is buffered with per-class MEM-1 bounds until BEL (`0x07`) or ST
     (`ESC \`), then exposed as a bounded `OscPayload` via `take_osc()`;
     over-cap/unknown payloads are discarded with `DiscardCounters`
     (`crates/terminal-core/src/bounds.rs`);
   - all parser buffers are bounded (CSI 256 B, UTF-8 4 B, small OSC 8 KiB,
     OSC 52 write 1 MiB default) with discard counters; history-entry
     truncation helpers (`truncate_command`, `truncate_output_line`) never
     truncate the displayed grid;
   - accepted OSC payloads are dispatched per class in `osc.rs`: OSC 0/2
     sanitized title (`title()`), OSC 8 bounded hyperlink intern table with
     per-row `(start_col,end_col,hyperlink_id)` spans (`HyperlinkTable`,
     `take_hyperlink_event*`), OSC 133 shell-integration marks
     (`last_prompt_mark`/`take_prompt_mark`), OSC 52 clipboard write/read
     marker (`take_clipboard_event`); unknown/over-cap OSC ignored with
     counters;
   - the full sequence matrix lives in [protocol-coverage.md](protocol-coverage.md).
3. **Screen** — `Terminal` stores a `rows * cols` grid of
   `Cell { ch, fg, bg, attrs }` (see `crates/terminal-core/src/cell.rs`) plus
   a pen (`pen_fg`, `pen_bg`, `pen_attrs`); width/combining handling lives in
   `width.rs`/`wide.rs` (wide chars use a `CONTINUATION` cell, combining marks
   are bounded per cell), mouse/paste encoding in `input.rs`, and modes in
   `modes.rs`; scrollback lives in `crates/terminal-core/src/scrollback.rs`
   as compact `ScrollbackLine { text, StyleRun runs, width, wrapped }` lines
   (never dense cells), capped at 5000 lines / 2 MiB encoded bytes with
   oldest-first eviction, a clamped viewport offset, and `ScrollbackEvent`
   completion events for history capture; lines leave the top of the main
   screen into the ring when the scroll region starts at row 0
   applied to every printed cell. `Color` is `Default`, `Indexed(u8)` or
   `Rgb(u8, u8, u8)`; `Attrs` carries bold, dim, italic, underline, blink,
   reverse, hidden and strike. The cursor has pending-wrap semantics (writing
   at the last column arms a wrap; the next printable wraps to the next line,
   scrolling at the bottom row). `resize` preserves the top-left overlap.
4. **Render** — `TerminalApp::draw` paints the tab bar
   (`paint_tab_bar`) and each pane's pixel rect from the layout tree
   (`pane_rects`), lays out the grid per pane via `CellMetrics::grid_size`
   (calling `Terminal::resize`/`Session::resize` for that pane only when the
   grid changes, MP-5), and paints borrowed cells without cloning the grid
   (`paint_pane`: background, glyph, underline, strike, cursor for the focused
   pane, plus the accent/neutral `paint_focus_border` and a title/cwd header).
   `Color` resolves to an egui `Color32` (xterm 16-colour palette, 6x6x6 cube,
   grayscale ramp; bold brightens base colours); `request_repaint_after(16ms)`
   keeps the PTY channel polled at roughly 60 Hz. Single-pane grid fitting
   to the available pixel area and forwards the new rows/cols to both
   `Terminal::resize` and the PTY (`TIOCSWINSZ` via `Session::resize`).
5. **Input** — `TerminalApp::forward_input` converts `Event::Text` to UTF-8
   bytes and maps special keys (Enter, Backspace, Tab, Escape, arrows, Home,
   End, Delete, PgUp/PgDn) plus Ctrl+A..Z to terminal byte sequences, then
   writes them to the PTY master.

## License policy (0BSD)

- Original code in this repository is `0BSD`; every source file carries a
  SPDX copyright and license tag (REUSE spec 3.3, `REUSE.toml`,
  `LICENSES/0BSD.txt`).
- Shipped dependencies must be permissive. The allow-list is `deny.toml`:
  `0BSD`, `MIT`, `Apache-2.0` (incl. `WITH LLVM-exception`), `ISC`,
  `BSD-2-Clause`, `BSD-3-Clause`, `Zlib`, `BSL-1.0`, `Unlicense`,
  `Unicode-3.0`, `OFL-1.1`, `LicenseRef-UFL-1.0`.
- `GPL-*`, `AGPL-*`, `LGPL-*`, `MPL-*`, `BUSL-*`, `SSPL` and unknown licenses
  are rejected (`cargo deny check licenses bans sources`), together with
  unknown registries/git sources and wildcard dependencies.
- Do not copy code from GPL/AGPL/BUSL terminals (`kitty`, `iTerm2`, `cmux`, …).
- CI runs `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --release
  --workspace`, `cargo deny check licenses bans sources` and `reuse lint`
  (`.github/workflows/ci.yml`). Release audits regenerate
  [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).

## Architecture decision records

- [ADR-0001: Pane tree model, split axis mapping and minimum-size layout](decisions/ADR-0001-pane-tree-model.md)
- [ADR-0002: History storage, ordering, dedup and FTS schema](decisions/ADR-0002-history-storage.md)
- [ADR-0003: Memory budgets, pressure policy and launcher hard cap](decisions/ADR-0003-memory-pressure-policy.md)

## Roadmap

Documentation for the next slices is specified in [docs/README.md](README.md):

- **Multi-pane**: tabs, split trees, focus, resize, zoom, broadcast
  ([spec-multipane.md](spec-multipane.md)); saved layouts and profiles
  ([spec-layouts-and-profiles.md](spec-layouts-and-profiles.md)).
- **History**: per-pane + global indexed history and ordering
  ([spec-history-index.md](spec-history-index.md)).
- **Memory**: bounded budgets, low-memory degradation and SQLite limits
  ([spec-memory-budget.md](spec-memory-budget.md)).

- **Core conformance**: wide/CJK/grapheme handling, alternate screen, scroll
  regions, reflow/resize semantics, OSC 8/52/133/9/99/777 events, bracketed
  paste and mouse modes, Kitty keyboard + graphics protocols.
- **Renderer**: move from egui painter to a GPU cell grid (wgpu; Metal on
  macOS, Vulkan/GL on Linux), glyph atlas, shaping via HarfBuzz/swash,
  ligatures, IME preedit, damage tracking and synchronized output.
- **Session**: scrollback/search, tabs/splits, persistent session server,
  SSH/remote workspaces.
- **Agent surface**: OSC 9/99/777 notification bus + CLI, pane metadata (cwd,
  git branch, PR, ports), UNIX socket JSON API, structured state/screen export.
- **Release**: SBOM, macOS bundle signing, Linux packages (deb/rpm/Flatpak/Nix).
