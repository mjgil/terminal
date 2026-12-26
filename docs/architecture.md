# Architecture

```
crates/terminal-core       pure library, no UI, no external dependencies
  src/lib.rs               Terminal, Cell, ParseState: VT parser + screen grid
                           + cursor + formatter (line_text / screen_text)
  tests/core_api.rs        core behavior tests

apps/terminal              egui/eframe binary
  src/main.rs              CLI mode dispatch, windowed app bootstrap
  src/cli.rs               --help, --version, --check (headless smoke test)
  src/session.rs           portable-pty session: spawn $SHELL, reader thread,
                           writer, resize, cleanup on drop
  src/app.rs               TerminalApp: drain PTY output into terminal-core,
                           forward keyboard input, paint the grid + cursor
```

## Pipeline

1. **PTY** — `Session::spawn` opens a PTY with `portable-pty`, starts `$SHELL`
   (default `/bin/sh`) with `TERM=xterm-256color`, clones a reader, takes a
   writer, and forwards output chunks on an `mpsc` channel.
2. **Parsing** — `TerminalApp::update` drains the channel and feeds bytes to
   `terminal_core::Terminal::feed_bytes`. The parser is byte-oriented:
   - ground state handles printable ASCII, UTF-8 decoding across chunks,
     CR/LF/BS/TAB, BEL and ESC;
   - ESC state handles `[` (CSI), `]` (OSC), `7`/`8` (save/restore cursor), and
     `c` (reset);
   - CSI state collects parameters until a final byte and handles cursor
     positioning/movement, erase line/display, save/restore, and ignores
     SGR/modes/scroll-region for now;
   - OSC text is skipped until BEL (`0x07`) or ST (`ESC \`).
3. **Screen** — `Terminal` stores a `rows * cols` grid of `Cell { ch }` and a
   cursor with pending-wrap semantics (writing at the last column arms a wrap;
   the next printable wraps to the next line, scrolling at the bottom row).
4. **Render** — `TerminalApp::draw` paints each trimmed screen line with
   `egui::FontId::monospace` and overlays a cursor rectangle;
   `request_repaint_after(16ms)` keeps the PTY channel polled at roughly 60 Hz.
   `TerminalApp::sync_grid_size` fits the grid to the available pixel area and
   forwards the new rows/cols to both `Terminal::resize` and the PTY
   (`TIOCSWINSZ` via `Session::resize`).
5. **Input** — `TerminalApp::forward_input` converts `Event::Text` to UTF-8
   bytes and maps special keys (Enter, Backspace, Tab, Escape, arrows, Home,
   End, Delete, PgUp/PgDn) plus Ctrl+A..Z to terminal byte sequences, then
   writes them to the PTY master.

## License policy (0BSD)

- Original code in this repository is `0BSD`.
- Shipped dependencies must be permissive: `0BSD`, `MIT`, `Apache-2.0`,
  `ISC`, `BSD-2-Clause`, `BSD-3-Clause`, `Zlib`, `Unicode-*`, `FTL`.
- `GPL-*`, `AGPL-*`, `LGPL-*`, `MPL-*`, `BUSL-*` are not used in the shipped
  binary. A release audit should run `cargo deny` / license enumeration and
  regenerate [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).
- Do not copy code from GPL/AGPL/BUSL terminals (`kitty`, `iTerm2`, `cmux`, …).

## Roadmap

- **Core conformance**: full ECMA-48/xterm sequence coverage, SGR attributes,
  256/24-bit colour, wide/CJK/grapheme handling, alternate screen, scroll
  regions, reflow/resize semantics, OSC 8/52/133/9/99/777 events, bracketed
  paste and mouse modes, Kitty keyboard + graphics protocols.
- **Renderer**: move from egui painter to a GPU cell grid (wgpu; Metal on
  macOS, Vulkan/GL on Linux), glyph atlas, shaping via HarfBuzz/swash,
  ligatures, IME preedit, damage tracking and synchronized output.
- **Session**: resize plumbing, scrollback/search, tabs/splits, persistent
  session server, SSH/remote workspaces.
- **Agent surface**: OSC 9/99/777 notification bus + CLI, pane metadata (cwd,
  git branch, PR, ports), UNIX socket JSON API, structured state/screen export.
- **Release**: cargo-deny + REUSE/SPDX gate, SBOM, macOS bundle signing,
  Linux packages (deb/rpm/Flatpak/Nix).
