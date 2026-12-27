# ADR-0003: Memory budgets, pressure policy and launcher hard cap

Status: **Accepted** (reviewed and finalized in task 52) · Last updated: 2026-12-26  
Related: [memory budget spec](../spec-memory-budget.md) (B1..B12, MEM-1..14) ·
[testing and benchmarks](../testing-and-benchmarks.md) ·
[security and privacy](../security-privacy.md) · [architecture](../architecture.md)

## Context

Previous terminal attempts died or degraded from unbounded memory growth. The
design must keep the UI responsive, never grow without bound on malformed or
flooded PTY output, degrade gracefully under low memory before an OOM kill,
and offer an opt-in hard cap that cannot kill the caller's shell.

## Decision

- **Budgets (normative defaults):** B1 baseline ≤ 80 MiB RSS idle; B2 ≤ 4 MiB
  per pane (≤ 16 MiB hard); B3 scrollback 5000 lines / 2 MiB encoded bytes
  (compact text + style runs, `Cell` ≤ 32 B); B4 PTY queue 256 KiB queued /
  64 KiB per frame per pane; B5 history queue 2 MiB / 4096 entries; B6 DB
  128 MiB; B7 SQLite cache 8 MiB (`cache_size=-8192`, `mmap_size=0`, WAL
  autocheckpoint 500, 2 MiB checkpoint threshold); B8 glyph atlas 32 MiB; B9
  thread stacks accounted (512 KiB per reader/batch thread, 32-thread/16 MiB
  stack cap); B10 search temporaries ≤ 4 MiB / 250 ms; B11 soft total 256 MiB;
  B12 `layout.max_panes = 64` AND remaining B11 budget ≥ panes × 4 MiB reserve
  (conjunctive admission, refused before any spawn).
- **Input bounds (MEM-1):** CSI ≤ 256 B, UTF-8 partial ≤ 4 B, small OSC
  (0/2/8/133/colour) ≤ 8 KiB, OSC 52 write ≤ 1 MiB (1 MiB+1 refused), OSC 52
  read denied by default; over-cap input is discarded with counters;
  history-entry caps (16 KiB command, 64 KiB output) never truncate the
  display grid.
- **Bounded structures:** scrollback ring (`ScrollbackRing`), byte-budgeted
  LRU caches with admission refusal before clone (`ByteBudgetCache`,
  `GlyphAtlas`), live registry protecting active panes/sessions, MEM-11
  deterministic eviction order (oldest scrollback → oldest closed-pane history
  → inactive cache → glyph LRU), per-frame scratch buffers with bounded
  allocations (render 819 glyphs → 166/161… allocations/frame).
- **Pressure signals and ladder:** Linux reads `MemAvailable` and cgroup v2
  `memory.current`/`high`/`max` (macOS: sampled RSS/fallback); levels
  Normal/Elevated/High/Critical — Elevated: flush WAL, clear query buffers,
  shrink inactive caches to 50 %, pause backfill; High/Pressure: trim
  scrollback to `min(256 KiB, B3)`, drop glyph cache, shrink writer queue to
  512 KiB, reduce frame caps; Critical: free all caches/scrollback then apply
  `oom_action` (default **`degrade`** = refuse new panes, continue, never
  close user shells; `close-oldest-pane`/`exit` are explicit opt-ins). Level
  changes emit a single transition event with log lines containing
  levels/actions only; returning to Normal restores budgets lazily (MEM-13);
  status banner MEM-14.
- **Diagnostics:** `terminal --memory-report [--json]` reports RSS, peak RSS,
  virtual size (kept distinct), the 256 MiB budget, pressure level, thread
  count and eight component counters; `scripts/memory-baseline.sh` records
  commit/build/hardware/workload metadata. Regression gate:
  `min(80 MiB, max(baseline + 25 %, baseline + 8 MiB))` with a seeded +50 %
  control that must fail.
- **Launcher hard cap:** `terminal --memory-max SIZE` on Linux requires a
  systemd user manager with delegated cgroup v2 memory controller and session
  bus: `systemd-run --user --scope` with `MemoryHigh` (90 %) `< MemoryMax`,
  `MemorySwapMax=0`, `TasksMax=256`, `OOMPolicy=kill`, forwarded GUI/session
  env vars, caller shell outside; refuses with a clear error when unavailable
  (no silent fallback); cgroup files verified. macOS uses a 100 ms sampled
  physical-RSS watchdog explicitly labelled not an address-space bound.

## Consequences

- Memory stays bounded and measurable; the memory report and gate give
  per-commit regression feedback on a pinned runner; PR CI stays fast without
  `TERMINAL_SOAK`.
- The default degradation is non-destructive; only explicit Critical opt-ins
  close panes or exit.
- `ship` LTO builds need ≥ 14 GiB compile memory (MEM-12); tests stay on the
  non-LTO release profile.
- macOS enforcement is a sampled watchdog (temporary overshoot possible), not
  a kernel address-space bound.

## Alternatives considered

- A single global allocator cap or hard `RLIMIT_AS` — rejected: not portable
  (macOS), kills the whole process without graceful degradation.
- Blocking the PTY reader on the history queue — rejected: a slow disk would
  stall the shell; instead the bounded queue drops oldest output and counts.
- Closing the oldest pane by default at Critical — rejected: destroys user
  shells; kept as an explicit opt-in.
- Evicting active panes under pressure — rejected: active pane/session
  ownership is never evicted; caches/scrollback/history are evicted first.

## Measured baselines (2026-12-26, Linux aarch64 release, non-LTO)

- Idle 1-pane `--memory-report`: RSS 2,793,472 B, peak 2,793,472 B, virtual
  15,056,896 B, 1 thread, pressure `normal` (B1 ≤ 80 MiB).
- 8-pane flood: first RSS 2,789,376 B → last 6,238,208 B (within +50 %/16 MiB
  warm-up band).
- Pane cycles `TERMINAL_SOAK=1`: 1,000 cycles in 54.49 s, no fd/thread growth.
- Search p95 (50k rows): 20.88 ms (re-run 56.38 ms) < 250 ms budget.
- Maintenance RSS settle: after crawl 16,744,448 B == idle 16,744,448 B.
- Render allocations/frame with 819 glyphs: `[166, 161, 161, 161, 161]`.

## Requirement and test traceability

| Requirement | Implementation | Tests |
| --- | --- | --- |
| B1/B2/B3, MEM-6/11 | `scrollback.rs`, `memory.rs` | `terminal-core/tests/scrollback.rs`, `terminal/tests/memory.rs` |
| B4/MEM-2/3/4, B9 | `session_manager.rs`, `cache.rs` (`ThreadBudget`) | `terminal/tests/session_manager.rs`, `memory_cache.rs` |
| B5/B6/B7, MEM-8/9/10 | `writer.rs`, `retention.rs`, `maintenance.rs` | `terminal-history/tests/{writer_queue,retention,maintenance}.rs` |
| B8/MEM-7 | `cache.rs`, `render_scratch.rs` | `memory_cache.rs`, `memory_render.rs` |
| B10 | `search.rs` | `terminal-history/tests/search.rs` |
| B11/B12 | `layout_launch.rs::admit_panes` | `terminal/tests/{layout_launch,memory_cache}.rs` |
| MEM-1 | `bounds.rs` | `terminal-core/tests/{parser_bounds,osc_bounds,fuzz}.rs` |
| MEM-5 | `render_scratch.rs`, `pane_render.rs` | `memory_render.rs` |
| MEM-12 | `Cargo.toml` profiles | documented in `testing-and-benchmarks.md` |
| MEM-13/14 | `pressure.rs`, `cache.rs` ladder | `terminal/tests/memory_pressure.rs` |
| Launcher hard cap | `memory_max.rs` | `terminal/tests/memory_max.rs` |

## Review sign-off (task 52)

Reviewed against the implementation, tests and measured baselines on
2026-12-26: budget constants and enforcement match the spec (input bounds,
queues, caches, retention, admission), the pressure ladder tests assert the
exact actions per level and the non-destructive default, the launcher refusals
and cgroup verification are tested, and the measured baselines above show no
open contradictions with B1–B12. Open question (cgroup watchdog sampling in
v1) remains as documented; the optional helper subprocess was not needed.
