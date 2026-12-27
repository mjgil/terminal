# Spec: saved layouts, tab sets, profiles and starting locations

Status: **Implemented** (spec accepted; implementation complete, see status notes below) · Last updated: 2026-12-26  
Related: [Multi-pane](spec-multipane.md) · [History index](spec-history-index.md) · · [ADR-0001-pane-tree-model.md](decisions/ADR-0001-pane-tree-model.md)
[Memory budget](spec-memory-budget.md) · [Architecture](architecture.md)

---

## 1. Problem and non-goals

Users want to save and relaunch arrangements:

- **Multi-pane configurations**: a window with tabs where a tab contains a split
  tree of panes (iTerm2/Terminator style), saved with pane profiles, split ratios
  and optional starting locations/commands.
- **Single-pane tabbed configurations**: a window with ordered tabs where each
  tab is exactly one pane, saved **with or without starting locations**.
- **Starting locations** (working directories / future remote targets) are
  optional per pane. When absent, launch behaviour inherits or defaults.

The current binary has no config file, profiles or layout persistence; it always
launches one 80×24 shell tab.

**Goals**
- A versioned, human-editable TOML schema (`layouts.toml`) for both configuration
  kinds.
- CLI verbs to launch, list, show, save (with/without starting locations),
  export and delete configurations.
- Deterministic resolution of starting locations and commands, with clear error
  handling and no partial launch by default.
- Profiles reusable by manual splits/tabs and layouts.

**Non-goals (v1)**
- Cloud sync or sharing service; layouts are local files.
- Restoring running process state; layouts only re-launch panes/commands.
- Arbitrary scripting/conditonals inside layouts (no expressions, no hooks;
  future plugin/session-server work).
- Windows support.

---

## 2. Configuration kinds

| Kind | Meaning | Shape |
| --- | --- | --- |
| `multipane` | One window; tabs may contain nested split trees of panes. | Each `[[layout.tabs]]` has optional `title` and a required `root` node (`pane` or `split`). |
| `tabset` | One window; ordered single-pane tabs. No splits allowed. | Each `[[layout.tabs]]` is a pane spec directly (`title`, `profile`, optional `start_location`, optional `command`). |

Both kinds live in the same file and launch through the same CLI; the `kind` field
selects the schema for tabs.

---

## 3. Schema v1

See [config-reference.md](config-reference.md) for the verified field tables,
examples (multi-pane, tabset with/without locations, `terminal.toml`), per-OS
paths and validation-error shapes (task 46; examples parsed by
`crates/terminal-config/tests/config_reference.rs`).

*(Task 30 status: `crates/terminal-config/src/layouts.rs` +
`validate.rs` — `parse_layouts` (strict TOML, unknown fields rejected with a
line/offset message), `validate_layouts_with_profiles` (unique ids, ≥1 tab,
multipane roots, tabset no-root, split children/ratio `(0,1)`, non-empty
command argv, profile references, `active_tab` range, `active_pane` leaf
resolution), `resolve_active_pane`/`PanePath` for `root.first.second` paths,
`default_layouts_path`/`default_terminal_config_path` per-OS paths and
`load_layouts`; tests in `crates/terminal-config/tests/schema.rs`; field
reference in [config-reference.md](config-reference.md).)*

### 3.1 File location and syntax

- Default path (per-OS; deliberate with XDG overrides):
  - Linux: `$XDG_CONFIG_HOME/terminal/layouts.toml` else
    `~/.config/terminal/layouts.toml`.
  - macOS: `~/Library/Application Support/terminal/layouts.toml` (if
    `XDG_CONFIG_HOME` is explicitly set,
    `$XDG_CONFIG_HOME/terminal/layouts.toml`).
  - Override with `--layouts-file PATH`.
- Recommended mode `0600` (starting locations can reveal filesystem paths);
  directory `0700`.
- Top-level keys: `version` (integer, currently `1`), `[[layout]]` entries.
- Each layout:

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `id` | string (slug) | yes | Unique identifier used on CLI (`--layout work`). |
| `kind` | `"multipane"` \| `"tabset"` | yes | Selects tab schema. |
| `name` | string | no | Display name (defaults to `id`). |
| `description` | string | no | Free text. |
| `window` | table | no | Optional window geometry: `width`, `height` (logical pixels, clamped to display). |
| `tabs` | array of tables | yes (≥1) | Tabs in order; first is active on launch unless `active_tab` present. |
| `active_tab` | integer (0-based) | no | Initially focused tab (default `0`). |
| `active_pane` | string (pane path) | no | Initially focused pane; default first leaf. Syntax: dot-separated child segments from the tab `root` node using `first`/`second`, e.g. `"root.first.second"` (must resolve to a leaf; validated before launch). |

**Pane spec** (used in `tabset` tabs and in `multipane` leaf nodes):

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `type` | literal `"pane"` | only inside split trees | Node discriminator. |
| `title` | string | no | Initial tab/pane title if no OSC title overrides. |
| `profile` | string | no | Named profile; default `"default"`. |
| `start_location` | string | no | Optional working directory/target (see §4). |
| `command` | array of strings | no | Argv executed directly (no shell) in the resolved starting location with the profile environment/PATH inherited; omitted/empty = interactive shell. `argv[0]` resolves via the profile PATH; a missing program shows the failed-pane state. |
| `env` | table string→string | no | Extra environment variables; values are literal strings (no shell expansion; leading `~` is not expanded here). |
| `hold` | bool | no | If `true` (default), keep the pane open after `command` exits showing the exit status/restart banner; if `false`, close the pane after exit (following pane-close/tab-close rules). |

**Split node** (multipane only):

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `type` | literal `"split"` | yes | Node discriminator. |
| `axis` | `"horizontal"` (side-by-side) \| `"vertical"` (stacked) | yes | Same meaning as [spec-multipane.md](spec-multipane.md). |
| `ratio` | float in `(0,1)` | no (default `0.5`) | Fraction allocated to `first`; clamped by minimum pane size at runtime. |
| `first` / `second` | node | yes | Child node (pane or split). |

### 3.2 Example: multi-pane (iTerm/Terminator style)

```toml
version = 1

[[layout]]
id = "dev"
kind = "multipane"
name = "Dev workspace"
description = "Editor left, two shells right"
active_tab = 0
[layout.window]
width = 1400
height = 900

[[layout.tabs]]
title = "app"

[layout.tabs.root]
type = "split"
axis = "horizontal"   # side-by-side split
ratio = 0.6

[layout.tabs.root.first]
type = "pane"
profile = "default"
start_location = "~/src/app"
command = ["nvim"]

[layout.tabs.root.second]
type = "split"
axis = "vertical"     # stacked split
ratio = 0.5

[layout.tabs.root.second.first]
type = "pane"
profile = "default"
start_location = "~/src/app"

[layout.tabs.root.second.second]
type = "pane"
profile = "default"
start_location = "~/src/app"
command = ["cargo", "watch", "-x", "test"]

[[layout.tabs]]
title = "logs"
[layout.tabs.root]
type = "pane"
profile = "default"
# no start_location: inherits the launching context (or home)
```

### 3.3 Example: single-pane tabbed configuration WITHOUT starting locations

Every tab is one pane; `start_location` omitted means “inherit” at launch
(see §4), so the same file works from anywhere.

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

### 3.4 Example: single-pane tabbed configuration WITH starting locations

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

Mixed starting locations are valid (some tabs set, others omitted); omitted tabs
use inherit at launch.

---

## 4. Starting location resolution

*(Task 33 status: `crates/terminal-config/src/launch.rs` — `resolve_location`
(explicit pane > profile > inherit; literal `~`/`home`/absolute/relative;
missing dir warning+fallback or strict abort; `ssh://` rejected),
`merged_env` (inherited → profile → pane), `resolve_program` (argv[0] via
PATH; `None` when missing), `exit_behavior` (`hold` default true),
`build_launch_plan` (all panes resolved before any spawn); tests in
`crates/terminal-config/tests/launch.rs`; examples in
[user-guide/layouts.md](user-guide/layouts.md).)*

`start_location` is optional. Resolution order for a pane:

1. Explicit pane `start_location` in the layout/CLI.
2. Otherwise profile’s `start_location` (if the profile defines one).
3. Otherwise **inherit**:
   - When launched from an existing pane (manual new tab/split, layout opened
     from a running window): the focused pane’s current working directory
     (queried from the OS/process when available; fallback: last known pane cwd).
   - When launched as a new window/process: the invoking process’s current
     working directory, or `$HOME` if unknown.

Value forms:

| Value | Meaning |
| --- | --- |
| omitted / `"inherit"` | Step 3 above. |
| `"home"` | `$HOME` (resolved at launch). |
| `"~/sub/dir"` | Leading `~` expands to `$HOME`; rest literal (no shell expansion). |
| absolute path `/x/y` | Used as-is. |
| relative path `sub/dir` | Resolved relative to the invoking process cwd (documented; prefer absolute/`~`). |
| `$VAR/...` | Prefer not supported in v1; use concrete paths. (`env` values are not shell-expanded either.) |

Requirements:

- **LAY-1** Expansion is literal (`~`/`$HOME` only); never invoke a shell to
  resolve paths. The single special default is `shell`: when `shell` is
  omitted or empty, runtime resolves `$SHELL` then `/bin/sh`; a literal
  `$SHELL`/`$VAR` string in `shell`, `env`, `command`, or `start_location` is
  not shell-expanded (omit `shell` to get the runtime default).
- **LAY-2** Missing/unreadable directory at launch: show a non-fatal in-pane
  warning banner; spawn the shell in the fallback location (resolved
  inherit/`$HOME`) and record the fallback in pane metadata. Never fail the
  whole layout when `--strict-start-locations` is not set.
- **LAY-3** With `--strict-start-locations`, any missing/remote-unsupported
  starting location aborts before spawning any pane (no partial launch); a GUI
  launch shows one blocking error before opening the window.
- **LAY-4** Remote starting locations (`ssh://user@host[:port]/path`) are
  reserved for a future version; v1 **rejects** them with a clear validation
  error to avoid ambiguity.
- **LAY-5** Saving a layout with `--with-start-locations` (or the in-app
  “Include starting locations” option) records each live pane’s current cwd as a
  concrete path; `--no-start-locations` or omission omits `start_location`.
  **Default: omit** (privacy/safety); including locations is always opt-in.

---

## 5. Profiles

- A profile is a named bundle of launch/appearance defaults referenced by
  `profile = "name"`; built-in profile `"default"` always exists and cannot be
  deleted.
- Profile start location is used only if the pane spec has none (resolution
  order in §4); an explicit per-pane `start_location` wins.
- Unknown profile name in a layout is a validation error listing available
  profiles; a profile without `shell` falls back to `$SHELL` then `/bin/sh`.
- Profiles and layouts are independent files (`terminal.toml` for profiles,
  `layouts.toml` for layouts) to keep edits simple. Paths are per-OS:
  - Linux: `$XDG_CONFIG_HOME/terminal/terminal.toml` else
    `~/.config/terminal/terminal.toml`.
  - macOS: `~/Library/Application Support/terminal/terminal.toml` (if
    `XDG_CONFIG_HOME` is explicitly set,
    `$XDG_CONFIG_HOME/terminal/terminal.toml`).
  - Override in config/CLI as documented in the config reference; mode `0600`.

### 5.1 `terminal.toml` schema v1 (normative for profiles)

*(Task 31 status: `crates/terminal-config/src/terminal_toml.rs` —
`parse_terminal_config` / `validate_terminal_config` (font_size > 0 finite,
non-empty theme, caps not both zero, `ssh://` and `$VAR` shell rejected,
newer version rejected), `ProfileSet` (built-in `default`, `names`,
`get` → `UnknownProfile` with available names),
`load_terminal_config`/`load_default_terminal_config` (missing file yields the
built-in default), `resolve_pane_start` (explicit pane > profile > inherit);
tests in `crates/terminal-config/tests/profiles.rs`; field tables in
[config-reference.md](config-reference.md).)*

```toml
version = 1

[profiles.default]
shell = "/bin/zsh"          # omit/empty => runtime $SHELL then /bin/sh
args = []
env = {}
# start_location = "~"      # optional; omitted = inherit resolution §4
font_family = ""            # empty = platform default monospace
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

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `shell` | string | omitted/empty → runtime `$SHELL` else `/bin/sh` | Shell executable for interactive panes; literal `$SHELL` is not expanded — omit the key to use the environment default |
| `args` | array of strings | `[]` | Extra shell arguments |
| `env` | table string→string | `{}` | Literal environment additions (no shell expansion; merged into inherited env; profile values override inherited env) |
| `start_location` | string | omitted (inherit) | Fallback location per §4 |
| `font_family` | string | `""` (platform monospace) | Reserved UI font choice |
| `font_size` | float > 0 | `14.0` | Font size in points |
| `theme` | string | `"dark"` | Named UI/terminal theme |
| `scrollback_lines` | integer ≥ 0 | `5000` | Per-pane scrollback line ceiling (subject to B3 byte cap) |
| `scrollback_max_bytes` | integer ≥ 0 | `2097152` | Per-pane scrollback byte cap |
| `confirm_close` | bool | `true` | Confirm closing panes/tabs with running children |
| `restart_on_exit` | bool | `false` | Auto-respawn shell when it exits |

Unknown fields in a profile/section are strict errors with TOML path; missing
`profiles` section yields only built-in `default`; unknown `version` error rules
follow LAY-11.

---

## 6. CLI surface

*(max_panes cross-reference: `layout.max_panes = 64` is enforced conjunctively
with the B11 budget reserve by `apps/terminal/src/layout_launch.rs::admit_panes`
(task 35, task 38 tests); see [spec-memory-budget.md](spec-memory-budget.md)
B12.)*

*(Task 36 status: `apps/terminal/src/save_layout_ui.rs` — `capture_layout`
captures tabs/split trees/ratios/active tab/pane/titles/profiles from a
`CapturedWindow`, with `CaptureOptions { include_start_locations: false,
include_commands: false }` and provenance-only commands (layout-origin kept,
live commands excluded unless explicitly supplied), refuses `tabset` with
splits suggesting multipane, `save_captured` returns `OverwritePrompt` or
writes atomically via `terminal_config::save_layout`; wired to the
`Save Layout…` menu action and `capture_current_window`; tests in
`apps/terminal/tests/save_layout_ui.rs`; flow in
[user-guide/layouts.md](user-guide/layouts.md).)*

*(Task 35 status: `apps/terminal/src/layout_launch.rs` — `plan_layout_window`
builds tabs/pane trees, geometry, profiles, start locations, commands and
`active_tab`/`active_pane` selection from a layout without spawning; `admit_panes`
enforces the conjunctive B12 check (`layout.max_panes = 64` AND remaining B11
budget ≥ panes × 4 MiB reserve) before any pane spawns;
`spawn_launched_window` isolates per-pane spawn failures; `window_open_diagnostic`
gives a single headless error message. Tests in
`apps/terminal/tests/layout_launch.rs`: 4-pane geometry + `stty size`, tabset
examples with/without start locations, active_tab selection, spawn failure
isolation, >64 panes and insufficient budget refused before spawning.)*

```
terminal                         # default: one tab, one pane, inherit cwd
terminal --layout NAME           # launch saved layout (either kind)
terminal --tabs NAME             # launch, requiring kind = "tabset"
terminal --multipane NAME        # launch, requiring kind = "multipane"
terminal --list-layouts          # table: id, kind, tabs, panes, description
terminal --show-layout NAME      # print normalized TOML for one layout
terminal --delete-layout NAME    # remove one layout (atomic, prompt unless --yes)
terminal --save-layout NAME --from-layout SRC
        # copy/normalize an existing layout id or path under NAME (headless)
        [--with-start-locations | --no-start-locations]
        [--save-commands]        # preserve commands from SRC (default: commands kept as SRC has them)
        [--force]                # overwrite existing NAME
terminal --export-layout NAME PATH
terminal --import-layout PATH [--rename NEW_ID]
terminal --layouts-file PATH     # alternate layouts.toml location
```

*(Task 34 status: `apps/terminal/src/{layout_cli_args.rs,layout_cli.rs,cli.rs}`
implement `--layout NAME` (id or path), `--tabs`, `--multipane`,
`--list-layouts`, `--show-layout`, `--delete-layout [--yes]`, `--save-layout
--from-layout [--with-start-locations | --no-start-locations] [--save-commands]
[--force]`, `--export-layout`, `--import-layout [--rename]`, `--layouts-file`;
conflicts/usage errors exit 2 before side effects; docs in
[cli-reference.md](cli-reference.md); tests in
`apps/terminal/tests/cli_layouts.rs`.)*

**Live-window save is an in-app action, not a separate CLI process** (a
separate `terminal` invocation cannot inspect a running window until a control
socket/session server exists, which is out of scope v1). In-app menu/palette
action **“Save Layout…”** (suggested `Cmd/Ctrl+Alt+S`, configurable) captures
the current window’s tab/pane arrangement, offers “Include starting locations”
(default off) and “Include commands” (default off), refuses tabset when any tab
has splits, and writes `layouts.toml` atomically. A future socket API may expose
the same operation to the CLI; until then CLI save only copies/normalizes a
layout file/id.

- **LAY-6** `--layout NAME` also accepts a path to a standalone layout TOML file
  if `NAME` contains `/` or ends in `.toml`; validation is identical.
- **LAY-7** On save (in-app live capture or CLI copy/normalize):
  *(Task 32 status: `crates/terminal-config/src/save.rs` —
  `normalize_for_save`/`SaveOptions { with_start_locations, save_commands }`
  strips or keeps `start_location` and preserves layout-origin commands only
  when opted in (live shell commands are never captured), `check_saveable`
  refuses `tabset` with splits, `save_layouts` writes atomically (temp file +
  fsync + rename, mode 0600, dir 0700, original intact on failure),
  `save_layout` preserves other layouts and requires `force` to overwrite
  (`WouldOverwrite`), `delete_layout`, `copy_layout`, `render_layouts`; tests
  in `crates/terminal-config/tests/save.rs`.)*
  - In-app capture: tab order, split tree and ratios (runtime-clamped values
    normalized), active tab/pane, per-pane profile, pane titles (user title if
    set, else live title), and optionally `start_location` (opt-in).
  - **Command provenance:** each pane records `layout_command: Option<Vec<String>>`
    populated only from a loaded layout spec. Saving from the live window
    preserves `layout_command` values from an originating layout and **never**
    captures the commands currently typed into shells; “Include commands”/
    `--save-commands` is an explicit opt-in that may also save layout commands.
  - CLI `--save-layout NAME --from-layout SRC` copies/normalizes an existing
    layout spec (no live window); `--with-start-locations`/`--no-start-locations`
    controls whether `SRC`'s start locations are kept or stripped.
  - Refuse `kind = "tabset"` when any tab has splits (message suggests
    multipane); in-app save lets the user choose multipane instead.
  - Atomic write: write temp file in same directory, fsync, rename; preserve
    other layouts with a TOML edit round-trip or serialize whole file.
- **LAY-8** Delete/save require `--force`/`--yes` only when overwriting/removing
  an existing layout or when invoked non-interactively; never modify layouts
  while a layout is loading; in-app save prompts before overwrite.
- **LAY-9** Listing and showing work without opening a window (headless, exit 0);
  errors exit non-zero with a single clear message (exit codes documented in
  planned `cli-reference.md`).
- **LAY-10** CLI flags that conflict (e.g., `--layout` plus `--save-layout`, or
  `--save-layout` without `--from-layout`) are rejected before any side effects.

---

## 7. Validation, errors and versioning

- **LAY-11** Parse with a strict schema: unknown fields → error with TOML path
  (e.g., `layout[dev].tabs[0].root.first.typo`). `version` missing → error;
  `version > 1` → “written by a newer terminal” error; migrations for older
  versions run on load (v1 has none yet).
- **LAY-12** Structural validation before spawning: unique `id`s; `kind` valid;
  ≥1 tab; `tabset` tabs have no `root`/split keys; `multipane` tabs have valid
  `root`; every split has `first` and `second`; `ratio` finite in `(0,1)`;
  `command` non-empty strings if present; profile references resolve; cycle
  impossible by TOML tree parse.
- **LAY-13** Spawn policy:
  - Normal mode: open the window and tabs; a pane that fails to spawn shows the
    failed-pane state from [spec-multipane.md](spec-multipane.md); other panes
    continue.
  - `--strict-start-locations` only pre-validates locations; other spawn
    failures still isolate to the pane.
  - If the window itself cannot open, exit non-zero with diagnostics.
- **LAY-14** Loaded layouts are read once into memory; editing the file while
  running does not mutate open windows (reload via in-app palette/command or
  restart; no external CLI reload without a future socket API).
- **LAY-15** Version/revision: `layouts.toml` has `version`; `--save-layout`
  preserves `version = 1`; future fields are additive; unknown-field strictness
  applies within the version.

---

## 8. Failure modes

| Situation | Behavior |
| --- | --- |
| Missing layouts file | `--list-layouts` reports none and exits 0; `--layout NAME` errors “no layouts file” |
| Invalid TOML/schema | error with path/line; no window spawned |
| Layout id not found | error listing suggestions (prefix/Levenshtein) |
| Tabset with splits | validation error, suggest `kind = "multipane"` |
| Missing starting dir | warning + fallback per LAY-2 (or abort in strict mode) |
| Command not found | failed pane/exit status shown; pane stays (default `hold = true`) |
| Disk full/save failure | error; existing file unchanged (atomic temp+rename) |
| Overwrite existing without `--force` | error; no change |
| Unsupported remote location | validation error (LAY-4) |

---

## 9. Security/privacy and memory notes

- Layout files contain paths and optional argv; do not store secrets; document
  that `env` values are written in plaintext if used. Default mode `0600`.
- Runtime memory: layouts are parsed into a small tree; pane specs are copied
  only when spawning; do not retain serialized full text per pane. Loading a
  layout with many tabs spawns panes subject to the per-pane budgets and global
  pane limits in [spec-memory-budget.md](spec-memory-budget.md).
- Add a configurable `layout.max_panes` guard (default 64); pane admission must
  also satisfy the `B11`/`B12` conjunctive memory-budget check in
  [spec-memory-budget.md](spec-memory-budget.md) and refuse with a clear error
  rather than truncating/warning or launching a partial window.

---

## 10. Test plan

**Parse/validate (unit)**
- LAY-11/12: valid examples in §3 parse; unknown field error includes path;
  wrong version; duplicate ids; tabset containing `root` rejected; multipane tab
  missing `root` rejected; split missing child; ratio 0/1/NaN/negative rejected;
  unknown profile rejected; empty tabs rejected; remote `ssh://` rejected.
- LAY-1: `~`/`home`/absolute/relative resolution; no shell invocation.
- LAY-5/LAY-7: save with `--with-start-locations` records each pane cwd; without
  flag omits; commands not saved by default; `--save-commands` opt-in; tabset
  refusal when splits present; round-trip save→parse→same tree.

**Resolution (unit/integration)**
- LAY-2/LAY-3: deleted directory → fallback warning path vs strict abort with no
  panes spawned.
- Inherit resolution: new tab from pane with cwd `/a/b` → shell starts there;
  fresh `--layout` launch from `/c` inherits `/c`; `home` → `$HOME`.

**Integration**
- Launch multipane example: 4 panes with expected split geometry and sizes;
  `stty size` confirms PTY sizes; commands run in right panes (direct argv, no
  shell; resolved cwd/profile env; missing program shows failed pane; `hold`
  true/false behavior verified).
- Launch both tabset examples: N tabs, each one pane; with-start-locations tabs
  start in the expected dirs; without-start-locations tabs inherit.
- `active_pane` path validation (`root.first.second` resolves leaf; invalid
  path/index errors before launch).
- In-app “Save Layout…” with/without starting locations: captures current tree,
  preserves layout-origin commands, does not capture live shell commands unless
  opted in; tabset-with-splits refusal; CLI `--save-layout --from-layout` copies
  and strips/keeps start locations as selected.
- `--list-layouts`/`--show-layout` headless; `--delete-layout` removes entry
  atomically; overwrite protection; conflicting flags rejected.
- Pathological layout (`max_panes` exceeded or B11 budget insufficient) fails
  cleanly without spawning.
- `terminal.toml` profile parsing/defaults/override tests incl. invalid keys,
  unknown profile error list, per-OS default path resolution.

**Memory**
- Load a 64-pane layout under the memory budget; RSS within limits; closing the
  window releases panes (baseline returns).

---

## 11. Open questions

1. **Layout storage**: single `layouts.toml` (proposed) vs one file per layout
   in `layouts/`; single file is simpler for `--list`/export; per-file eases
   sharing. Proposal: single file v1, export/import for sharing.
2. **Default for save starting locations**: omit by default and opt-in in the
   in-app dialog (resolved; confirm wording of the dialog).
3. **Commands in saved layouts**: provenance-based preservation resolved
   (`layout_command` from loaded layout only; live commands never captured
   without explicit opt-in). Confirm after UX review.
4. **Window geometry restore**: optional `window.width/height`; should x/y also
   restore? Proposed: size only, position OS-managed unless `--exact-position`.
5. **Relative starting locations**: resolve relative to invoking cwd (proposed)
   or to the layout file directory? Proposal: invoking cwd, documented.
6. **Profile file location**: resolved to separate `terminal.toml` and
   `layouts.toml` with per-OS paths; config reference will document merged
   loading/precedence details.
7. **Future live CLI save**: requires a control socket/session server; v1 keeps
   live save in-app only (tracked in session-server spec backlog).
