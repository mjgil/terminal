# Testing and benchmarks

Status: **Draft** (expands as tasks land) · Last updated: 2026-12-26  
Related: [memory budget](spec-memory-budget.md) · [architecture](architecture.md) ·
[documentation plan](documentation-plan.md)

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

## Recorded baselines

- 2026-12-26 (Linux, release profile): `lifecycle_cycles` with
  `TERMINAL_SOAK=1` → `test result: ok. 1 passed` in 54.49 s with no fd/thread
  growth beyond the baseline tolerance; lighter default run 2.32 s.
- Task 40/43 measurements of RSS/peak memory and `--memory-report` baselines are
  recorded when those tasks land.
