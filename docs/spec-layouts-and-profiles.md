# Spec: saved layouts, tab sets, profiles and starting locations

Status: **Draft** (accepted direction) · Last updated: 2026-12-26  
Related: [Multi-pane](spec-multipane.md) · [History index](spec-history-index.md) ·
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

### 3.1 File location and syntax

- Default path: `$XDG_CONFIG_HOME/terminal/layouts.toml`
  (fallback `~/.config/terminal/layouts.toml`; override `--layouts-file PATH`).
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
| `active_pane` | string (pane path) | no | Initially focused pane; default first leaf. |

**Pane spec** (used in `tabset` tabs and in `multipane` leaf nodes):

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `type` | literal `"pane"` | only inside split trees | Node discriminator. |
| `title` | string | no | Initial tab/pane title if no OSC title overrides. |
| `profile` | string | no | Named profile; default `"default"`. |
| `start_location` | string | no | Optional working directory/target (see §4). |
| `command` | array of strings | no | Argv to run instead of the profile shell; omitted/empty = interactive shell. |
| `env` | table string→string | no | Extra environment variables; values may expand `$VAR`/`~`? Only leading `~` and literal strings; no shell expansion (security). |
| `hold` | bool | no | Keep pane open after `command` exits showing exit status (default `true`). |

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
  resolve paths.
- **LAY-2** Missing/unreadable directory at launch: show a non-fatal warning in
  that pane (or a startup dialog); spawn the shell in the fallback location
  (resolved inherit/`$HOME`) and record the fallback in pane metadata. Never
  fail the whole layout when `--strict-start-locations` is not set.
- **LAY-3** With `--strict-start-locations`, any missing/remote-unsupported
  starting location aborts before spawning any pane (no partial launch).
- **LAY-4** Remote starting locations (`ssh://user@host[:port]/path`) are
  reserved for a future version; v1 rejects them with a clear validation error
  (or treats as a local path? — **reject** to avoid ambiguity).
- **LAY-5** Saving a layout with `--with-start-locations` records each live
  pane’s current cwd as a concrete path; `--no-start-locations` (default if
  neither flag is given? see below) omits `start_location`. **Default: omit**
  (privacy/safety); `--with-start-locations` opts in.

---

## 5. Profiles

- A profile is a named bundle of launch/appearance defaults referenced by
  `profile = "name"`; built-in profile `"default"` always exists and cannot be
  deleted.
- Reserved profile fields for v1 (final config reference to be written):
  `shell`, `args`, `env`, `start_location`, `font_family`, `font_size`, `theme`,
  `scrollback_lines`, `confirm_close`, `restart_on_exit`.
- Profile start location is used only if the pane spec has none (resolution
  order in §4); an explicit per-pane `start_location` wins.
- Unknown profile name in a layout is a validation error listing available
  profiles; a profile without `shell` falls back to `$SHELL` then `/bin/sh`.
- Profiles and layouts are independent files (`terminal.toml` for profiles,
  `layouts.toml` for layouts) to keep edits simple; see planned
  `config-reference.md`.

---

## 6. CLI surface

```
terminal                         # default: one tab, one pane, inherit cwd
terminal --layout NAME           # launch saved layout (either kind)
terminal --tabs NAME             # launch, requiring kind = "tabset"
terminal --multipane NAME        # launch, requiring kind = "multipane"
terminal --list-layouts          # table: id, kind, tabs, panes, description
terminal --show-layout NAME      # print normalized TOML for one layout
terminal --delete-layout NAME    # remove one layout (atomic, prompt unless --yes)
terminal --save-layout NAME      # save current window arrangement
        --kind multipane|tabset  # override/require kind (default: infer; split tree=>multipane)
        --with-start-locations   # record each pane's current cwd
        --no-start-locations     # omit start_location (default)
        --force                  # overwrite existing NAME
terminal --export-layout NAME PATH
terminal --import-layout PATH [--rename NEW_ID]
terminal --layouts-file PATH     # alternate layouts.toml location
```

- **LAY-6** `--layout NAME` also accepts a path to a standalone layout TOML file
  if `NAME` contains `/` or ends in `.toml`; validation is identical.
- **LAY-7** On save:
  - Capture: tab order, split tree and ratios (runtime-clamped values
    normalized), active tab/pane, per-pane profile, pane titles (from user title
    if set, else live title), and optionally `start_location` (per
    `--with-start-locations`).
  - Do **not** save running `command`s by default (`--save-commands` opt-in);
    commands from an already-loaded layout are preserved unless overridden.
  - Refuse `--kind tabset` if any tab has splits (message suggests multipane).
  - Atomic write: write temp file in same directory, fsync, rename; preserve
    other layouts with a TOML edit round-trip or serialize whole file.
- **LAY-8** Delete/save require `--force`/`--yes` only when overwriting/removing
  an existing layout or when invoked non-interactively; never modify layouts
  while a layout is loading.
- **LAY-9** Listing and showing work without opening a window (headless, exit 0);
  errors exit non-zero with a single clear message (exit codes documented in
  planned `cli-reference.md`).
- **LAY-10** CLI flags that conflict (e.g., `--layout` plus `--save-layout`) are
  rejected before any side effects.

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
  running does not mutate open windows (reload via palette/command or restart).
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
- Add a configurable `layout.max_panes` guard (default 64) and warn/truncate or
  refuse with error to prevent accidental memory blow-up from a pathological
  layout.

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
  `stty size` confirms PTY sizes; commands run in right panes.
- Launch both tabset examples: N tabs, each one pane; with-start-locations tabs
  start in the expected dirs; without-start-locations tabs inherit.
- `--list-layouts`/`--show-layout` headless; `--delete-layout` removes entry
  atomically; overwrite protection.
- Pathological layout (`max_panes` exceeded) fails cleanly without spawning.

**Memory**
- Load a 64-pane layout under the memory budget; RSS within limits; closing the
  window releases panes (baseline returns).

---

## 11. Open questions

1. **Layout storage**: single `layouts.toml` (proposed) vs one file per layout
   in `layouts/`; single file is simpler for `--list`/export; per-file eases
   sharing. Proposal: single file v1, export/import for sharing.
2. **Default for save starting locations**: proposal says omit by default
   (`--with-start-locations` opt-in). Confirm whether interactive save should
   prompt “Include starting locations?”.
3. **Commands in saved layouts**: preserve existing layout commands but don't
   capture live commands unless `--save-commands` (safety). Confirm.
4. **Window geometry restore**: optional `window.width/height`; should x/y also
   restore? Proposed: size only, position OS-managed unless `--exact-position`.
5. **Relative starting locations**: resolve relative to invoking cwd (proposed)
   or to the layout file directory? Proposal: invoking cwd, documented.
6. **Profile file location**: `terminal.toml` separate from `layouts.toml`
   (proposed) vs shared config; final config reference will lock this.
