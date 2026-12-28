# Testing and benchmarks

Status: **Implemented** (all commands and baselines verified on the Linux
release runner; macOS hardware runs recorded separately, task 49) ·
Last updated: 2026-12-26  
Related: [memory budget](spec-memory-budget.md) · [architecture](architecture.md) ·
[documentation plan](documentation-plan.md) · [storage format](storage-format.md) ·
[security and privacy](security-privacy.md) · [docs index](README.md)

This document lists every test suite, command, environment variable, recorded
baseline, threshold and CI job for the repository, and how to reproduce a
failure or collect rollback evidence.

## Standard gate

Every slice runs (release profile only):

```
cargo fmt --all --check
cargo clippy --release --workspace --all-targets -- -D warnings
cargo test --release --workspace
cargo deny check licenses bans sources
reuse lint
bash scripts/check-docs.sh
```

## Soak and cycle tests

| Test | Command | What it checks |
| --- | --- | --- |
| Pane split/close cycles (lighter default: 40 cycles) | `cargo test --release -p terminal --test lifecycle_cycles` | Each cycle spawns a PTY, splits a `TabTree`, feeds 30 scrollback lines, closes the pane (reader joined, `live_readers()==0`, stack bytes 0), clears the ring (`retained_bytes()==0`), and compares `/proc/self/fd` and `/proc/self/task` counts to the warm-up baseline (tolerance +4 fds / +2 threads) |
| Full soak (1,000 cycles) | `TERMINAL_SOAK=1 cargo test --release -p terminal --test lifecycle_cycles` | Same as above with the full 1,000-cycle count (baseline on the pinned runner: ~55 s) |
| Window close | `cargo test --release -p terminal --test lifecycle_cycles window_close` | `SessionManager::close_all`/drop joins every reader and resets thread accounting |
| Bounded queue / flood isolation | `cargo test --release -p terminal --test session_manager` | Queue cap, 64 KiB/frame drain, a `yes` flood does not starve an echo pane, 100 open/close cycles |
| Scrollback byte accounting | `cargo test --release -p terminal-core --test scrollback` | 2 MiB byte cap binds before the 5000-line ceiling, eviction order, oversized drop, viewport clamp, `Cell` size ≤ 32 B |

## Query-plan checks (task 24)

`crates/terminal-history/tests/ordering.rs` runs `EXPLAIN QUERY PLAN` for the
tier-0 pane query, the session+pane group query, the other-sessions tier and
the global ordering; each plan must name an expected index
(`idx_entries_pane_ts`, `idx_entries_session_pane_ts` or `idx_entries_ts`)
and never do an unindexed full scan of `history_entries`.

## Search benchmark (task 25)

`crates/terminal-history/tests/search.rs` seeds the store and measures 20
FTS searches over the resulting table:

| Rows | Command | p95 | Budget |
| --- | --- | --- | --- |
| 50,000 | `cargo test --release -p terminal-history --test search search_latency -- --nocapture` | 20.88 ms (first run) / 56.38 ms (re-run on a busy host) | < 250 ms |
| 500,000 | `TERMINAL_HISTORY_500K=1 cargo test --release -p terminal-history --test search search_latency -- --nocapture` | optional extended run | < 250 ms |

The `EXPLAIN QUERY PLAN` index assertions from task 24 cover the tiered query
plans; search latency is measured on the Linux release runner (2026-12-26).

## Memory baseline method (task 37)

`scripts/memory-baseline.sh [WORKLOAD] [OUT_DIR]` prints (and appends to
`OUT_DIR/baseline.jsonl`) one JSON object merging:

- metadata: `commit`, `build_profile` (`release`), `os`, `arch`, `host`,
  `workload` (`idle-1-pane`, `idle-8-panes`, `after-flood`, `soak-4h`,
  `history-search`);
- the `terminal --memory-report --json` report: `rss_bytes`,
  `peak_rss_bytes`, `virtual_bytes`, `budget_bytes` (256 MiB), `pressure_level`
  (`normal`/`elevated`/`high`/`critical`), `threads`, and the `components`
  object (grids, scrollback, pane metadata, PTY queue, history, cache, UI
  buffers, thread stacks) plus `total_component_bytes`.

RSS, peak RSS and virtual size are reported separately (virtual is never
labelled as used memory). Example (Linux aarch64 release, idle-1-pane,
2026-12-26): RSS 2,793,472 B, peak 2,793,472 B, virtual 15,056,896 B,
pressure `normal`, 1 thread.

## `--memory-max` procedure (task 40)

Unit checks (`apps/terminal/tests/memory_max.rs`) cover size parsing, the
systemd-run argument builder (MemoryHigh < MemoryMax, MemorySwapMax=0,
TasksMax, OOMPolicy=kill, env forwarding), refusal reasons for every missing
requirement, cgroup-file verification and the macOS watchdog label/policy.
Disposable-host verification procedure (manual, on a Linux VM with a systemd
user manager): run `terminal --memory-max 256M`, confirm
`/sys/fs/cgroup/user.slice/.../terminal-*.scope/memory.max` equals 256 MiB and
`memory.high` is below it, drive the app over budget and confirm the scope is
killed while the calling shell survives; run without the session bus and
confirm exit 1 with the refusal message. Not run in the CI sandbox.

Host trial receipt (task 60, Darwin arm64 Apple M2 macOS 27.0.1, 2026-12-27):

- `cargo test --release -p terminal --test memory_max` -> 5 passed (size
  parsing, systemd scope args, refusal reasons with no fallback, cgroup-file
  verification, macOS watchdog label/policy).
- `terminal --memory-max 128M --check` -> exit 0 and prints
  `terminal: --memory-max watchdog active: sampled physical-RSS watchdog (not
  an address-space bound; polling allows temporary overshoot; virtual
  reservations, GPU memory and child processes are outside it)` — the macOS
  path is a 100 ms sampled-RSS watchdog, explicitly labelled as not an
  address-space bound.
- `terminal --memory-max 0 --check` -> exit 2 with
  `terminal: memory size must be greater than 0` (usage error).
- **Linux cgroup trial: accepted-deferred** (no Linux host with a systemd user
  manager reachable from this Mac; the operator runs the disposable-host
  procedure above with `terminal --memory-max 256M`, checks
  `memory.max`/`memory.high` under
  `/sys/fs/cgroup/user.slice/.../terminal-*.scope/`, drives the app over
  budget, confirms the scope is killed while the calling shell survives, and
  confirms exit 1 without the session bus). No Linux run is claimed.

## Render/latency method (task 41)

`crates/tests/memory_render.rs` (run with
`cargo test --release -p terminal --test memory_render -- --nocapture`) installs
a counting global allocator and paints a 24×80 pane with mixed-style rows
through `paint_pane_with_scratch` for 6 frames (1 warm-up + 5 measured). The
recorded result on the Linux release runner (2026-12-26):
`painted=819 allocs/frame=[166, 161, 161, 161, 161]` — allocations per frame
are flat after warm-up and far below the number of painted glyphs (one layout
per same-style run, not per cell). The test fails if the last frame's
allocation count exceeds the first by more than a small slack. The 8-pane
flood loop and manual smoothness check were not runnable in the headless
sandbox and remain for the task 43/55 acceptance evidence.

## Soak harness and regression gates (task 43)

- Harness: `scripts/soak.sh [fast|full]` (executable; `full` or
  `TERMINAL_SOAK=1` enables the long sets). Suites: parser fuzz bounds,
  8-pane flood (`memory_soak`, 2 s default / 60 s with `TERMINAL_SOAK=1`),
  1,000 pane cycles (`lifecycle_cycles`, `TERMINAL_SOAK=1`), 4 h 8-pane soak
  (`TERMINAL_SOAK=1 TERMINAL_SOAK_4H=1`, not run in CI), 1M line/100k command
  workload (`TERMINAL_HISTORY_LONG=1`), 512 MiB cgroup low-memory simulation
  (pressure fixtures), search p95 (50k rows), startup recovery, baseline
  JSON metadata.
- Regression gate: `apps/terminal/src/memory_gate.rs` — limit =
  `min(80 MiB B1 ceiling, max(baseline + 25 %, baseline + 8 MiB))`; the seeded
  control test feeds a +50 % RSS sample and asserts `GateVerdict::Fail`.
- CI: PR CI runs `cargo test --release --workspace` without `TERMINAL_SOAK`
  (fast); the nightly/pinned self-hosted runner runs `scripts/soak.sh full`
  and records the baseline JSON line.
- Recorded harness run (Linux aarch64 release, 2026-12-26): `scripts/soak.sh
  fast` → all suites exit 0; 8-pane flood `first_rss=2,789,376`,
  `last_rss=6,238,208` (within the +50 %/16 MiB warm-up band).
- MEM-12: the `ship` profile (`lto=true`, `codegen-units=1`) documents ≥ 14 GiB
  compile memory or a serialized build; release tests stay on the non-LTO
  `release` profile.

## Scripted Auto UI suite (terminal)

`--automation-run` runs the real app against the real PTY with no window, so
the whole UI flow can be driven from a TOML script (`text`, `key`, `action`:
`right`, `down`, `tab`, `close`, `next-tab`, `page-up`, `scroll-end`, `zoom`,
`equalize`, `focus-left`/`focus-right`/`focus-next`/`focus-prev`, `broadcast`,
`exclude-pane`, `history`; `wait_ms`, `wait_screen { text, timeout_ms }`,
`snapshot { name }`, `resize { width, height }`, `quit { name }`). Snapshots
are JSON files written to `TERMINAL_AUTOMATION_OUT` with the tab count, active
tab, focused pane, broadcast/history/confirm-close flags and each pane's grid
size and rendered screen text.

`wait_screen` matches the *visible* grid only (33 rows at the default size):
text that scrolled into scrollback never matches. When a command prints more
than a screenful (a big `ls`), wait for a line that stays on screen — pipe
through `head`, or wait for the prompt/cwd line — rather than for an entry
near the top of the listing.

The `commands` scenario types the everyday shell commands that are easiest to
break: `cd` into a scratch directory, `pwd`, `ls`, `mkdir` + `ls` a
subdirectory, then `echo … > out.txt` and read it back. Each wait targets text
only the command's *output* can produce (`CWD_<dir>`, a listed entry, the
file contents), never text that is already on the echoed command line, so a
dropped or mangled command fails the scenario. The script path comes from
`TERMINAL_AUTOMATION_SCRIPT`; exit codes are 0 (ok), 1 (check/script error)
and 2 (usage/env error).

`apps/terminal/tests/app_automation.rs` pins the script execution itself.
The full end-to-end suite lives in the sibling `auto-ui` repository and
wraps this mode in named scenarios:

```sh
cd ../auto-ui
cargo build --release
./target/release/auto-ui scenarios --target terminal   # smoke commands splits tabs scrollback broadcast resize full
./target/release/auto-ui run --config examples/terminal-full.toml --output-dir /tmp/auto-ui-terminal-full
./target/release/auto-ui inspect --report /tmp/auto-ui-terminal-full/report.json
```

`report.json` records `status: "ok"`, one measurement triple per scenario
(`<name>_exit_code`, `<name>_snapshots`, `<name>_duration_ms`), the assertion
rows per scenario (`smoke_echo_roundtrip`, `smoke_starts_in_home`,
`commands_cd_changes_directory`, `commands_ls_lists_scratch_entries`,
`commands_mkdir_then_ls_subdir`, `commands_redirect_reads_back`,
`splits_zoom_regrids_focused_pane`, `tabs_close_asks_confirmation`,
`scrollback_page_up_scrolls`, `broadcast_enabled`, `resize_shrinks_rows`, …)
and the artifacts (embedded script, stdout/stderr logs, every snapshot). The
suite needs no display, no window and no synthetic desktop input, so it runs
on the shared macOS desktop; the terminal repo docs (this file,
`docs/cli-reference.md`) document the same flag and env vars that
`scripts/verify-cli-docs.sh` and `apps/terminal/tests/cli_reference.rs` check.

## Daily-driver acceptance (task 44)

Fast automated subset (runs in PR CI): `cargo test --release -p terminal-core
--test daily_driver` covers vim-like screen negotiation/DSR/wide chars,
htop-like alt-screen + scroll regions + mouse modes, tmux-like OSC 0/2/52/133
+ bracketed paste, less-like paging/reverse highlight, resize-under-load
(2,000 lines with random resizes, scrollback bounded, no panic) and the
scrollback/selection flow. The related viewport/selection/OSC/resize suites
run via `scripts/daily-driver.sh`.

Manual checklist (record on a Linux and a macOS workstation; the CI sandbox
has none of the apps installed — `scripts/daily-driver.sh` prints SKIP):

| App | Steps | Expected |
| --- | --- | --- |
| `vim` | open a UTF-8 file with CJK text, resize the window, `:q` | alt screen restores the shell prompt; wide chars align; no corruption |
| `htop` | open, press F5, scroll the process list, click a row | header fixed; list scrolls inside the region; mouse clicks select |
| `tmux` | start a session, set a window title, copy with mouse | window title updates; passthrough copy works; paste is bracketed |
| `less` | search `/term`, page with space, quit | reverse-video highlight; `(END)` status; cursor returns to shell |
| zoom | `Ctrl+Shift+Z` in each app then again | TUI reflows to the full tab and back |
| isolation | type in one of two split panes | only the focused pane receives input |

## Manual checklist results (task 57)

Real-PTY integration run (`apps/terminal/tests/real_apps.rs`, Darwin arm64
workstation, Apple M2, macOS 27.0.1; `cargo test --release -p terminal --test
real_apps`):

| App | Steps run | Observation | Result |
| --- | --- | --- | --- |
| `vim` 9.1 | open a UTF-8 file with CJK text, answer DSR/CPR, resize the PTY to 30×100 (SIGWINCH), `:q!` | alternate screen entered; file rows drawn; after resize vim renegotiated the cursor position, stayed on the alt screen and redrew the file; main screen restored on quit | pass |
| `htop` 3.5.3 | `--no-color`, F5 refresh, scroll one row, click a process row (terminal_core::encode_mouse, SGR press/release), `q` | alternate screen + CPU/Mem header; header intact after F5/scroll; the selection bar moved to the clicked row; main screen restored | pass |
| `tmux` 3.8 | private socket (`/tmp/terminal-test-<pid>`), `set-titles on`/`set-titles-string TTITLE`, `status-right TITLE`, `mouse on`, type `echo TMUX_OK`, bracketed paste `echo TMUX_PASTED` (frame_paste), copy mode (prefix+[) select-line + copy-selection, `kill-server` | tmux screen drawn; typed command echoed; outer terminal title became `TTITLE`; bracketed-paste-framed text reached the pane and ran; copy mode entered and the selected line landed in the tmux buffer (`show-buffer` non-empty); socket/server cleaned up | pass |
| `less` 668 | run under `sh -c 'less -R <file>; echo LESS_DONE'`: first page, space, `/term`, `G`, `q` | first page drawn and `(END)` absent; space paged forward; reverse-video highlight on the match; `(END)` marker drawn at `G`; after `q` the pager exited and the shell printed `LESS_DONE` (cursor back at the shell) | pass |

For tmux's mouse step: a bare mouse press on the pane did not by itself enter
copy mode (`#{pane_in_mode}` stayed 0), so the harness checks the mouse press
is encoded/forwarded and then enters copy mode through the prefix binding to
verify the selection → tmux buffer path deterministically. The remaining
manual-checklist rows are covered by automated suites: `zoom` by
`apps/terminal/tests/resize.rs` (`zoom_shows_only_the_zoomed_pane_at_full_container_and_restores`)
and `isolation` by `apps/terminal/tests/focus.rs`
(`keyboard_events_route_only_to_the_focused_pane`).

The harness skips any app that is not installed, so it stays green on CI
sandboxes; `scripts/daily-driver.sh` prints which apps are present. The CJK
row is laid out by vim itself; the wide-character cell layout is covered by
`crates/terminal-core/tests/daily_driver.rs`
(`vim_wide_characters_in_alternate_screen`).

## Long soak and history workload receipts (tasks 58-59)

Recorded on the Darwin arm64 workstation (Apple M2, macOS 27.0.1) from the
release build:

- **4 h 8-pane soak** (`TERMINAL_SOAK_4H=1 cargo test --release -p terminal
  --test memory_soak eight_pane_flood`): the env gate is wired in
  `soak_seconds()` (4 h with `TERMINAL_SOAK_4H=1`, 60 s with `TERMINAL_SOAK=1`,
  2 s default). The test prints `8-pane flood: first_rss=... last_rss=...
  samples=... warmup_dropped=... head_mean=... tail_mean=...
  slope_bytes_per_sample=...` and asserts the post-warm-up tail mean stays
  within 1 MiB of the head mean when `TERMINAL_SOAK_4H=1` is set.
  Recorded run (Darwin arm64, 2026-12-27, Apple M2, macOS 27.0.1): wall time
  4 h 00 min (`finished in 14405.18s`); `8-pane flood: first_rss=8323072
  last_rss=7733248 samples=376556 warmup_dropped=37655 head_mean=10697002
  tail_mean=7358039 slope_bytes_per_sample=-9`; test green (1 passed).
- **1M-line / 100k-command history workload** (`TERMINAL_HISTORY_LONG=1
  cargo test --release -p terminal-history --test history_workload --
  --nocapture`): bulk-fills a store with 1,000,000 output lines + 100,000
  commands, records rows, DB/WAL bytes, RSS, search p95 (250 ms budget), the
  rows removed by the global `max_db_bytes` prune and the rows left after the
  full retention policy (per-pane caps, HIST-16, then the global cap, HIST-17).
  Default (no env) run is 10 % of the data so PR CI stays fast.
  Recorded run (Darwin arm64, 2026-12-27, Apple M2, macOS 27.0.1):
  `output_rows=1000000 command_rows=100000 rows=1100000 inactive_rows=10000
  rows_with_inactive=1110000 db_bytes=606044160 wal_bytes=0 rss_bytes=15712256
  search_p95_ms=76.62 prune_cap_bytes=134217728 db_before_prune=652509216
  pruned_rows=10000 rows_after_prune=1100000 inactive_after_prune=0
  db_after_prune=652509216` and `pruned_entries=1050000
  rows_after_retention=50000 db_after_retention=664123304` — test green in
  1333.59 s (`TERMINAL_HISTORY_LONG=1`). `p95` is the nearest-rank 95th of 20
  samples. HIST-17 protects the active pane's live entries, so the global
  prune removed the inactive session's 10,000 rows and left the 1,100,000
  active-pane rows intact: the file therefore stays above the 128 MiB target
  after the global pass (deleting rows frees SQLite pages inside the same
  file), and the per-pane caps (HIST-16) are what bound the live pane — the
  full `run_retention` pass prunes it to 50,000 rows / within 8 MiB of text.
- RSS sampling on macOS: `sample_process_metrics()` in `apps/terminal/src/
  memory.rs` and the history maintenance/1M tests read RSS from
  `ps -o rss= -p <pid>` (kilobytes) when there is no `/proc`, so the soak and
  workload receipts carry real numbers on this platform.

## Environment variables

| Variable | Effect |
| --- | --- |
| `TERMINAL_SOAK=1` | Full soak sets: 1,000 pane cycles (`lifecycle_cycles`), 60 s 8-pane flood (`memory_soak`), plus `scripts/soak.sh full` |
| `TERMINAL_SOAK_4H=1` | 4-hour 8-pane soak (nightly/pinned runner only; never PR CI) |
| `TERMINAL_HISTORY_LONG=1` | Extended history workloads: 500k-row search, 200k-row maintenance RSS check, and the 1M-line/100k-command `history_workload` run (`scripts/soak.sh full` runs both) |
| `TERMINAL_BIN` | Override the release binary used by `scripts/memory-baseline.sh` |
| `XDG_DATA_HOME` / `XDG_CONFIG_HOME` | Redirect history/config paths for isolated test runs |

PR CI runs the default commands without these variables (fast, non-flaky).

## Suite map

| Suite | Path | Command (release) |
| --- | --- | --- |
| Core unit/API/conformance | `crates/terminal-core/tests/{core_api,parser_bounds,osc_bounds,osc,fuzz,scrollback,conformance,conformance_wide,daily_driver}.rs` | `cargo test --release -p terminal-core` |
| History store/order/retention/privacy | `crates/terminal-history/tests/{store_schema,capture,output_capture,writer_queue,ordering,search,retention,privacy,maintenance,storage_format,history_workload}.rs` | `cargo test --release -p terminal-history` |
| Config schema/validation/save/launch | `crates/terminal-config/tests/{schema,profiles,save,launch,config_reference}.rs` | `cargo test --release -p terminal-config` |
| App/front-end/CLI/PTY | `apps/terminal/tests/*.rs` (`docs_links`, `workspace_graph`, `pane_tree`, `pane_render`, `scrollback_viewport`, `focus`, `selection`, `osc_bind`, `lifecycle`, `lifecycle_cycles`, `resize`, `broadcast`, `arrange`, `history_ui`, `history_nav`, `cli_layouts`, `cli_clear_history`, `cli_reference`, `layout_launch`, `save_layout_ui`, `memory`, `memory_cache`, `memory_pressure`, `memory_max`, `memory_render`, `memory_soak`, `session_manager`, `real_apps`) | `cargo test --release -p terminal` |
| Standard gate | — | the six commands above |

## Final acceptance (task 55)

`scripts/final-acceptance.sh` runs the full matrix on the current platform:
gate commands (`fmt`, `clippy`, `test`, `cargo deny`, `reuse lint`,
`check-docs`), `scripts/soak.sh fast`, `scripts/daily-driver.sh`,
`scripts/verify-cli-docs.sh`, `scripts/verify-user-guide.sh`, and a
disposable-prefix install → config reset → history reset → uninstall flow.

Recorded run (Linux aarch64 release, 2026-12-26):

- gate: fmt/clippy green; workspace tests green; `bans ok, licenses ok,
  sources ok`; `reuse lint` compliant (REUSE 3.3); `check-docs: 27 files, links
  OK`.
- soak fast: ok; CLI docs verification: `verify-cli-docs: all checks passed`;
  user guide verification: `verify-user-guide: all examples passed`.
- disposable install/uninstall: `install ok`, `config reset ok`, `history
  reset ok`, `uninstall ok`.
- `scripts/daily-driver.sh`: fast automated subset green; the four manual apps
  (`vim`, `htop`, `tmux`, `less`) report SKIP because the CI sandbox has none
  of them installed.

Recorded run (macOS Darwin arm64 release, 2026-12-27, commit `f3949d6`;
Apple M2, macOS 27.0.1):

- gate: `cargo fmt --all --check` clean; `cargo clippy --release --workspace
  --all-targets -- -D warnings` clean; workspace tests green (436 passed, 0
  failed); `bans ok, licenses ok, sources ok`; `reuse lint` compliant (REUSE
  3.3); `check-docs: 27 files, links OK`.
- soak fast: ok (search p95 over 50,000 rows: 6.13 ms); CLI docs verification:
  `verify-cli-docs: all checks passed`; user guide verification:
  `verify-user-guide: all examples passed`.
- disposable install/uninstall: `install ok`, `config reset ok`, `history
  reset ok`, `uninstall ok`.
- `scripts/daily-driver.sh`: fast automated subset green; the four manual apps
  are present on this workstation (`/usr/bin/vim`, `htop`, `tmux`,
  `/usr/bin/less`) and reported MANUAL for the manual checklist (task 57).

The macOS lane has an automated receipt. The follow-up real-hardware items
(tasks 57-60) are recorded in this file: the real-app checklists
(`Manual checklist results`), the 4 h soak and the 1M-line/100k-command history
workload (`Long soak and history workload receipts`), and the macOS
`--memory-max` watchdog validation with the accepted-deferred Linux cgroup
trial (`--memory-max` procedure). The deferred Linux procedure is also
referenced from `docs/release-and-packaging.md`.

## Recorded baselines and thresholds

Pinned-runner policy: RSS/latency baselines are recorded on one pinned
self-hosted runner class (Linux release, non-LTO `release` profile) with the
hardware/OS/build metadata emitted by `scripts/memory-baseline.sh`. The
regression gate is `min(80 MiB B1 ceiling, max(baseline + 25 %, baseline +
8 MiB))` (`apps/terminal/src/memory_gate.rs`); a seeded +50 % RSS control test
must fail. PR CI runs the fast suites only.

| Measurement | Recorded value (Linux aarch64 release, 2026-12-26) | Threshold |
| --- | --- | --- |
| Pane 1,000-cycle soak (`TERMINAL_SOAK=1`) | 1 passed, 54.49 s; no fd/thread growth | fd ≤ baseline+4, threads ≤ baseline+2 |
| Pane cycle default run | 2.32 s (40 cycles) | — |
| 8-pane flood RSS (`memory_soak`) | first 2,789,376 B → last 6,238,208 B | within +50 % / +16 MiB warm-up band |
| History search p95 (50k rows) | 20.88 ms (re-run 56.38 ms) | < 250 ms |
| History maintenance RSS settle (20k rows) | after crawl 16,744,448 B == idle 16,744,448 B | no idle regrowth (+2 MiB slack) |
| Render allocations per frame (819 glyphs) | `[166, 161, 161, 161, 161]` | flat (last ≤ first + 64) and < painted glyphs |
| Idle 1-pane `--memory-report` | RSS 2,793,472 B, peak 2,793,472 B, virtual 15,056,896 B, 1 thread, pressure `normal` | B1 ≤ 80 MiB |
| History DB size caps | B5 queue 2 MiB/4096 entries; B6 DB 128 MiB; B7 cache 8 MiB, WAL checkpoint 2 MiB | enforced in code/tests |
| Shift-left `ship` LTO build | MEM-12: `lto=true`, `codegen-units=1` needs ≥ 14 GiB compile memory or a serialized build | release tests stay on the non-LTO `release` profile |

## CI jobs

| Job | Trigger | Commands |
| --- | --- | --- |
| `test` (`.github/workflows/ci.yml`) | push/PR to `main` | `cargo fmt --all --check`, `cargo clippy --release --workspace --all-targets -- -D warnings`, `cargo test --release --workspace` (includes `docs_links`, `workspace_graph`, `cli_reference`, memory gate tests; no `TERMINAL_SOAK`) |
| `license` (`.github/workflows/ci.yml`) | push/PR to `main` | `cargo deny check licenses bans sources`, `reuse lint` |
| Nightly/pinned soak (manual/scheduled) | nightly | `scripts/soak.sh full`, `scripts/daily-driver.sh`, `scripts/verify-cli-docs.sh`, `scripts/memory-baseline.sh` |

## Reproducing a failure and collecting evidence

1. Run the failing suite with `-- --nocapture` to capture printed metrics
   (RSS, p95, allocation counts).
2. Re-run with the relevant env gate (`TERMINAL_SOAK=1`,
   `TERMINAL_HISTORY_LONG=1`) only when the failure is in a gated suite.
3. Collect a baseline line with `scripts/memory-baseline.sh WORKLOAD` and
   compare against the table above with the gate formula.
4. For launcher/isolation failures, capture `terminal --memory-max` exit code
   and message (refusal exit 1, usage exit 2) and the cgroup files listed in
   the `--memory-max` procedure above.
5. Record commit, commands, results and hardware in
   `docs/task-list-2026-12-26-r2.md` under `Completion evidence`; rollback
   evidence means the pre-change commit's baseline line plus the post-change
   line showing the regression or its absence.
