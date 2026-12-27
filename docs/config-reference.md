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
  at the tab level; leaf nodes are pane specs, split nodes are
  `type = "split"` with `axis = "horizontal" | "vertical"`, `ratio` finite in
  `(0,1)` (default `0.5`), and `first`/`second` children.
- `command` must be a non-empty argv array (`argv[0]` non-blank); omit it for
  an interactive shell. `ssh://` start locations are rejected in v1.
- `profile` references are validated against `terminal.toml` profiles when
  known (`default` is always allowed).
- Unknown fields are rejected with a TOML parse error carrying the line and
  byte offset.

`active_pane` resolves to the depth-first leaf index (`resolve_active_pane`);
it must reach a leaf, not a split, and `root` alone is valid only for a
single-leaf tree.

## Implementation

`crates/terminal-config/src/{layouts.rs,validate.rs,schema.rs}`;
`parse_layouts`, `validate_layouts`, `validate_layouts_with_profiles`,
`resolve_active_pane`, `PanePath`, `default_layouts_path`,
`default_layouts_path_under`, `default_terminal_config_path`, `load_layouts`.
Tests: `crates/terminal-config/tests/schema.rs`.
