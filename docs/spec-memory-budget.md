# Spec: memory budget and low-memory survival

Status: **Implemented** (spec accepted; implementation complete, see status notes below) · Last updated: 2026-12-26 (review revision)  
Related: [Architecture](architecture.md) · [Multi-pane](spec-multipane.md) · [Security and privacy](security-privacy.md) · · [ADR-0003-memory-pressure-policy.md](decisions/ADR-0003-memory-pressure-policy.md)
[History index](spec-history-index.md) · [Layouts and profiles](spec-layouts-and-profiles.md) ·
[Memory lessons from chat logs](memory-lessons-from-chat-logs.md)

> **Why this exists:** previous terminal/TUI/desktop attempts in our chat history
> died or degraded from memory growth. This spec turns the reviewed chat-log
> lessons (summarized in the repository at
> [memory-lessons-from-chat-logs.md](memory-lessons-from-chat-logs.md)) into
> explicit, testable budgets and pressure behaviour, so `terminal` degrades
> gracefully instead of being OOM-killed.

---

## 1. Goals and non-goals

**Goals**
- Bounded, predictable memory in the UI, core, per-pane scrollback, history
  index and caches; memory returns to baseline when tabs/panes close.
- Survive low-RAM hosts and floods: no unbounded channels/buffers, no
  per-frame growth, no refused allocation panics from attacker-controlled sizes.
- Graceful degradation under memory pressure (shed caches/scrollback, pause
  indexing, keep input responsive) before an OOM kill; **no destructive default**.
- Measurable budgets with CI/soak gates and `--memory-report` diagnostics.
- Optional launcher hard cap that does not kill the calling shell and preserves
  GUI session access.

**Non-goals**
- A hard real-time guarantee or a kernel-enforced RSS ceiling on macOS.
- Bounding GPU VRAM or external shell process memory (documented, measured
  separately).
- Multi-machine memory scheduling.

---

## 2. Current-code risks (audit, 2026-12-26)

| Location | Observed | Risk | Requirement |
| --- | --- | --- | --- |
| `apps/terminal/src/session.rs` | `mpsc::channel()` (unbounded); one reader thread per session with `[0u8; 8192]` and a fresh `Vec` per chunk | Output flood grows the channel/frame heap; no backpressure | MEM-2, MEM-4 |
| `apps/terminal/src/app.rs` | `while let Ok(chunk) = self.rx.try_recv()` drains everything per frame; paints every cell with egui painter | One noisy pane can starve input/render; per-frame allocation/repaint cost scales with panes × cells | MEM-3, MEM-5 |
| `crates/terminal-core/src/lib.rs` | `csi: String`, `utf8: Vec<u8>` have no explicit cap; OSC payloads are skipped without a bounded dispatcher; `cells` is `rows*cols` with no scrollback yet | Malformed stream can grow buffers; OSC 52/Kitty/OSC 133 need per-protocol bounds; scrollback addition multiplies per-pane memory | MEM-1, MEM-6 |
| `apps/terminal/src/app.rs` | Full-window single terminal; no scrollback/history | New pane/history features must land with budgets from day one | MEM-6, MEM-7, MEM-8 |
| `Cargo.toml` | `ship` profile uses `lto=true`, `codegen-units=1`; `release` uses `lto=false` | LTO builds can exceed small CI containers (chat-log lesson) | MEM-12 |

---

## 3. Memory budgets (normative defaults; tune only with measurement)

All sizes are per-process unless stated. “Soft” budgets trigger degradation;
“hard” caps refuse an operation or prune data. Numbers marked *initial* are
unverified targets until task 22/40 baselines are measured.

| # | Component | Default budget | Hard cap / behaviour |
| --- | --- | --- | --- |
| B1 | Baseline UI + core + one pane (RSS) | *initial* target **≤ 80 MiB RSS** idle in release build | Record as pinned-runner baseline; regression gate on pinned runner with wider band (§6.2) |
| B2 | Per-pane terminal grid + scrollback + history ring | **≤ 4 MiB** default | **≤ 16 MiB** hard per pane; oldest scrollback dropped/spilled; admission conjunctive with B11/B12 |
| B3 | Scrollback (in-memory ring) | `scrollback.max_lines = 5000` (ceiling) and `scrollback.max_bytes = 2 MiB` **actual representation bytes**, whichever first | See representation freeze below; drop oldest lines; keep viewport/top screen intact |
| B4 | Per-pane PTY output queue | **≤ 256 KiB** queued, **≤ 64 KiB** processed/frame/pane | Backpressure reader (pause/block) when full; coalesce chunks |
| B5 | History writer queue | **≤ 2 MiB** or **4096 entries** | Drop oldest `output` entries (commands kept when possible), record drop counter; never block PTY |
| B6 | History DB on disk | `history.max_db_bytes = 128 MiB` | Prune closed-pane/inactive entries in chunks; alert on disk full |
| B7 | SQLite page cache | `PRAGMA cache_size = -8192` (~8 MiB) | `PRAGMA mmap_size = 0`; bounded WAL (~2 MiB with autocheckpoint 500 pages, checkpointed) |
| B8 | Glyph/image cache (GPU or egui textures) | **≤ 32 MiB** estimated | LRU eviction; drop to minimum under pressure |
| B9 | Worker threads / stacks (all threads) | Account every thread: main/winit event loop, GPU/render driver threads, SQLite writer, per-pane PTY readers (requested stack ≤ 512 KiB each), optional helper, pressure poller | Cap total reserved stack bytes and thread count; cap I/O threads (e.g., 4) + per-pane readers; refuse new panes beyond thread/pane budget with clear message |
| B10 | Index/search query temporaries | **≤ 4 MiB** per query; time budget 250 ms | Cancel/debounce stale queries; LIMIT results |
| B11 | App soft total across panes | **256 MiB** (configurable) | Enter pressure mode (§5); scale budgets by pane count dynamically |
| B12 | Panes per window/layout | `layout.max_panes = 64` AND `min(64, available_budget / per-pane_reserve)` | **Admission check is conjunctive with B11:** refuse pane creation when either the pane cap or remaining soft budget (after reserve) is insufficient; clear error, never OOM |

**B3 scrollback representation (frozen for task implementation):** scrollback
must not store a full `Cell { ch: char, fg: Color, bg: Color, attrs }` grid per
line (about 20–24 B/cell, so 5,000 × 80 cells is ~8–13 MiB and would violate the
2 MiB cap). Implement a compact line representation: UTF-8 text plus
run-length-encoded style runs (`StyleRun { len, fg, bg, attrs }`) and a width/
wrap marker; byte accounting is `text.len() + 12 * style_runs.len() + fixed
line overhead`, and the 2 MiB cap is enforced against that actual encoded size.
The 5,000-line value is an upper bound; wide or heavily styled output will reach
2 MiB first (typically ~1,000–2,000 lines at 80 columns). Add a const/size test
documenting `Cell` size and a test asserting the 2 MiB cap trips before an
unbounded line count. The displayed grid remains a dense `Cell` grid sized to
the viewport only.

**B7/MEM-8 SQLite discipline note (task 42):** `crates/terminal-history/src/maintenance.rs`
bounds the WAL with periodic `PRAGMA wal_checkpoint(TRUNCATE)` at a 2 MiB
threshold and `PRAGMA shrink_memory` release; batched backfill runs a
checkpoint between chunks (`BackfillStats::peak_wal_bytes` bounded near the
threshold); the writer thread runs `periodic_maintenance` after every batch.
Measured evidence (`tests/maintenance.rs`): 20k rows backfilled in 256-row
batches, WAL truncated, RSS after crawl 16,744,448 B == idle 16,744,448 B (no
idle regrowth); `TERMINAL_HISTORY_LONG=1` widens to 200k rows. All DB work is
on the writer thread; no history helper subprocess is required in v1.

**B12 admission note (task 35):** `apps/terminal/src/layout_launch.rs`
`admit_panes` refuses a layout when `panes > layout.max_panes` (64) OR when the
remaining B11 soft budget is less than `panes × PER_PANE_RESERVE_BYTES` (4 MiB
default) — conjunctive, before any pane spawns; the error names the pane count
or the needed/available bytes.

**B6/MEM-8/MEM-9 retention note (task 26):** `crates/terminal-history/src/retention.rs`
enforces B6 (`max_db_bytes` 128 MiB) and per-pane caps in bounded 10k-row
chunks with checkpoints, protects the active pane from global/age pruning,
deletes in FK-safe order and reports `RetentionStats` counters (MEM-9/MEM-10).

**B5/MEM-8 implementation note (task 23):** `crates/terminal-history/src/writer.rs`
implements the bounded writer queue (`QUEUE_MAX_BYTES = 2 MiB`,
`QUEUE_MAX_ENTRIES = 4096`), drop-oldest-output-first policy with
`QueueCounters`, non-blocking `enqueue`, batched writes (256 entries / 250 ms)
and the 500 ms shutdown flush; disk-full stops indexing with one warning. The
queue holds only `QueuedEntry { entry, bytes }` (text + 128 B overhead) and is
drained on the writer thread; WAL/DB size stays bounded (autocheckpoint 500).

**History privacy note (task 22):** output capture stays **off** by default
(`HistoryConfig::store_output = false`); when enabled
(`crates/terminal-history/src/output.rs`) entries are truncated to 64 KiB
with a marker and the display grid/scrollback are untouched, echo/OSC 133
command windows and alternate-screen output are suppressed, and write-time
coalescing (B5-free, writer-side) keeps rows collapsed so the bounded queue
and DB caps are not inflated by duplicate redraws.

**Broadcast memory note (task 17):** broadcast input clones the key byte
buffer once per included pane recipient (`plan_delivery`/`deliver` borrow the
bytes once); it does not accumulate per-pane buffers or per-byte copies, and the
`BroadcastSet` holds only a bool plus a `BTreeSet<PaneId>` of exclusions.

**Implementation note (task 19):** `apps/terminal/tests/lifecycle_cycles.rs`
verifies MEM-6/MEM-11 cleanup: each split/close cycle spawns a PTY, closes the
pane (reader joined, `ThreadAccounting` zeroed), clears the scrollback ring
(`retained_bytes() == 0`) and compares `/proc/self/fd` + `/proc/self/task`
counts against a warm-up baseline; `TERMINAL_SOAK=1` runs the full 1,000
cycles (54.49 s on the pinned Linux runner). Window close (`close_all`/drop)
joins every reader. See [testing-and-benchmarks.md](testing-and-benchmarks.md).

**Implementation note (task 7):** `crates/terminal-core/src/scrollback.rs`
implements the frozen B3 representation: `ScrollbackLine { text, runs:
Vec<StyleRun { len, fg, bg, attrs }>, width, wrapped }`, `ScrollbackRing`
with `SCROLLBACK_MAX_LINES = 5000` and `SCROLLBACK_MAX_BYTES = 2 MiB`
(`retained_bytes()`), oldest-first eviction (`evicted_lines`), oversized
single-line drop (`oversized_dropped`), clamped `offset()`/`viewport(height)`,
`clear()` resetting the counter to 0, `resize()` clamping only (no reflow in
v1). Byte accounting is `text.len() + STYLE_RUN_BYTES (20) * runs + LINE_OVERHEAD
(72)`; the 20/72 constants are the real `size_of::<StyleRun>()` (18 B) and
String+Vec+header overhead so the 2 MiB cap is an upper bound on real memory.
`Terminal` captures rows scroll away from the top of the main screen into the
ring and queues `ScrollbackEvent::CompletedLine` for history capture
(`take_scrollback_events()`); tests in `crates/terminal-core/tests/scrollback.rs`
assert the accounting formula, byte-cap-before-line-cap behaviour, eviction
order, oversized line handling, viewport clamping, drop freeing the ring and
`Cell` size (`<= 32 B`).

**Implementation note (task 8):** `apps/terminal/src/session_manager.rs`
implements B4/MEM-2/MEM-3/MEM-4: `PaneQueue` caps queued bytes at
`QUEUE_MAX_BYTES = 256 KiB` with blocking reader backpressure
(`push_blocking` waits on a condvar, `close()` wakes it), `drain` honors the
64 KiB per-frame cap (`FRAME_DRAIN_BYTES`), `SessionManager::drain_frame`
round-robins across panes, reader threads request `READER_STACK_BYTES =
512 KiB` stacks and are accounted (`ThreadAccounting`: live readers, live
stack bytes, spawned count), and `close_pane`/`close_all`/`Drop` close the
queue, terminate the child and join the reader. Tests in
`apps/terminal/tests/session_manager.rs` cover queue caps, drain cap,
round-robin non-starvation under a `yes` flood, resize propagation, 100
open/close cycles with zero live readers and stack accounting.

**MEM-1 (bounded input before allocation, per protocol class):**
- CSI parameter buffer ≤ 256 B, UTF-8 partial buffer ≤ 4 B, command line ≤ 16 KiB.
- History output-line entry cap = 64 KiB **for history entries only**; the
  displayed grid and scrollback ring are never truncated by this cap.
- OSC payloads are dispatched with per-class caps, not one blanket 8 KiB rule:
  small classes (title OSC 0/2, hyperlink OSC 8, shell-integration OSC 133,
  colour queries) ≤ 8 KiB; **OSC 52 clipboard write** up to
  `clipboard_max_bytes` (default 1 MiB) when clipboard policy allows, with
  explicit truncation/refusal beyond; OSC 52 read (query) is denied by default
  ([spec-multipane.md](spec-multipane.md) MP-9). Kitty graphics uses the APC
  path, not OSC, and gets a separate bounded per-image budget documented in
  `docs/protocol-coverage.md` (do not reject its chunks with the 8 KiB OSC cap).
- OSCs above their cap are discarded safely with a marker/counter; parsing
  continues; no panic/unwrap on attacker-controlled sizes.
- **Implementation cross-reference (task 3):** caps live in
  `crates/terminal-core/src/bounds.rs` (`ParserBounds`, `DiscardCounters`,
  `OscPayload`, `truncate_command`, `truncate_output_line`), enforced by the
  `Terminal` parser in `crates/terminal-core/src/lib.rs`; tests in
  `crates/terminal-core/tests/{parser_bounds,osc_bounds,fuzz}.rs` and the
  bounds table in `docs/protocol-coverage.md`.

---

## 4. Structural rules (no leaks, no slow growth)

- **MEM-2 (bounded channels/backpressure)** PTY reader → app uses a bounded
  queue per pane (B4). When full, the reader pauses (OS pipe backpressure)
  rather than accumulating `Vec` chunks. UI drains at most the per-frame cap and
  round-robins across panes so no pane starves others.
- **MEM-3 (off-thread drain and batching)** Parsing/rendering per frame has a
  byte/time cap; a fast flood is processed over multiple frames. Never clone the
  whole chunk queue or per-cell row data each frame.
- **MEM-4 (thread budget)** Enumerate and account **all** threads in B9. Avoid
  one OS thread per pane where a shared poller can serve many PTYs. If per-pane
  threads are kept for v1: request small stacks (`Builder::stack_size(256*1024)`
  or 512 KiB), account virtual stack reservations for many panes, join threads
  on pane close, and measure RSS/page-touched and mapping counts at 32 panes.
- **MEM-5 (render discipline)** Borrow cells row-by-row or paint from a reused
  visible buffer; no per-frame `String`/`Vec` allocation per cell; reuse buffers
  for input bytes, formatter output and search; bound glyph atlas (B8) and clear
  per-frame UI temporaries.
  *(Task 41 status: `apps/terminal/src/render_scratch.rs` — `RenderScratch`
  reusable input/drain/run/search/status/row buffers with `frame_begin`
  (clears lengths, keeps capacity) and `frame_end` (clears per-frame
  temporaries); `GlyphAtlas` byte-budgeted LRU at `GLYPH_ATLAS_BUDGET_BYTES`
  (32 MiB, B8) using `ByteBudgetCache` admission (oversized glyphs refused
  before clone, `shrink_to_percent`, `clear`); `row_runs` same-style grouping;
  `pane_render::paint_pane_with_scratch` borrows rows, fills the reused run
  buffer and paints one layout call per run instead of per cell. Allocation
  evidence: `tests/memory_render.rs` counting allocator reports
  `painted=819 allocs/frame=[166, 161, 161, 161, 161]` — allocations stay flat
  across frames and are far below painted glyphs; manual smoothness check not
  possible in the headless sandbox.)*
- **MEM-6 (scrollback + history ring)** Scrollback lives in the bounded ring
  representation (B3); a full line is stored once (no duplicate viewport copy);
  resizing discards/reflows within the cap; closing a pane frees grid, scrollback,
  channels and history stream promptly. No process-lifetime arena for
  runtime-mutable state: use a freeing heap allocator and expose retained-byte
  counters per component.
- **MEM-7 (caches vs ownership)** Classify collections before bounding:
  - *Advisory caches* (glyph atlas, parsed layout/format caches, previews,
    inactive-session caches): byte-budgeted LRU with admission limit for
    oversized entries.
  - *Live ownership* (panes, PTYs, sessions, writer queue ownership): never
    evicted under pressure; reserve capacity at admission and return it only on
    verified close so active work isn't lost. A full registry yields an explicit
    refusal message. Pane admission checks both B12 and remaining B11 budget.
- **MEM-8 (SQLite history index)** Use bounded pragmas from B7; run
  `PRAGMA wal_checkpoint(TRUNCATE)` at startup to clear an uncheckpointed WAL;
  batch inserts (256 entries / 250 ms); chunk retention deletes (~10k rows per
  transaction) and checkpoint between chunks; lower `wal_autocheckpoint`; call
  SQLite memory release after periodic checkpoints where the API supports it
  (e.g., release cached statements/pages). Do all DB work on a writer thread;
  initial backfill/rebuild runs in a helper subprocess or low-priority worker if
  it can spike the UI process.
- **MEM-9 (no unbounded parse/index state)** History index queues, pane metadata
  maps, notification lists and search histories are bounded by count/bytes;
  `text_hash` dedup caches use the same LRU admission rule.
- **MEM-10 (counters/traces)** Maintain retained-byte counters for at least:
  viewport grids, scrollback ring, per-pane metadata, PTY queues, history writer
  queue, SQLite page cache/WAL, glyph/image caches, UI buffers, thread stacks.
  Expose via `terminal --memory-report` (text/JSON: component counters, RSS,
  peak RSS, pressure level, panic-free snapshot) and in tests. Lifecycle traces
  must include cache buckets, and pruning a node must zero its bucket.
- **MEM-11 (eviction determinism)** Eviction order is deterministic and tested:
  oldest scrollback lines → oldest closed-pane history → inactive-session cache
  → glyph atlas LRU. Active pane viewport is never evicted; active pane history
  is only trimmed by its own per-pane cap.
- **MEM-12 (build/CI memory is separate from runtime memory)** Release tests run
  on the non-LTO `release` profile. The `ship` profile (`lto=true`,
  `codegen-units=1`) documents ≥14 GiB compile memory (or serialized build);
  never attribute a pre-test SIGKILL to app memory or change release flags before
  checking kernel/container OOM evidence.
- **MEM-13 (low-memory status/recovery)** Returning to Normal restores budgets
  lazily (do not immediately reload all caches; refill on demand) and emits one
  transition status event per change.
- **MEM-14 (optional launcher hard cap)** `--memory-max` follows §5.3; default
  runtime pressure behaviour is non-destructive.

---

## 5. Low-memory detection and degradation

*(Task 38 status: `apps/terminal/src/cache.rs` — `ByteBudgetCache` refuses
oversized entries before cloning (`CacheError::EntryTooLarge`), deterministic
LRU eviction (`evict_one_lru`/`evict_to`/`shrink_to_percent`) with budgets
`GLYPH_ATLAS_BUDGET_BYTES = 32 MiB` (B8) and 8 MiB inactive cache;
`LiveRegistry` protects active panes/sessions from eviction; `eviction_order`
is the MEM-11 order oldest scrollback → oldest closed-pane history → inactive
cache → glyph LRU; `ladder_actions`/`closes_user_panes` implement the §5.2
pressure ladder (non-destructive default; close-oldest-pane/exit only as
explicit Critical opt-ins); `ThreadBudget` enforces the B9 thread cap and
stack budget; the conjunctive B12 admission is `layout_launch::admit_panes`
(verified at both the pane cap and the budget reserve). Tests in
`apps/terminal/tests/memory_cache.rs`.)*

*(Task 39 status: `apps/terminal/src/pressure.rs` — allocation-light signal
parsing (`parse_meminfo_mem_available`/`parse_meminfo_total`,
`parse_cgroup_value` incl. `max`, `sample_from_fixtures`), `evaluate` (Critical
when cgroup `memory.max` or the hard cap is reached; High when cgroup ≥
`memory.high` or `MemAvailable < max(512 MiB, 10 % RAM)`; Elevated when the
B11 soft budget is crossed; else Normal), `PressureMonitor::update` emitting a
single `LevelEvent` per level change with the §5.2 ladder actions and
`lazy_restore` on Normal (MEM-13), `status_line` for MEM-14,
`format_transition` logs (levels/actions only — no history text),
`critical_is_non_destructive` (default `oom_action = degrade`), and
`read_live_sample` from `/proc/meminfo` + cgroup v2 files; tests in
`apps/terminal/tests/memory_pressure.rs`.)*

### 5.1 Pressure signals

- **Linux**: `MemAvailable` from `/proc/meminfo`; cgroup v2 `memory.current` /
  `memory.high` / pressure files when inside a container/unit. Trigger pressure
  when available memory `< max(512 MiB, 10 % of RAM)` or cgroup usage reaches
  high threshold. Use available RAM, not swap, as the guard metric.
- **macOS**: use a verified system memory-pressure source — preferably
  `dispatch_source_create(DISPATCH_SOURCE_TYPE_MEMORYPRESSURE, ...)` or a
  documented host-statistics API (`host_statistics64`/`vm_statistics64` plus
  `kern.memorystatus_vm_pressure_level` only after confirming its availability
  on the target macOS versions); do not assume an unverified `sysctl` key.
  Fallback: sampled free+inactive pages. Do not rely on `RLIMIT_AS` — macOS
  memory enforcement may be unavailable via address-space limits; a sampled
  physical RSS watchdog is the accepted fallback and must be labelled as such.
- Poll at low frequency (e.g., every 2 s; 100 ms only for an explicit hard-cap
  watchdog) and keep pollers allocation-free; cache procfs handles between polls
  rather than reopening per tick.

### 5.2 Pressure mode ladder (non-destructive default)

| Level | Trigger | Actions |
| --- | --- | --- |
| **Normal** | signals healthy | normal budgets |
| **Elevated** | signal warns or soft total (B11) crossed | flush SQLite WAL + release memory; clear temporary query buffers; reduce inactive caches to 50 %; pause backfill/index rebuild; **refuse new pane admission only if B11/B12 reserve insufficient** with clear message |
| **Pressure** | low available memory / cgroup near `MemoryHigh` | trim every pane’s in-memory scrollback to `min(256 KiB, B3)` (oldest dropped; persisted lines remain in DB); drop glyph/image cache to minimum; shrink writer queue to 512 KiB (drop output entries as needed); reduce per-frame processing caps; show a one-line status/banner; keep focused pane responsive; refuse new panes/tabs with clear refusal message |
| **Critical / hard cap** | cgroup `MemoryMax` or explicit `--memory-max` hit; RSS watchdog exceeds hard cap | first free all caches/scrollback; then apply the configured `oom_action`: **default `"degrade"`** = refuse new panes, drop caches/scrollback, show warning, continue with the current panes; opt-in `"close-oldest-pane"` = close oldest non-focused pane(s) and notify; `"exit"` = attempt clean shutdown (flush budget, no panic). Never silently kill sibling shells |

- **No user shell/job is closed by default.** `close-oldest-pane`/`exit` are
  explicit opt-ins for hard-cap configurations. The default hard-cap behavior
  degrades and refuses new admissions.
- **MEM-13** Returning to Normal restores budgets lazily (do not immediately
  reload all caches; refill on demand).
- **MEM-14** User-visible: a one-line status when degradation starts/ends;
  `--memory-report` shows current level and counters; no modal dialogs that
  allocate heavily during pressure.

### 5.3 Optional launcher hard cap (opt-in, systemd-user Linux only in v1)

*(Task 40 status: `apps/terminal/src/memory_max.rs` — `parse_memory_size`
(K/M/G suffixes), `SystemdProbe::check` refusing `NotLinux`/
`MissingSessionBus`/`MissingUserManager`/`MissingMemoryController` with clear
messages and **no silent fallback**, `build_systemd_run_args`
(`systemd-run --user --scope -p MemoryHigh` (90 %) `-p MemoryMax -p
MemorySwapMax=0 -p TasksMax=256 -p OOMPolicy=kill`, `--setenv` for
`FORWARDED_ENV` incl. `DISPLAY`, `WAYLAND_DISPLAY`, `XAUTHORITY`,
`XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`, `XDG_CURRENT_DESKTOP`,
`AT_SPI_BUS_ADDRESS`), `verify_cgroup_files` (memory.max/high/swap/pids),
macOS `RssWatchdog` (100 ms sampled RSS, labelled not an address-space bound);
`terminal --memory-max SIZE` in `cli.rs`/`main.rs`. Tests in
`apps/terminal/tests/memory_max.rs`; the disposable-host over-budget trial is
not run in this sandbox and remains for the task 55 acceptance evidence.)*

- **Linux v1 scope:** `terminal --memory-max 512M` is supported only when a
  systemd **user manager** with delegated cgroup v2 memory controller and the
  session D-Bus are available. Launch the app inside a dedicated transient user
  unit/scope with `MemoryHigh < MemoryMax`, hard `MemoryMax`, `MemorySwapMax=0`,
  a `TasksMax` cap, `OOMPolicy=kill`, while the calling shell stays outside the
  unit. Forward the GUI/session environment explicitly (at least `DISPLAY`,
  `WAYLAND_DISPLAY`, `XAUTHORITY`, `XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`,
  `XDG_CURRENT_DESKTOP`, and the Wayland/portal socket paths; preserve
  portals/AT-SPI access). Verify effective cgroup files (`memory.high`,
  `memory.max`, `memory.swap.max`, `pids.max`) after launch rather than trusting
  the wrapper command line.
- **Non-systemd Linux or missing user manager/controller:** refuse
  `--memory-max` with a clear error explaining the requirement; do **not** run a
  silent fallback that loses session bus/display access. The user can still run
  the app under their own externally configured cgroup.
- **macOS:** sampled physical-RSS watchdog (e.g., 100 ms) enforcing the
  configured budget; document that polling allows temporary overshoot and is not
  a strict kernel address-space bound (virtual reservations, GPU memory and
  child processes are outside it).
- Never put the caller shell in the same memory-limited unit; test that
  exhausting the budget leaves the calling shell alive.

---

## 6. Diagnostics and test gates

### 6.1 Diagnostics

*(Task 37 status: `apps/terminal/src/memory.rs` — `MemoryCounters` with eight
independent component counters (grids, scrollback, pane metadata, PTY queue,
history, cache, UI buffers, thread stacks; `add`/`set`/`clear`/`clear_all`,
`total_bytes`), `PressureLevel::from_usage` (normal < 70 %, elevated ≥ 70 %,
high ≥ 85 %, critical ≥ 95 % of the B11 256 MiB soft budget), process metrics
sampled separately from `/proc/self/status` (RSS / peak RSS / virtual size),
`terminal --memory-report [--json]` (`run_memory_report`) and
`scripts/memory-baseline.sh` recording commit/build/hardware/workload
metadata. Tests in `apps/terminal/tests/memory.rs`.)*

- `terminal --memory-report`: print process RSS/peak RSS plus component counters
  (grids, scrollback, queues, caches, DB size/WAL, threads/stacks) and pressure
  level; JSON with `--json`.
- Structured logs (stderr/opt-in file): on pressure transitions and pruning,
  log component, bytes before/after, reason; never log history text or secrets.
- Distinguish metrics in reports: process RSS vs process-tree sum, anonymous vs
  mapped/file-backed, heap peak vs RSS, virtual address space; do not relabel
  VIRT as used memory.

### 6.2 Automated gates

*(Task 43 status: `apps/terminal/src/memory_gate.rs` — `MemoryGate::limit` =
`min(ABSOLUTE_RSS_CEILING_BYTES (B1 80 MiB), max(baseline + 25 %,
baseline + 8 MiB))`; `evaluate` returns Pass/Fail; `parse_baseline_line`
reads the baseline JSON `commit`/`rss_bytes`. `scripts/soak.sh` runs the
suites (parser fuzz bounds, 8-pane flood, pane cycles, 512 MiB low-memory
fixtures, search p95, startup recovery, baseline JSON; `full`/`TERMINAL_SOAK=1`
adds the 1M-line history workload); `apps/terminal/tests/memory_soak.rs`
covers the gate band, a seeded 50 % regression control proving the gate fails,
baseline metadata parsing, a bounded 8-pane flood RSS check and the soak
script checks. PR CI stays fast without `TERMINAL_SOAK`; the full soak runs
scheduled/nightly on the pinned runner. MEM-12: the `ship` LTO profile
(`lto=true`, `codegen-units=1`) needs ≥ 14 GiB build memory or a serialized
build; release tests stay on the non-LTO `release` profile.)*

**Unit**
- MEM-1: malformed input tests for per-class CSI/OSC/UTF-8/history-output/command
  bounds (including OSC 52 up to 1 MiB and rejection above; OSC 8/133 small;
  display grid not truncated); assert parser continues after overflow without
  panic and without growth.
- Ring representation/eviction determinism (MEM-11/B3 byte accounting and
  `Cell` size const); oversized cache admission refusal (MEM-7); layout
  `max_panes` + B11 conjunctive admission refusal (B12).
- SQLite pragmas/version/recovery/trigger integrity and chunked-retention tests.

**Integration / soak**
- Flood test: 8–32 panes, each `yes`/`cat` large output for 60 s; assert per-pane
  B4 cap honored, UI responsive, RSS bounded by B2×panes + baseline and returns
  toward baseline after output stops (`kill` children).
- Pane lifecycle: 1,000 open/split/close cycles; RSS/threads/fds return to
  baseline (no leak); 4-hour soak with 8 panes + history queries: RSS slope near
  zero after warmup.
- History workload: 1M lines / 100k commands; DB reaches `max_db_bytes` and
  prunes; search p95 < 250 ms at 500k rows with index-plan check; WAL bounded;
  startup recovery bounded; memory under B5/B7/B10.
- Low-memory simulation: run under a 512 MiB cgroup (or macOS watchdog) with a
  demanding 32-pane workload; pressure ladder triggers, app survives or follows
  explicit policy; calling shell unaffected in `--memory-max` mode.
- Build-memory note in CI docs: release tests use the `release` profile; LTO
  `ship` builds need ≥ 14 GiB or serialized builds (an 8 GiB cap SIGKILLed rustc
  before tests in chat logs).

**Baseline / CI policy (not flaky on shared runners)**
- CI pull-request gates run unit/integration/light tests and doc/license checks.
- RSS/soak gates run on a **pinned runner class or self-hosted runner** with
  recorded hardware/OS/build profile; use commit-based baselines with a wider
  band (e.g., max(+25 %, +8 MiB) over rolling baseline) plus absolute ceilings
  from B1/B2/B11 rather than ±10 % on GitHub-hosted shared runners.
- Scheduled/nightly full soak and low-memory runs; baseline JSON stored with
  commit/workload metadata; a deliberate seeded regression control verifies the
  gate fails.

---

## 7. Chat-log evidence applied

The reviewed chat-derived lessons that drive these requirements are summarized
in the repository at [memory-lessons-from-chat-logs.md](memory-lessons-from-chat-logs.md)
(snapshot 2026-12-26). Key mappings:

| Lesson (topic) | Lesson in one line | Requirement adopted here |
| --- | --- | --- |
| `q-tui-rss` | TUI crash with peak RSS 15 MB vs 8 MB baseline | Baseline RSS gates and per-feature regression checks (MEM-10, §6.2) |
| `q-tui-memory` | TUI peak memory is mostly thread stacks/debug overhead; measure ReleaseFast separately | Measure release build; budget thread stacks (MEM-4, B1/B9) |
| `q-rss-heap` | Heap peak and RSS are different metrics | Report both distinctly (MEM-10, §6.1) |
| `q-bound-desktop-session-cache-by-estimated-bytes` | Preloaded sessions retained large copies; bound caches by estimated bytes with admission limit + LRU | Advisory cache byte budgets and admission rule (MEM-7, B8) |
| `q-isolate-workspace-memory-indexing-in-helper-subprocess` | glibc arenas retained GiBs; move indexing/backfill to helper subprocess; check budget before cloning | Index/backfill isolation and pre-clone budget check (MEM-7, MEM-8) |
| `q-use-a-freeing-heap-allocator-for-runtime-state` | Process-lifetime arena prevented runtime frees | No arena for mutable runtime state; freeing heap + retained counters (MEM-6, MEM-10) |
| `q-account-for-retained-caches-in-lifecycle-memory-traces` | Lifecycle traces missed layout/scene/image/font caches | Explicit cache buckets, prune-on-node removal (MEM-10, MEM-11) |
| `q-bound-live-registries-with-admission-instead-of-eviction` | Evicting live registry entries loses active ownership | Separate advisory caches from live ownership; admission control (MEM-7) |
| `q-budget-thread-stack-reservations-in-parallel-worker-pools` | Thread stacks dominate memory as workers scale | Enumerate/budget all threads/stacks, shared poller consideration (B9, MEM-4) |
| `q-checkpoint-sqlite-wal-and-disable-mmap-for-low-rss` | 873 MB idle RSS from mmap + unchecked 424 MB WAL | `mmap_size=0`, startup `wal_checkpoint(TRUNCATE)` (MEM-8, B7) |
| `q-chunk-bulk-updates-to-keep-sqlite-wal-bounded` | One big UPDATE wrote huge WAL under hard cap | Chunk retention deletes/updates, checkpoint between chunks (MEM-8) |
| `q-release-sqlite-memory-after-periodic-checkpoint` | Bounded cache still high from WAL/statement caches | Release SQLite memory after periodic checkpoints (MEM-8) |
| `q-db-page-cache` | WAL/heap bounds miss DB page-cache growth | `cache_size` bound + cgroup-aware budgets (B7, §5) |
| `q-use-cgroup-v2-for-summed-process-tree-memory-budgets` | Per-process rlimits don't bound process trees; use cgroup v2 with MemoryHigh/Max, SwapMax=0, OOMPolicy=kill | Launcher `--memory-max` design (5.3) |
| `q-isolate-systemd-launcher-memory-limit-from-parent` | Limiting launcher cgroup killed calling terminal too | Keep caller shell outside the dedicated unit; test both I/O modes (5.3) |
| `q-preserve-macos-memory-enforcement-when-address-space-limits-fail` | RLIMIT_AS unsupported on macOS; sampled physical watchdog is fallback, not address-space cap | macOS watchdog wording/behaviour (5.1, 5.3) |
| `q-bind-memory-guard-thresholds-to-available-ram-instead-of-swap` | Guard watched swap after policy moved to RAM | Pressure signals use MemAvailable/RAM, not swap (5.1) |
| `q-diagnose-browser-startup-oom-as-virtual-reservation` | Startup crash was RLIMIT_AS/virtual reservation, not RSS need | Distinguish virtual/address-space limits in reports (§6.1) |
| `q-distinguish-process-resident-memory-from-free-cache-and-virtual` | RES vs VIRT vs free/cache labels | Metrics definitions in §6.1/§6.2 |
| `q-distinguish-per-process-rss-peaks-from-tree-memory` | Child peak ≠ simultaneous tree peak | Tree accounting documented for tests/memory report |
| `q-separate-mapped-rss-anonymous-memory-and-pread-latency` | Total RSS vs anonymous vs I/O latency | Report separately; don't infer anonymous from RSS |
| `q-cut-render-and-label-allocations-in-terminal-process-monitor` | Per-frame clones/allocations in terminal TUI | Render borrowing/reuse rule MEM-5 |
| `q-bound-parser-fuzz-cases-against-downstream-oom` | Unbounded parser fuzz input OOM'd downstream | Per-class input bounds MEM-1 + bounded fuzz cases (§6.2) |
| `q-diagnose-pre-test-sigkill-during-release-lto-as-container-oom` | 8 GiB container SIGKILLed rustc during release LTO | Build-memory documentation and CI guidance (MEM-12, §6.2) |
| `q-diagnose-macos-terminal-hangs-under-swap-pressure` | Hang correlated with swap/WindowServer pressure; keep disk space for swap | Disk/WAL headroom check before indexing; pressure diagnostics (§5, §6.1) |
| `q-cache-procfs-status-handles-between-rss-polls` | Reopening `/proc` per poll added overhead | Low-frequency cached pressure pollers (§5.1) |
| `q-attribute-massif-memory-to-app-code-vs-debug-runtime` | Debug runtime overhead mixed with app allocations | Release-build measurement and Massif attribution guidance (§6) |
| `q-attribute-cargo-storage-and-test-memory-to-the-correct-phase` | Mixed build/test memory phases | Separate build vs run memory documentation (§6.2) |
| `q-separate-glibc-arena-retention-from-live-allocations` | glibc arenas retain RSS after frees | Track retained vs live; helper isolation for indexers (MEM-7/8) |

---

## 8. Failure modes

| Situation | Behaviour |
| --- | --- |
| Output flood (e.g., `yes`, `cat /dev/urandom`) | Bounded queue + backpressure; drain cap per frame; UI input stays responsive; scrollback capped; history queue drops oldest output with a counter |
| Many panes/layout beyond budget | Admission error at `max_panes` or B11 reserve; no panic; no killing existing panes |
| Memory allocation failure in parser/app | No unbounded preallocation from untrusted sizes; checked/bounded parsing; if allocator refuses, show fatal error and attempt clean shutdown (no corrupt DB, flush within budget) |
| SQLite write error/disk full | Stop indexing, warn once, terminal continues; queued entries dropped with counter |
| Low-memory pressure on macOS/Linux | Pressure ladder (§5.2); banner/status; recover when pressure clears |
| Hard-cap cgroup hit | Non-destructive degrade by default; explicit opt-in close/exit; calling shell unaffected |
| Pane close | Frees grid, scrollback, reader thread/channel, history stream; memory returns to baseline (tested) |
| Corrupt crash state | Rename corrupt DB, start fresh; no memory blow-up from recovery loop |

---

## 9. Open questions

*(Resolved in task 55: the optional history helper subprocess was not needed
(ADR-0002/ADR-0003 — in-process writer thread with bounded WAL/cache measured
sufficient); cgroup `memory.high`/`memory.max` polling via `/sys/fs/cgroup`
is the Linux v1 signal with `/proc/meminfo` `MemAvailable` fallback; macOS
uses the sampled physical-RSS watchdog labelled not an address-space bound;
retention defaults remain configurable as specified.)*

1. **Baseline RSS target**: measure first release build on macOS/Linux (B1);
   keep ≤ 80 MiB goal or adjust with evidence.
2. **Per-pane thread model**: per-pane reader threads with 256–512 KiB stacks for
   the first multi-pane slice vs immediate shared poller; measure at 32 panes
   and switch if stacks dominate (lesson).
3. **Scrollback spill to disk**: v1 drops oldest in memory after persisting to
   history DB (when output capture enabled) — should scrollback be fully
   retrievable from disk on scroll-up? Proposal: v1 search/DB; paged scrollback
   v1.1.
4. **Pressure thresholds**: `max(512 MiB, 10 % RAM)` and 256 MiB soft total are
   starting values; confirm after baseline measurements.
5. **`oom_action` default**: now non-destructive `"degrade"`; opt-in
   `"close-oldest-pane"`/`"exit"` for hard-cap configurations. Confirm.
6. **Output capture default**: now off (`store_output=false`); confirm opt-in UX.
