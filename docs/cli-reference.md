# CLI reference

Status: **Implemented** (verified against the release binary, task 45) ·
Last updated: 2026-12-26  
Related: [layouts and profiles spec](spec-layouts-and-profiles.md) ·
[config reference](config-reference.md) · [user guide](user-guide/layouts.md) ·
[architecture](architecture.md)

## Usage

```
terminal [OPTIONS]
```

`--help`/`--version` print and exit 0. Headless commands (`--check`,
`--list-layouts`, `--show-layout`, `--memory-report`, `--clear-history
--yes`, layout save/delete/export/import) never open a window.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Success (headless commands, `--check`, `--help`, `--version`, launch resolution) |
| 1 | Runtime error (missing layout id, invalid document, I/O failure, `--memory-max` requirements missing, deleting without `--yes`) |
| 2 | Usage error (conflicting/unknown flags, missing value, `--save-layout` without `--from-layout`, `--clear-history` without `--yes`, invalid `--memory-max` size) |

Conflicts and usage errors are detected while parsing, before any file is
modified.

## Layout verbs (tasks 30–36)

| Verb | Arguments | Behaviour |
| --- | --- | --- |
| `--layout NAME` | id or path (contains `/` or ends `.toml`, LAY-6) | Launch/resolve a saved layout (id in `layouts.toml`) or a standalone layout file |
| `--tabs NAME` | id or path | Resolve/launch a `tabset` layout |
| `--multipane NAME` | id or path | Resolve/launch a `multipane` layout |
| `--list-layouts` | — | Headless table: `id  kind  tabs  panes  description` |
| `--show-layout NAME` | id | Headless normalized TOML for one layout |
| `--delete-layout NAME [--yes]` | id | Remove one layout atomically; without `--yes` refuses (exit 1) |
| `--save-layout NAME --from-layout SRC [--with-start-locations \| --no-start-locations] [--save-commands] [--force]` | `SRC` id or path | Copy/normalize a layout under `NAME`; `--with-start-locations` keeps cwds, `--no-start-locations` (default) strips them; `--save-commands` keeps layout-origin commands only; `--force` overwrites |
| `--export-layout NAME PATH` | id, file | Write one normalized standalone layout TOML |
| `--import-layout PATH [--rename ID] [--force]` | file | Add a layout from a standalone file (optionally renamed) |
| `--layouts-file PATH` | file | Alternate `layouts.toml` location for any verb |

`--save-layout` requires `--from-layout`; `--rename` requires
`--import-layout`; location/command options require `--save-layout`;
`--with-start-locations` and `--no-start-locations` conflict; two layout verb
flags conflict. Missing ids report `not found` with near-match suggestions or
the available names.

### Examples

```sh
# Headless inspection (exit 0)
terminal --list-layouts
terminal --show-layout dev --layouts-file ~/alt/layouts.toml

# Copy a layout, keeping starting locations but no commands
terminal --save-layout dev-copy --from-layout dev --with-start-locations --force

# Export/import a standalone layout file; path-like --layout resolves it
terminal --export-layout dev /tmp/dev.toml
terminal --import-layout /tmp/dev.toml --rename imported-dev
terminal --layout /tmp/dev.toml

# Delete requires --yes (otherwise exit 1, file untouched)
terminal --delete-layout dev --yes
```

## Memory flags (tasks 37–40)

| Flag | Arguments | Behaviour |
| --- | --- | --- |
| `--memory-report [--json]` | — | Print process RSS, peak RSS, virtual size, budget (256 MiB), pressure level, thread count and the eight component counters; `--json` prints one JSON object; exit 0 |
| `--memory-max SIZE` | `512M`, `1G`, `1024K`, bytes | Linux only: launch inside a `systemd-run --user --scope` with `MemoryHigh=90 % of Max`, `MemoryMax=SIZE`, `MemorySwapMax=0`, `TasksMax=256`, `OOMPolicy=kill`; requires a systemd user manager, delegated cgroup v2 memory controller and session bus — refused with exit 1 (no silent fallback) when unavailable; invalid size exits 2; macOS uses a 100 ms sampled RSS watchdog (not an address-space bound) |

## History

| Flag | Arguments | Behaviour |
| --- | --- | --- |
| `--clear-history [--yes]` | — | Delete the local history database and its `-wal`/`-shm` sidecars; without `--yes` refuses with exit 2 and leaves the database untouched; exit 0 after clearing or when already empty |

## Miscellaneous

| Flag | Behaviour |
| --- | --- |
| `--check` | Headless terminal-core smoke check, exit 0 |
| `--automation-run` | Run a scripted, display-free automation pass: render the app in-process against the real PTY, execute the TOML script named by `TERMINAL_AUTOMATION_SCRIPT`, write snapshots to `TERMINAL_AUTOMATION_OUT`; exit 0 (ok), 1 (check/script error) or 2 (usage/env error). No window opens |
| `--strict-start-locations` | Abort a layout launch if any `start_location`/cwd is missing (LAY-3); non-strict warns and falls back (LAY-2) |
| `-h`, `--help` | Print help and exit 0 |
| `-V`, `--version` | Print version and exit 0 |

## Environment variables

| Variable | Effect |
| --- | --- |
| `SHELL` | Shell to spawn (default `/bin/sh`) |
| `XDG_DATA_HOME` | Overrides the history database directory (`$XDG_DATA_HOME/terminal/history.sqlite3`) |
| `XDG_CONFIG_HOME` | Overrides the config directory (`layouts.toml`/`terminal.toml`) |
| `DISPLAY`, `WAYLAND_DISPLAY`, `XAUTHORITY`, `XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`, `XDG_CURRENT_DESKTOP`, `AT_SPI_BUS_ADDRESS` | Forwarded into the `--memory-max` user scope |
| `TERMINAL_AUTOMATION_SCRIPT` | Path to the TOML automation script read by `--automation-run` |
| `TERMINAL_AUTOMATION_OUT` | Directory where `--automation-run` writes its JSON snapshots and result file |

## Launch behaviour (task 35)

A layout with more than `layout.max_panes = 64` panes or one exceeding the
remaining memory budget (panes × 4 MiB) is refused before any pane spawns with
a single clear message (exit 1, no partial window). Per-pane spawn failures
are isolated: the failed pane is reported and the remaining panes still
launch. `--strict-start-locations` makes any missing start location abort the
whole launch before spawning.

## Platform caveats

- `--memory-max` systemd scoping: Linux with a systemd user manager only; on
  macOS a sampled RSS watchdog is used instead; on non-Linux/non-macOS builds it
  refuses.
- History database lives under the per-OS data directory; `--clear-history`
  removes it and the WAL/SHM files.
- `layouts.toml`/`terminal.toml` are written with mode `0600` in a `0700`
  directory.

## Verification (task 45)

`scripts/verify-cli-docs.sh` builds the release binary and checks every
documented flag in `--help`, runs each headless example above, and verifies
the documented exit codes (`0`/`1`/`2`). `apps/terminal/tests/cli_reference.rs`
asserts the help text mentions every flag documented in this file.

## Scripted automation run

`--automation-run` drives the real application without a display: it builds
`TerminalApp` from an `egui::Context` (no window), spawns the real PTY, and
steps through the script at `TERMINAL_AUTOMATION_SCRIPT`. Each step is one of
`text`, `key`, `action` (named actions such as `right`, `down`, `tab`,
`close`, `next-tab`, `page-up`, `scroll-end`, `zoom`, `equalize`,
`focus-left`/`focus-right`/`focus-next`/`focus-prev`, `broadcast`,
`exclude-pane`, `history`, `tab-left`/`tab-right`), `wait_ms`,
`wait_screen { text, timeout_ms }`, `snapshot { name }`, `resize { width,
height }` and `quit { name }`. Snapshots are written as
`<TERMINAL_AUTOMATION_OUT>/<name>.json` with the tab count, active tab, focused
pane, broadcast/history/confirm-close flags and each pane's grid size and
rendered screen text.

```sh
printf 'version = 1\n[[step]]\ntype = "text"\ntext = "echo AUTOMATION_OK"\n' > /tmp/script.toml
TERMINAL_AUTOMATION_SCRIPT=/tmp/script.toml TERMINAL_AUTOMATION_OUT=/tmp/out \
  terminal --automation-run; echo "exit $?"
```

The Auto UI harness (`auto-ui run --config examples/terminal-full.toml`)
wraps this into named scenarios (smoke, commands, splits, tabs, scrollback,
broadcast, resize, full); see `docs/testing-and-benchmarks.md`.
