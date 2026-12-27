# Config reference: layouts.toml and terminal.toml

Status: **Draft** (schema v1; expanded through layout/profile tasks) ·
Last updated: 2026-12-26  
Related: [layouts and profiles spec](spec-layouts-and-profiles.md) ·
[storage format](storage-format.md) · [architecture](architecture.md)

## `layouts.toml` (schema version 1)

Default paths (per OS, XDG overrides):

| OS | Path |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/terminal/layouts.toml` else `~/.config/terminal/layouts.toml` |
| macOS | `~/Library/Application Support/terminal/layouts.toml` (or `$XDG_CONFIG_HOME/terminal/layouts.toml` when set) |

`terminal.toml` lives beside it. Recommended modes `0600` file / `0700`
directory.

Top-level keys: `version = 1` and one or more `[[layout]]` tables.

### `[[layout]]`

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `id` | string slug | yes | Unique id (`--layout work`) |
| `kind` | `"multipane"` \| `"tabset"` | yes | Tab schema |
| `name` | string | no | Display name (defaults to `id`) |
| `description` | string | no | Free text |
| `window` | table `{ width, height }` | no | Logical-pixel geometry (positive) |
| `tabs` | array of tables | yes (≥1) | Tabs in order |
| `active_tab` | integer (0-based) | no | Focused tab (default `0`, must be in range) |
| `active_pane` | pane path string | no | `root.first.second` style path to a leaf (multipane only) |

### Tabs and panes

- **tabset** tabs are pane specs directly (`title`, `profile`,
  `start_location`, `command`, `env`, `hold`); they must not have a `root`.
- **multipane** tabs must have a `root` node and must not carry pane fields
  at the tab level; leaf nodes are pane specs with the `type` discriminator
  `"pane"`, split nodes have `type` `"split"` with `axis`
  (`"horizontal"` | `"vertical"`), `ratio` finite in `(0,1)` (default
  `0.5`), and `first`/`second` children.
- `command` must be a non-empty argv array (`argv[0]` non-blank); omit it for
  an interactive shell. `ssh://` start locations are rejected in v1.
- `profile` references are validated against `terminal.toml` profiles when
  known (`default` is always allowed).
- Unknown fields are rejected with a TOML parse error carrying the line and
  byte offset.

`active_pane` resolves to the depth-first leaf index (`resolve_active_pane`);
it must reach a leaf, not a split, and `root` alone is valid only for a
single-leaf tree.

## `terminal.toml` (profiles, schema version 1)

Lives beside `layouts.toml`. Top-level `version = 1` and `[profiles.<name>]`
tables. The built-in `default` profile always exists; a missing file yields
only that default.

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `shell` | string | omitted/empty → `$SHELL` then `/bin/sh` | Interactive shell executable (literal, not expanded; `$VAR` strings rejected) |
| `args` | array of strings | `[]` | Extra shell arguments |
| `env` | table string→string | `{}` | Literal environment additions |
| `start_location` | string | omitted (inherit) | Fallback location per §4 (`ssh://` rejected in v1) |
| `font_family` | string | `""` (platform monospace) | Reserved UI font choice |
| `font_size` | float > 0 | `14.0` | Font size in points |
| `theme` | string | `"dark"` | Named theme (non-empty) |
| `scrollback_lines` | integer ≥ 0 | `5000` | Scrollback line ceiling (not both caps zero) |
| `scrollback_max_bytes` | integer ≥ 0 | `2097152` | Scrollback byte cap |
| `confirm_close` | bool | `true` | Confirm closing panes/tabs with running children |
| `restart_on_exit` | bool | `false` | Auto-respawn the shell on exit |

Unknown keys are strict errors with a TOML line/offset message; error messages
never echo profile values. Unknown profile names produce an error listing the
available profiles. Starting-location precedence: explicit pane
`start_location` > profile `start_location` > inherit.

## Save options (task 32)

| Option | Default | Meaning |
| --- | --- | --- |
| `with_start_locations` (`--with-start-locations`) | off | keep concrete `start_location` values when saving/copying a layout; off strips them |
| `save_commands` (`--save-commands`) | off | keep layout-origin pane commands (provenance); live shell commands are never captured implicitly |
| `force` | off | overwrite an existing layout in `layouts.toml`; otherwise `WouldOverwrite` |

A `tabset` layout containing splits is refused on save (use
`kind = "multipane"`). Writes are atomic (temp file + fsync + rename, mode
`0600`, directory `0700`) and preserve the other layouts in the file.

## Starting-location and launch semantics (task 33)

Resolution order: pane `start_location` → profile `start_location` → inherit
(active pane cwd → invoking cwd → `$HOME`). Literal expansion only (`~`,
`home`, absolute, relative against the invoking cwd); no shell is invoked and
`$VAR` is not expanded; `ssh://` is rejected. Missing directories warn and
fall back (or abort the whole launch with `--strict-start-locations`).

`command` argv[0] is resolved via `PATH` (missing program → failed pane);
`env` merges inherited → profile → pane; `hold = true` (default) keeps the
pane with an exit banner after exit, `hold = false` closes the pane.

## Examples (verified by `crates/terminal-config/tests/config_reference.rs`)

Multi-pane with a command, a profile, `hold`, `active_pane` and a window
geometry:

```toml
version = 1

[[layout]]
id = "dev"
kind = "multipane"
name = "Dev workspace"
active_tab = 0
active_pane = "root.second.first"

[layout.window]
width = 1400
height = 900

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
hold = true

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
env = { RUST_LOG = "info" }
command = ["cargo", "watch", "-x", "test"]
hold = false

[[layout.tabs]]
title = "logs"

[layout.tabs.root]
type = "pane"
profile = "default"
```

Tabset without starting locations (each tab inherits the launch context):

```toml
version = 1

[[layout]]
id = "basic-tabs"
kind = "tabset"
name = "Three shells"

[[layout.tabs]]
title = "shell 1"
profile = "default"

[[layout.tabs]]
title = "shell 2"
profile = "default"

[[layout.tabs]]
title = "shell 3"
profile = "default"
```

Tabset with starting locations:

```toml
version = 1

[[layout]]
id = "project-tabs"
kind = "tabset"
name = "Project tabs"

[[layout.tabs]]
title = "web"
profile = "default"
start_location = "~/src/web"

[[layout.tabs]]
title = "api"
profile = "default"
start_location = "~/src/api"

[[layout.tabs]]
title = "notes"
profile = "default"
start_location = "~/notes"
```

`terminal.toml` with a second profile:

```toml
version = 1

[profiles.default]
shell = "/bin/zsh"
args = []
env = {}
font_family = ""
font_size = 14.0
theme = "dark"
scrollback_lines = 5000
scrollback_max_bytes = 2097152
confirm_close = true
restart_on_exit = false

[profiles.dev]
shell = "/bin/zsh"
start_location = "~/src"
font_size = 15.0
```

## Per-OS paths

| Purpose | Linux | macOS |
| --- | --- | --- |
| Config dir (`layouts.toml`, `terminal.toml`) | `$XDG_CONFIG_HOME/terminal` else `~/.config/terminal` | `~/Library/Application Support/terminal` (or `$XDG_CONFIG_HOME/terminal` when set) |
| History data dir (`history.sqlite3`, `-wal`, `-shm`) | `$XDG_DATA_HOME/terminal` else `~/.local/share/terminal` | `~/Library/Application Support/terminal` (or `$XDG_DATA_HOME/terminal` when set) |
| File modes | config `0600`, dir `0700` | config `0600`, dir `0700` |

See [storage-format.md](storage-format.md) for the history database layout and
[spec-layouts-and-profiles.md](spec-layouts-and-profiles.md) for the normative
schema.

## Validation error examples

| Input problem | Error message shape | Exit code path |
| --- | --- | --- |
| Unknown layout key (`typo = true`) | `TOML parse error at line N, column M … unknown field `typo`` | layout parse (`--layout`/--list-layouts: 1) |
| Duplicate layout id | `layout `dup`: duplicate layout id` | layout parse |
| Multipane tab without `root` | `layout `dev`: multipane tab requires a `root` node` | layout parse |
| Tabset tab with `root` | `invalid layout: tabset tabs must not have a `root`/split tree` | layout parse |
| Split ratio `1.5` / `0.0` / `-0.5` | `invalid layout: split ratio must be finite and in (0,1), got 1.5` | layout parse |
| `command = []` or blank `argv[0]` | `invalid layout: command must not be an empty array…` / `command argv[0] must be a non-empty string` | layout parse |
| `start_location = "ssh://host/x"` | `start_location `ssh://host/x`: remote starting locations are not supported in v1` | layout/profile parse |
| Unknown profile reference | `layout `x`: unknown profile `work` (available: default, dev)` | layout parse with profiles |
| `font_size = 0.0` | `profiles.x.font_size: font_size must be a finite number greater than 0` | profile parse |
| `scrollback_lines = 0` and `scrollback_max_bytes = 0` | `profiles.x.scrollback_lines: scrollback_lines and scrollback_max_bytes cannot both be 0` | profile parse |
| Newer schema version | `config version 99 was written by a newer terminal (supported: 1)` | profile/layout parse |

## Implementation

`crates/terminal-config/src/{layouts.rs,validate.rs,schema.rs}`;
`parse_layouts`, `validate_layouts`, `validate_layouts_with_profiles`,
`resolve_active_pane`, `PanePath`, `default_layouts_path`,
`default_layouts_path_under`, `default_terminal_config_path`, `load_layouts`.
Tests: `crates/terminal-config/tests/schema.rs`.
