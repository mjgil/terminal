# Spec: memory budget and low-memory survival

Status: **Draft** (accepted direction) · Last updated: 2026-12-26  
Related: [Architecture](architecture.md) · [Multi-pane](spec-multipane.md) ·
[History index](spec-history-index.md) · [Layouts and profiles](spec-layouts-and-profiles.md)

> **Why this exists:** previous terminal/TUI/desktop attempts in our chat history
> died or degraded from memory growth. This spec turns the lessons extracted
> into `programming-chat-memory-20261106/lessons/` (see §7) into explicit,
> testable budgets and pressure behaviour, so `terminal` degrades gracefully
> instead of being OOM-killed.

---

## 1. Goals and non-goals

**Goals**
- Bounded, predictable memory in the UI, core, per-pane scrollback, history
  index and caches; memory returns to baseline when tabs/panes close.
- Survive low-RAM hosts and floods: no unbounded channels/buffers, no
  per-frame growth, no refused allocation panics from attacker-controlled sizes.
- Graceful degradation under memory pressure (shed caches/scrollback, pause
  indexing, keep input responsive) before an OOM kill.
- Measurable budgets with CI/soak gates and `--memory-report` diagnostics.
- Optional launcher hard cap that does not kill the calling shell.

**Non-goals**
- A hard real-time guarantee or a kernel-enforced RSS ceiling on macOS.
- Bounding GPU VRAM or external shell process memory (documented, measured
  separately).
- Multi-machine memory scheduling.

---

## 2. Current-code risks (audit, 2026-12-26)

The current slice is small but already has patterns that must not scale into
multi-pane/history code:

| Location | Observed | Risk | Requirement |
| --- | --- | --- | --- |
| `apps/terminal/src/session.rs` | `mpsc::channel()` (unbounded); one reader thread per session with `[0u8; 8192]` and a fresh `Vec` per chunk | Output flood grows the channel/frame heap; no backpressure | MEM-2, MEM-4 |
| `apps/terminal/src/app.rs` | `while let Ok(chunk) = self.rx.try_recv()` drains everything per frame; paints every cell with egui painter | One noisy pane can starve input/render; per-frame allocation/repaint cost scales with panes × cells | MEM-3, MEM-5 |
| `crates/terminal-core/src/lib.rs` | `csi: String`, `utf8: Vec<u8>` have no explicit cap; `cells` is `rows*cols` with no scrollback yet | Malformed escape/UTF-8 stream can grow buffers; scrollback addition will multiply per-pane memory | MEM-1, MEM-6 |
| `apps/terminal/src/app.rs` | Full-window single terminal; no scrollback/history | New pane/history features must land with budgets from day one | MEM-6, MEM-7, MEM-8 |
| `Cargo.toml` | `ship` profile uses `lto=true`, `codegen-units=1`; `release` uses `lto=false` | LTO builds can exceed small CI containers (chat-log lesson) | MEM-12 |

---

## 3. Memory budgets (normative defaults; tune only with measurement)

All sizes are per-process unless stated. “Soft” budgets trigger degradation;
“hard” caps refuse an operation or prune data.

| # | Component | Default budget | Hard cap / behaviour |
| --- | --- | --- | --- |
| B1 | Baseline UI + core + one pane (RSS) | Target set after first profile; initial target **≤ 80 MiB RSS** idle in release build | Record as CI baseline; regression gate ±10 % unless explained |
| B2 | Per-pane terminal grid + scrollback + history ring | **≤ 4 MiB** default | **≤ 16 MiB** hard per pane; oldest scrollback dropped/spilled |
| B3 | Scrollback (in-memory ring) | `scrollback.max_lines = 5000`, `scrollback.max_bytes = 2 MiB` (whichever first) | Drop oldest lines; keep viewport/top screen intact |
| B4 | Per-pane PTY output queue | **≤ 256 KiB** queued, **≤ 64 KiB** processed per frame per pane | Backpressure reader (pause/block) when full; coalesce chunks |
| B5 | History writer queue | **≤ 2 MiB** or **4096 entries** | Drop oldest `output` entries (never block PTY); record drop counter |
| B6 | History DB on disk | `history.max_db_bytes = 128 MiB` | Prune closed-pane/inactive entries in chunks; alert on disk full |
| B7 | SQLite page cache | `PRAGMA cache_size = -8192` (~8 MiB) | `PRAGMA mmap_size = 0`; bounded WAL (~2 MiB with autocheckpoint 500 pages, checkpointed) |
| B8 | Glyph/image cache (GPU or egui textures) | **≤ 32 MiB** estimated | LRU eviction; drop to minimum under pressure |
| B9 | Worker threads / stacks | Reader thread per pane with requested stack **≤ 512 KiB**; prefer shared poller as pane count grows; cap I/O threads (e.g., 4) + per-pane reader stacks accounted | Cap total thread stacks (virtual reservations) per chat-log lesson; refuse pane creation beyond budget with clear message |
| B10 | Index/search query temporaries | **≤ 4 MiB** per query; time budget 250 ms | Cancel/debounce stale queries; LIMIT results |
| B11 | App soft total across panes | **256 MiB** (configurable) | Enter pressure mode (§5); scale budgets by pane count dynamically |
| B12 | Panes per window/layout | 64 panes (`layout.max_panes`) | Admission error beyond limit — never OOM |

**MEM-1** Every allocation driven by external bytes must be bounded *before*
allocation: CSI parameter buffer (e.g., max 256 bytes), OSC payload (max 8 KiB,
discard with state marker beyond), UTF-8 partial buffer (max 4 bytes), decoded
output line (64 KiB), command line (16 KiB), layout arrays (tabs/panes caps).
On overflow, discard the rest of the sequence/line safely and keep parsing;
never `unwrap()`/panic on malformed input.

---

## 4. Structural rules (no leaks, no slow growth)

- **MEM-2 (bounded channels/backpressure)** PTY reader → app uses a bounded
  queue per pane (B4). When full, the reader pauses (OS pipe backpressure)
  rather than accumulating `Vec` chunks. UI drains at most the per-frame cap and
  round-robins across panes so no pane starves others.
- **MEM-3 (off-thread drain and batching)** Parsing/rendering per frame has a
  byte/time cap; a fast flood is processed over multiple frames. Never clone the
  whole chunk queue or per-cell row data each frame.
- **MEM-4 (thread budget)** Avoid one OS thread per pane where a shared poller
  can serve many PTYs. If per-pane threads are kept for v1 simplicity: request
  small stacks (`Builder::stack_size(256*1024)` or 512 KiB), account virtual
  stack reservations for many panes, and join threads on pane close. Verify
  RSS/page-touched and mapping counts scale acceptably at 32 panes.
- **MEM-5 (render discipline)** Borrow cells row-by-row or paint from a reused
  visible buffer; no per-frame `String`/`Vec` allocation per cell; reuse buffers
  for input bytes, formatter output and search; bound glyph atlas (B8) and clear
  per-frame UI temporaries.
- **MEM-6 (scrollback + history ring)** Scrollback lives in a bounded ring
  (B3); a full line is stored once (no duplicate viewport copy); resizing
  discards/reflows within the cap; closing a pane frees grid, scrollback,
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
    refusal message.
- **MEM-8 (SQLite history index)** Use bounded pragmas from B7; run
  `PRAGMA wal_checkpoint(TRUNCATE)` at startup to clear an uncheckpointed WAL;
  batch inserts (256 entries / 250 ms); chunk retention deletes (~10k rows per
  transaction) and checkpoint between chunks; lower `wal_autocheckpoint`; call
  SQLite memory release after periodic checkpoints where the API supports it
  (e.g., release cached statements/pages). Do all DB work on a writer thread;
  initial backfill/rebuild runs in a helper subprocess or low-priority worker if
  it can spike the UI process.
- **MEM-9 (no unbounded parse/index state)** History index queues, pane
  metadata maps, notification lists and search histories are bounded by
  count/bytes; `text_hash` dedup caches use the same LRU admission rule.
- **MEM-10 (counters/traces)** Maintain retained-byte counters for at least:
  viewport grids, scrollback ring, per-pane metadata, PTY queues, history writer
  queue, SQLite page cache/WAL, glyph/image caches, UI buffers. Expose via
  `terminal --memory-report` (text/JSON: component counters, RSS, peak RSS,
  panic-free snapshot) and in tests. Lifecycle traces must include cache buckets,
  and pruning a node must zero its bucket.
- **MEM-11 (eviction determinism)** Eviction order is deterministic and tested:
  oldest scrollback lines → oldest closed-pane history → inactive-session cache
  → glyph atlas LRU. Active pane viewport is never evicted; active pane history
  is only trimmed by its own per-pane cap.
- **MEM-12 (build/CI memory is separate from runtime memory)** Release tests run
  on the non-LTO `release` profile. The `ship` profile (`lto=true`,
  `codegen-units=1`) must document its compile-memory requirement and run
  serialized in bounded containers — an 8 GiB cgroup previously SIGKILLed rustc
  before tests started; give LTO builds ≥ 14 GiB or build outside the capped
  unit. Never attribute a pre-test SIGKILL to app memory or change release flags
  before checking kernel/container OOM evidence.

---

## 5. Low-memory detection and degradation

### 5.1 Pressure signals

- **Linux**: `MemAvailable` from `/proc/meminfo`; cgroup v2 `memory.current` /
  `memory.high` / pressure files when inside a container/unit. Trigger pressure
  when available memory `< max(512 MiB, 10 % of RAM)` or cgroup usage reaches
  high threshold. Use available RAM, not swap, as the guard metric.
- **macOS**: system memory-pressure signal (`dispatch_source` memory pressure
  or `sysctl vm.memory_pressure`/host statistics when available); fallback
  sampled free+inactive pages. Do not rely on `RLIMIT_AS` — macOS memory
  enforcement may be unavailable via address-space limits; a sampled physical
  RSS watchdog is the accepted fallback and must be labelled as such.
- Poll at low frequency (e.g., every 2 s; 100 ms only for an explicit hard-cap
  watchdog) and keep pollers allocation-free; cache procfs handles between polls
  rather than reopening per tick.

### 5.2 Pressure mode ladder

| Level | Trigger | Actions |
| --- | --- | --- |
| **Normal** | signals healthy | normal budgets |
| **Elevated** | signal warns or soft total (B11) crossed | flush SQLite WAL + release memory; clear temporary query buffers; reduce inactive caches to 50 %; pause backfill/index rebuild |
| **Pressure** | low available memory / cgroup near `MemoryHigh` | trim every pane’s in-memory scrollback to `min(256 KiB, B3)` (oldest dropped; already-persisted lines remain in DB); drop glyph/image cache to minimum; shrink writer queue to 512 KiB (drop output entries as needed); reduce per-frame processing caps; show a one-line status/banner; keep focused pane responsive |
| **Critical / hard cap** | cgroup `MemoryMax` or explicit `--memory-max` hit; RSS watchdog exceeds hard cap | first free all caches/scrollback; close oldest non-focused/closed panes if `oom_action = "close-oldest-pane"` (default) and notify; exit cleanly if `oom_action = "exit"`; never panic, never silently kill sibling shells |

- **MEM-13** Returning to Normal restores budgets lazily (do not immediately
  reload all caches; refill on demand).
- **MEM-14** User-visible: a one-line status when degradation starts/ends;
  `--memory-report` shows current level and counters; no modal dialogs that
  allocate heavily during pressure.

### 5.3 Optional launcher hard cap (opt-in)

- `terminal --memory-max 512M` (Linux): re-exec the app inside a dedicated
  transient systemd user unit/scope with cgroup v2: `MemoryHigh` below
  `MemoryMax`, `MemorySwapMax=0` (do not hide pressure in swap), a `TasksMax`
  cap, `OOMPolicy=kill`; the calling shell stays outside the unit. If the user
  manager lacks delegation, use the system manager with explicit user/group/cwd.
  Verify applied limits by reading cgroup files after launch, not just the
  wrapper command line.
- macOS: sampled physical-RSS watchdog (e.g., 100 ms) enforcing the configured
  budget; document that polling allows temporary overshoot and is not a strict
  kernel address-space bound (virtual reservations, GPU memory and child
  processes are outside it).
- Never put the caller shell in the same memory-limited unit; test that
  exhausting the budget leaves the calling shell alive.

---

## 6. Diagnostics and test gates

### 6.1 Diagnostics

- `terminal --memory-report`: print process RSS/peak RSS plus component counters
  (grids, scrollback, queues, caches, DB size/WAL, threads/stacks) and pressure
  level; JSON with `--json`.
- Structured logs (stderr/opt-in file): on pressure transitions and pruning,
  log component, bytes before/after, reason; never log history text or secrets.
- Distinguish metrics in reports: process RSS vs process-tree sum, anonymous vs
  mapped/file-backed, heap peak vs RSS, virtual address space; do not relabel
  VIRT as used memory.

### 6.2 Automated gates

**Unit**
- MEM-1: malformed input tests for max CSI/OSC/UTF-8/output/command bounds;
  assert parser continues after overflow without panic and without growth.
- Ring/eviction determinism (MEM-11); oversized cache admission refusal (MEM-7);
  layout `max_panes` refusal (B12).
- SQLite pragmas/version/recovery and chunked-retention tests.

**Integration / soak**
- Flood test: 8–32 panes, each `yes`/`cat` large output for 60 s; assert per-pane
  B4 cap honored, UI responsive, RSS bounded by B2×panes + baseline and returns
  toward baseline after output stops (`kill` children).
- Pane lifecycle: 1,000 open/split/close cycles; RSS/threads/fds return to
  baseline (no leak); 4-hour soak with 8 panes + history queries: RSS slope
  near zero after warmup.
- History workload: 1M lines / 100k commands; DB reaches `max_db_bytes` and
  prunes; search p95 < 250 ms at 500k rows; WAL bounded; startup recovery time
  bounded; memory under B5/B7/B10.
- Low-memory simulation: run under a 512 MiB cgroup (or macOS watchdog) with a
  demanding 32-pane workload; pressure ladder triggers, app survives or exits
  cleanly by policy; calling shell unaffected in `--memory-max` mode.
- Build-memory note in CI docs: release tests use the `release` profile; if
  running the LTO `ship` profile in a container, give it ≥ 14 GiB/cgroup budget
  (an 8 GiB cap SIGKILLed rustc before tests — chat log lesson).

**Baselines**
- Record baseline RSS at: startup idle (1 pane), 8 panes idle, 8 panes after
  flood, 4h soak, history search. Fail CI if > 10 % over baseline without an
  explicit budget change (baseline stored in `docs/testing-and-benchmarks.md`
  once measured; planned).

---

## 7. Chat-log evidence applied

Checked chat-derived lessons in `/home/m/workspaces/programming-chat-memory-20261106/lessons/`
(these are reviewed extractions with provenance; not all were independently
re-measured here):

| Lesson (topic) | Lesson in one line | Requirement adopted here |
| --- | --- | --- |
| `q-tui-rss` | TUI crash with peak RSS 15 MB vs 8 MB baseline | Baseline RSS gates and per-feature regression checks (MEM-10, §6.2) |
| `q-tui-memory` | TUI peak memory is mostly thread stacks/debug overhead, not data; measure ReleaseFast separately | Measure release build; budget thread stacks (MEM-4, B1) |
| `q-rss-heap` | Heap peak and RSS are different metrics | Report both distinctly (MEM-10, §6.1) |
| `q-bound-desktop-session-cache-by-estimated-bytes` | Preloaded sessions retained multiple large copies; bound non-active session caches by estimated bytes with admission limit + LRU | Advisory cache byte budgets and oversized-entry admission (MEM-7, B8) |
| `q-isolate-workspace-memory-indexing-in-helper-subprocess` | glibc arenas retained GiBs in UI process; move indexing/backfill to helper subprocess; check budget before cloning | Index/backfill isolation and pre-clone budget check (MEM-7, MEM-8) |
| `q-use-a-freeing-heap-allocator-for-runtime-state` | Process-lifetime arena prevented runtime frees | No arena for mutable runtime state; freeing heap + retained counters (MEM-6, MEM-10) |
| `q-account-for-retained-caches-in-lifecycle-memory-traces` | Lifecycle traces missed layout/scene/image/font caches | Explicit cache buckets, prune-on-node removal (MEM-10, MEM-11) |
| `q-bound-live-registries-with-admission-instead-of-eviction` | Evicting live registry entries loses active ownership | Separate advisory caches from live ownership; admission control (MEM-7) |
| `q-budget-thread-stack-reservations-in-parallel-worker-pools` | Thread stacks (~17 MiB each reported) dominate memory as workers scale | Budget stacks, small requested stacks/shared poller (MEM-4, B9) |
| `q-checkpoint-sqlite-wal-and-disable-mmap-for-low-rss` | 873 MB idle RSS from mmap + unchecked 424 MB WAL | `mmap_size=0`, startup `wal_checkpoint(TRUNCATE)` (MEM-8, B7) |
| `q-chunk-bulk-updates-to-keep-sqlite-wal-bounded` | One big UPDATE wrote huge WAL under hard cap | Chunk retention deletes/updates, checkpoint between chunks (MEM-8) |
| `q-release-sqlite-memory-after-periodic-checkpoint` | Bounded cache still high from WAL/statement caches | Release SQLite memory after periodic checkpoints (MEM-8) |
| `q-db-page-cache` | WAL/heap bounds miss DB page-cache growth | `cache_size` bound + cgroup-aware budgets (B7, §5) |
| `q-use-cgroup-v2-for-summed-process-tree-memory-budgets` | Per-process rlimits don't bound process trees; use cgroup v2 with MemoryHigh/Max, SwapMax=0, OOMPolicy=kill | Launcher `--memory-max` design (5.3) |
| `q-isolate-systemd-launcher-memory-limit-from-parent` | Limiting launcher cgroup killed calling terminal too | Keep caller shell outside the dedicated unit; test both interactive/redirected I/O (5.3) |
| `q-preserve-macos-memory-enforcement-when-address-space-limits-fail` | RLIMIT_AS unsupported on macOS; sampled physical watchdog is fallback, not address-space cap | macOS watchdog wording/behaviour (5.1, 5.3) |
| `q-bind-memory-guard-thresholds-to-available-ram-instead-of-swap` | Guard watched swap after policy moved to RAM | Pressure signals use MemAvailable/RAM, not swap (5.1) |
| `q-diagnose-browser-startup-oom-as-virtual-reservation` | Startup crash was RLIMIT_AS/virtual reservation, not RSS need | Distinguish virtual/address-space limits in reports (§6.1) |
| `q-distinguish-process-resident-memory-from-free-cache-and-virtual` | RES vs VIRT vs free/cache labels | Metrics definitions in §6.1/§6.2 |
| `q-distinguish-per-process-rss-peaks-from-tree-memory` | Child peak ≠ simultaneous tree peak | Tree accounting documented for tests/memory report |
| `q-separate-mapped-rss-anonymous-memory-and-pread-latency` | Total RSS vs anonymous vs I/O latency | Report separately; don't infer anonymous from RSS |
| `q-cut-render-and-label-allocations-in-terminal-process-monitor` | Per-frame clones/allocations in terminal TUI | Render borrowing/reuse rule MEM-5 |
| `q-account-for-retained-caches-in-lifecycle-memory-traces` | Cache entries drift from real retained memory | Cache bucket tests MEM-10/11 |
| `q-bound-parser-fuzz-cases-against-downstream-oom` | Unbounded parser fuzz input OOM'd downstream | Parser/API input bounds MEM-1 + bounded fuzz cases (§6.2) |
| `q-diagnose-pre-test-sigkill-during-release-lto-as-container-oom` | 8 GiB container SIGKILLed rustc during release LTO | Build-memory documentation and CI guidance (§6.2) |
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
| Many panes/layout beyond budget | Admission error at `max_panes` or thread/pane budget; no panic |
| Memory allocation failure in parser/app | No unbounded preallocation from untrusted sizes; checked/bounded parsing; if allocator refuses, show fatal error and attempt clean shutdown (no corrupt DB, flush within budget) |
| SQLite write error/disk full | Stop indexing, warn once, terminal continues; queued entries dropped with counter |
| Low-memory pressure on macOS/Linux | Pressure ladder (§5.2); banner/status; recover when pressure clears |
| Hard-cap cgroup hit | Clean handling per policy; calling shell unaffected |
| Pane close | Frees grid, scrollback, reader thread/channel, history stream; memory returns to baseline (tested) |
| Corrupt crash state | Rename corrupt DB, start fresh; no memory blow-up from recovery loop |

---

## 9. Open questions

1. **Baseline RSS target**: measure first release build on macOS/Linux with egui
   (B1); keep ≤ 80 MiB goal or adjust with evidence.
2. **Per-pane thread model**: keep one reader thread per pane with 256–512 KiB
   stack for the first multi-pane slice, or move immediately to a shared poller?
   Proposal: per-pane threads with small requested stacks first; measure at 32
   panes; switch to poller if stacks dominate (lesson).
3. **Scrollback spill to disk**: v1 drops oldest in memory after persisting to
   history DB; should scrollback be fully retrievable from disk on scroll-up
   (nice UX) or only via history search? Proposal: v1 search/DB; paged scrollback
   in v1.1.
4. **Pressure thresholds**: `max(512 MiB, 10 % RAM)` and 256 MiB soft total are
   starting values; confirm after baseline measurements.
5. **`oom_action` default**: `close-oldest-pane` (keeps terminal usable) vs
   `exit`. Proposal: `close-oldest-pane` with notification; `exit` opt-in.
