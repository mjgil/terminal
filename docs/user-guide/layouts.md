# Layouts and profiles

Status: **Draft** (task 33 launch semantics; example verification in task 53) ·
Last updated: 2026-12-26  
Related: [layouts and profiles spec](../spec-layouts-and-profiles.md) ·
[config reference](../config-reference.md) · [keybindings](keybindings.md)

## Layouts

`layouts.toml` holds `[[layout]]` entries of two kinds:

- **multipane** — tabs contain a split tree (`type = "split"`, `axis`,
  optional `ratio`, `first`/`second`) whose leaves are `type = "pane"` specs.
- **tabset** — each tab is a single pane spec (no `root`/splits).

A minimal multi-pane layout:

```toml
version = 1

[[layout]]
id = "dev"
kind = "multipane"
active_pane = "root.second.first"

[[layout.tabs]]
title = "app"

[layout.tabs.root]
type = "split"
axis = "horizontal"
ratio = 0.6

[layout.tabs.root.first]
type = "pane"
profile = "default"
start_location = "~/src/app"
command = ["nvim"]

[layout.tabs.root.second]
type = "split"
axis = "vertical"
ratio = 0.5

[layout.tabs.root.second.first]
type = "pane"
profile = "default"

[layout.tabs.root.second.second]
type = "pane"
profile = "default"
start_location = "~/src/app"
```

A single-pane tabset:

```toml
version = 1

[[layout]]
id = "basic-tabs"
kind = "tabset"

[[layout.tabs]]
title = "shell 1"
profile = "default"

[[layout.tabs]]
title = "shell 2"
profile = "default"
```

## Starting locations (§4)

Resolution order for a pane:

1. the pane's own `start_location`.
2. the profile's `start_location` (from `terminal.toml`).
3. **inherit** — the active/focused pane cwd, else the invoking process cwd,
   else `$HOME`.

Value forms: omitted/`"inherit"`, `"home"` (`$HOME`), `"~/sub/dir"` (literal
`~` expansion), absolute `/x/y`, relative `sub/dir` (against the invoking
cwd). Expansion is literal — **no shell is invoked**, so `$VAR` is not
expanded. `ssh://` locations are rejected in v1.

A missing directory shows an in-pane warning and falls back to the
inherited cwd / `$HOME`; with `--strict-start-locations` the whole launch
aborts before any pane is spawned.

## Profiles and launch semantics (§5)

`terminal.toml` profiles set `shell`, `args`, `env`, `start_location`,
`font_family`, `font_size`, `theme`, `scrollback_lines`,
`scrollback_max_bytes`, `confirm_close`, `restart_on_exit` (see
[config-reference.md](../config-reference.md)).

- A pane's `command` is executed directly as argv (no shell) in the resolved
  cwd with the profile environment (`env` is merged inherited → profile →
  pane, later wins); `argv[0]` is resolved via `PATH`.
- A missing program leaves the pane in the failed state showing the message.
- `hold = true` (default) keeps the pane open after the command exits with
  the exit banner; `hold = false` closes the pane after exit.

`build_launch_plan` produces all `PaneLaunch` entries before any pane spawns,
so strict-mode errors never leave a partial window.

## Save Layout… (task 36)

The in-app `Save Layout…` action (menu button, suggested `Cmd/Ctrl+Alt+S`)
captures the current window: tab order, split tree and ratios (clamped to
`0.05..0.95`), the active tab and active pane path, pane titles and profiles.

Dialog options:

- **Include starting locations** (default **off**): records each pane's live
  cwd as `start_location`; off omits it.
- **Include commands** (default **off**): provenance only — a pane's
  layout-origin command (from the layout it was loaded from) is preserved;
  live shell commands typed in the terminal are never captured unless the
  capture provides them explicitly.
- **Kind**: if any tab contains splits a `tabset` save is refused with a
  message suggesting `multipane`; `Auto` picks `multipane` for split windows
  and `tabset` otherwise.
- **Overwrite**: saving an existing layout id prompts before overwriting;
  confirmed saves write atomically (temp file + fsync + rename, mode `0600`).

No IPC is required: the capture happens inside the running window process.
