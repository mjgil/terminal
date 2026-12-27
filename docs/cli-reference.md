# CLI reference

Status: **Draft** (task 34 verbs; exit codes documented) · Last updated: 2026-12-26  
Related: [layouts and profiles spec](spec-layouts-and-profiles.md) ·
[config reference](config-reference.md) · [user guide](user-guide/layouts.md)

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Success (headless list/show/save/delete/export/import, launch resolve, `--check`, `--help`, `--version`) |
| 1 | Runtime error (missing layout id, invalid document, I/O failure) |
| 2 | Usage error (conflicting/unknown flags, missing value, missing `--from-layout`, delete without `--yes`) |

Conflicts and usage errors are detected while parsing, before any file is
modified.

## Layout verbs (task 34)

| Verb | Arguments | Behaviour |
| --- | --- | --- |
| `--layout NAME` | id or path (contains `/` or ends `.toml`, LAY-6) | Resolve a saved layout (id in `layouts.toml`) or a standalone layout file |
| `--tabs NAME` | id or path | Launch a `tabset` layout |
| `--multipane NAME` | id or path | Launch a `multipane` layout |
| `--list-layouts` | — | Headless table `id  kind  tabs  panes  description` |
| `--show-layout NAME` | id | Headless normalized TOML for one layout |
| `--delete-layout NAME [--yes]` | id | Remove one layout atomically; without `--yes` refuses (exit 2) |
| `--save-layout NAME --from-layout SRC [options] [--force]` | `SRC` id or path | Copy/normalize a layout under `NAME`; options `--with-start-locations` or `--no-start-locations` (default strip), `--save-commands` (layout-origin commands only), `--force` to overwrite |
| `--export-layout NAME PATH` | id, file | Write one normalized standalone layout TOML |
| `--import-layout PATH [--rename ID] [--force]` | file | Add a layout from a standalone file (optionally renamed) |
| `--layouts-file PATH` | file | Alternate `layouts.toml` location for any verb |

Missing ids report a `not found` message with near-match suggestions or the
available layout names. Overwrite/delete protection returns exit 1 (or 2 for
the unconfirmed delete) without modifying the file. `--save-layout` requires
`--from-layout`; `--rename` requires `--import-layout`; location/command
options require `--save-layout`.

## Launch behaviour (task 35)

`--layout`/`--tabs`/`--multipane` validate the layout and admission before any
pane spawns: a layout with more than `layout.max_panes = 64` panes or one
exceeding the remaining memory budget (panes × 4 MiB) is refused with a single
clear message and exit code 1 (no partial window). Per-pane spawn failures are
isolated: the failed pane is reported and the remaining panes still launch.

## Memory report (task 37)

`terminal --memory-report [--json]` prints process RSS, peak RSS, virtual
size, the 256 MiB soft budget, the pressure level (`normal`/`elevated`/
`high`/`critical`), thread count and the eight component counters (grids,
scrollback, pane metadata, PTY queue, history, cache, UI buffers, thread
stacks). `--json` emits the same values as one JSON object. Exit code 0.

## `--memory-max SIZE` (task 40)

Optional launcher hard cap. On Linux it requires a systemd **user manager**
with delegated cgroup v2 memory controller and a session bus
(`DBUS_SESSION_BUS_ADDRESS` + `$XDG_RUNTIME_DIR/systemd/private`): the app is
started via `systemd-run --user --scope` with `MemoryHigh=90 % of Max`,
`MemoryMax=SIZE`, `MemorySwapMax=0`, `TasksMax=256`, `OOMPolicy=kill`; the
calling shell stays outside the unit and GUI/session env vars are forwarded.
When the requirements are missing, `--memory-max` refuses with a clear message
and exit 1 — there is no silent fallback. Invalid sizes exit 2. macOS uses a
100 ms sampled physical-RSS watchdog (not an address-space bound).

## Other flags

| Flag | Meaning |
| --- | --- |
| `--check` | Headless terminal-core smoke check |
| `--clear-history [--yes]` | Remove the local history database and WAL/SHM (refused without `--yes`) |
| `-h`, `--help` | Print help |
| `-V`, `--version` | Print version |

## Implementation

`apps/terminal/src/layout_cli_args.rs` (parsing, conflicts, exit code 2),
`apps/terminal/src/layout_cli.rs` (headless verbs), `apps/terminal/src/cli.rs`
(`Mode::Layout`, `run_layout_cli`). Tests:
`apps/terminal/tests/cli_layouts.rs` and `cli_clear_history.rs`.
