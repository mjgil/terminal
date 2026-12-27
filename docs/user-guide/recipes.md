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

### Recipe: dev workspace

A 3-pane workspace: editor on the left, two shells stacked on the right.

```toml
version = 1

[[layout]]
id = "dev-workspace"
kind = "multipane"
name = "Dev workspace"
active_pane = "root.second.first"

[[layout.tabs]]
title = "app"

[layout.tabs.root]
type = "split"
axis = "horizontal"
ratio = 0.6

[layout.tabs.root.first]
type = "pane"
profile = "dev"
start_location = "~/src/app"
command = ["nvim"]

[layout.tabs.root.second]
type = "split"
axis = "vertical"
ratio = 0.5

[layout.tabs.root.second.first]
type = "pane"
profile = "default"
start_location = "~/src/app"

[layout.tabs.root.second.second]
type = "pane"
profile = "default"
start_location = "~/src/app"
```

Save into `layouts.toml`, then launch and inspect it headlessly:

```sh
terminal --show-layout dev-workspace
terminal --multipane dev-workspace
```

### Recipe: logs

A two-tab workspace: app on top, logs below.

```toml
version = 1

[[layout]]
id = "dev-logs"
kind = "multipane"
name = "App + logs"

[[layout.tabs]]
title = "app"

[layout.tabs.root]
type = "split"
axis = "vertical"
ratio = 0.6

[layout.tabs.root.first]
type = "pane"
start_location = "~/src/app"

[layout.tabs.root.second]
type = "pane"
command = ["tail", "-f", "log/app.log"]
hold = false

[[layout.tabs]]
title = "shell"
[layout.tabs.root]
type = "pane"
```

### Recipe: project tabs

Three single-pane tabs, one per project directory (a `tabset` with starting
locations):

```toml
version = 1

[[layout]]
id = "project-tabs"
kind = "tabset"
name = "Project tabs"

[[layout.tabs]]
title = "web"
start_location = "~/src/web"

[[layout.tabs]]
title = "api"
start_location = "~/src/api"

[[layout.tabs]]
title = "notes"
start_location = "~/notes"
```

```sh
terminal --tabs project-tabs
```

### Platform differences

- macOS app-level shortcuts use `Cmd` where Linux uses `Ctrl` (the menu
  actions are identical); `Cmd+click` opens OSC 8 links on macOS, `Ctrl+click`
  on Linux.
- `--memory-max` uses a systemd user scope on Linux and a sampled RSS watchdog
  on macOS (see [cli-reference.md](../cli-reference.md)).
- Config/history paths follow the per-OS table in
  [config-reference.md](../config-reference.md).
- Linux `.desktop`/icon install via `scripts/install-linux.sh`; macOS
  `Terminal.app` via `scripts/install-apps.sh`.

### Launch a saved layout

`terminal --layout NAME` (id or path), `--tabs NAME`, `--multipane NAME`;
`--list-layouts` and `--show-layout NAME` are headless (exit 0).
