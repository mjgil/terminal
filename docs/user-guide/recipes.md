# Daily-driver recipes and supported apps

Status: **Draft** (task 44; final verification in task 53) · Last updated: 2026-12-26  
Related: [layouts and profiles](layouts.md) · [keybindings](keybindings.md) ·
[testing and benchmarks](../testing-and-benchmarks.md)

## Supported interactive apps

| App | What it exercises | Verified by |
| --- | --- | --- |
| `vim` | alt screen (`?1049`), DSR/CPR replies, reverse-video status line, wide/CJK text, resize | `crates/terminal-core/tests/daily_driver.rs` `vim_*` fast subset |
| `htop` | alt screen, scroll regions (`CSI r`), mouse modes `?1003`/`?1006`, refresh redraw | `htop_like_*` fast subset |
| `tmux` | OSC 0/2 titles, OSC 52 clipboard write, OSC 133 shell marks, bracketed paste `?2004` | `tmux_like_*` fast subset |
| `less` | alt screen paging, reverse-video search highlight, wrap | `less_like_*` fast subset |

All four are covered by automated byte-sequence fixtures that reproduce the
sequences those apps emit; the real-application manual checklist is in
`scripts/daily-driver.sh` and `docs/testing-and-benchmarks.md`.

## Recipes

### Split a pane and run a second shell

`Ctrl+Shift+D` (split right) or `Ctrl+Shift+S` (split down), then type in the
focused pane. `Ctrl+Shift+O` swaps the focused pane with the next one;
`Ctrl+Shift+E` equalizes splits; `Ctrl+Shift+Z` zooms/unzooms the focused pane
(its grid and PTY are resized to the full tab).

### Find a previous command

`Ctrl+Shift+H` opens the history picker (This pane → Current session pane
groups → Earlier). Type to filter, `Up`/`Down` to move, click or `Enter` to
preview (Copy/Insert/Jump; Send requires confirmation).

### Copy and paste

Drag to select cells, double-click for a word, triple-click for a line;
`Ctrl+Shift+C` copies (plain text, trailing spaces trimmed, ≤ 1 MiB). Paste
honors the pane's bracketed-paste mode (`?2004`).

### Scroll back through a long output

Wheel over a pane (or `PageUp`/`PageDown` while scrolled, `Ctrl+Shift+Home` to
the oldest line, `Ctrl+Shift+End` back to the live tail). Typing returns to
the tail. Scrolling never writes to the PTY or resizes the pane.

### Save the current window as a layout

Use the `Save Layout...` menu action (suggested `Cmd/Ctrl+Alt+S`): choose
whether to include starting locations (default off) and layout-origin commands
(default off; live shell commands are never captured).

### Launch a saved layout

`terminal --layout NAME` (id or path), `--tabs NAME`, `--multipane NAME`;
`--list-layouts` and `--show-layout NAME` are headless (exit 0).
