# Memory lessons from chat logs (applied to `terminal`)

Status: **Reference snapshot** · Last updated: 2026-12-26  
Related: [Memory budget](spec-memory-budget.md) · [Architecture](architecture.md) ·
[Documentation plan](documentation-plan.md)

This file is the durable, in-repository summary of the reviewed chat-derived
memory lessons that shaped [spec-memory-budget.md](spec-memory-budget.md). The
original lesson records came from prior programming chats in the workspace and
are summarized here so future maintainers do not depend on an ephemeral local
path. Each entry keeps the lesson topic ID for traceability; these are reported
observations from prior work, not independently re-measured benchmarks for
`terminal`.

| Topic ID | Lesson | Rule adopted in `terminal` |
| --- | --- | --- |
| `q-tui-rss` | A TUI crashed with peak RSS 15 MB versus an 8 MB baseline; compare peak RSS with baseline when regressions appear. | Track RSS baselines and regressions with recorded workload/build context (MEM-10, §6.2). |
| `q-tui-memory` | TUI peak memory was mostly thread stacks and debug runtime overhead, not entry data; measure ReleaseFast separately and avoid unnecessary path retention. | Measure release builds; account all thread stacks; separate runtime overhead from model/data budgets (MEM-4, B1/B9). |
| `q-rss-heap` | Heap peak and RSS are different metrics; reproduce/profiling mode changes the result. | Report heap peak and RSS separately and record build/profile mode (MEM-10, §6.1). |
| `q-bound-desktop-session-cache-by-estimated-bytes` | A desktop app retained multiple full session copies in an unbounded cache; use total estimated-byte budget, admission limit for oversized entries, LRU eviction of inactive entries, on-demand loading. | Advisory caches have byte budgets, admission limits, and LRU; active content stays available (MEM-7, B8). |
| `q-isolate-workspace-memory-indexing-in-helper-subprocess` | glibc arenas retained GiBs in the UI process while indexing/backfill ran there; move indexing/backfill behind a helper subprocess and check byte budget before cloning into cache. | Isolate history backfill/rebuild if measurements show spikes; check budget before clones (MEM-7/8, B5). |
| `q-use-a-freeing-heap-allocator-for-runtime-state` | Process-lifetime arena prevented runtime `free()` during scans/navigation; use a real freeing heap allocator for mutable app state and retained-byte counters. | No process-lifetime arena for runtime-mutable state; freeing allocator + per-component counters (MEM-6/10). |
| `q-account-for-retained-caches-in-lifecycle-memory-traces` | Lifecycle traces that only count document bytes hide layout/display/scene/image/font caches; prune cache entries with nodes and expose cache buckets. | Every retained cache class has a counter bucket; pruning zeroes it (MEM-10/11). |
| `q-bound-live-registries-with-admission-instead-of-eviction` | Evicting an entry that controls live ownership loses active work; separate reconstructable caches (expire/evict) from active registries (reserve at admission, explicit full outcome, release on lifecycle end). | Never evict active panes/PTYs/sessions; admission-control live registries with explicit refusal (MEM-7, B12). |
| `q-budget-thread-stack-reservations-in-parallel-worker-pools` | Eagerly spawned worker threads each reserved large stacks; peak memory scaled with worker count. | Budget stacks for every thread (main/UI, GPU driver, writer, readers, poller) and prefer small stacks/shared poller (B9, MEM-4). |
| `q-checkpoint-sqlite-wal-and-disable-mmap-for-low-rss` | Idle RSS of 873 MB came from mmap plus an uncheckpointed 424 MB WAL left after a kill; use `mmap_size=0` and startup `wal_checkpoint(TRUNCATE)`. | SQLite history uses `mmap_size=0`, bounded page cache, startup WAL truncate (B7, MEM-8). |
| `q-chunk-bulk-updates-to-keep-sqlite-wal-bounded` | A single bulk UPDATE wrote a huge WAL under a hard cap; page through bounded transactions (~10k rows), lower autocheckpoint, checkpoint between chunks. | Chunk retention deletes/updates, checkpoint between chunks (MEM-8). |
| `q-release-sqlite-memory-after-periodic-checkpoint` | Even with bounded cache/mmap, WAL growth and dirty pages kept memory high; verify pragmas, inspect WAL/checkpoint cadence, release SQLite memory after periodic checkpoints. | Verify pragmas; release cached statements/pages after checkpoints (MEM-8). |
| `q-db-page-cache` | WAL and heap bounds missed DB page-cache growth; bound SQLite page cache with cgroup ceilings in mind. | `cache_size=-8192` and cgroup-aware budgets (B7, §5). |
| `q-use-cgroup-v2-for-summed-process-tree-memory-budgets` | Per-process rlimits do not bound a process tree; use cgroup v2 transient unit with MemoryHigh below MemoryMax, SwapMax=0, TasksMax, OOMPolicy=kill, and verify effective limits. | `--memory-max` launcher design (MEM-14, §5.3). |
| `q-isolate-systemd-launcher-memory-limit-from-parent` | A launcher memory limit killed the calling shell too; run the app in a dedicated transient service kept outside the calling shell, verify interactive and redirected I/O. | Keep caller shell outside the memory unit; test both I/O modes and caller survival (§5.3). |
| `q-preserve-macos-memory-enforcement-when-address-space-limits-fail` | On macOS `RLIMIT_AS` is unavailable; replacing it with a sampled physical-memory watchdog is a different metric (overshoot, not a strict kernel address-space bound). | macOS hard cap uses sampled RSS watchdog with documented limits (§5.1/§5.3). |
| `q-bind-memory-guard-thresholds-to-available-ram-instead-of-swap` | A memory guard still watched swap after host policy switched to RAM pressure; bind thresholds/names/messages to MemAvailable/RAM. | Pressure signals use RAM availability/cgroup high, not swap (§5.1). |
| `q-diagnose-browser-startup-oom-as-virtual-reservation` | Browser startup “out of memory” was a virtual address-space reservation collision with `RLIMIT_AS`, not evidence the app needs that much resident memory. | Distinguish virtual/address-space limits from RSS in diagnostics (§6.1). |
| `q-distinguish-process-resident-memory-from-free-cache-and-virtual` | RES/RSS is per-process physical memory; VIRT includes virtual/mapped space; remainder of RAM is free + reclaimable cache. | Label metrics distinctly; never add VIRT into used physical memory (§6.1). |
| `q-distinguish-per-process-rss-peaks-from-tree-memory` | A largest-child RSS peak is not the simultaneous process-tree memory; cumulative spill bytes are not live disk use. | Document/report tree vs per-process vs cumulative metrics with sampling method (§6.1/§6.2). |
| `q-separate-mapped-rss-anonymous-memory-and-pread-latency` | Total RSS, anonymous RSS and I/O latency are separate measurements; don't infer anonymous memory from total RSS. | Separate metric reporting and profiling evidence (§6.1). |
| `q-cut-render-and-label-allocations-in-terminal-process-monitor` | A terminal process-monitor TUI cloned/sorted rows and allocated strings every frame; borrow rows, reuse index/scratch buffers, avoid per-cell allocations. | Borrow cells/rows and reuse buffers in render/refresh loops; bound glyph atlas (MEM-5). |
| `q-account-for-retained-caches-in-lifecycle-memory-traces` | Cache entries left behind for removed nodes drift from real retained memory. | Prune caches with nodes and assert counters change (MEM-10/11). |
| `q-bound-parser-fuzz-cases-against-downstream-oom` | Unbounded parser fuzz input (standalone `[`, deep quotes) triggered downstream OOM; bound nesting depth/width/Unicode/tokenizer size and keep regression cases. | Bounded parser/fuzz corpora with explicit caps (MEM-1, §6.2). |
| `q-diagnose-pre-test-sigkill-during-release-lto-as-container-oom` | A release LTO compile was SIGKILLed before tests in an 8 GiB container; check kernel/container OOM and raise only affected container limit (~14 GiB), verify limits applied. | Document build-memory separation and ≥14 GiB/serialized LTO guidance; don't confuse with runtime budgets (MEM-12). |
| `q-diagnose-macos-terminal-hangs-under-swap-pressure` | macOS Terminal hangs correlated with failed swap allocation/low swap and WindowServer pressure; keep disk space for swap growth and diagnose live process/probe state separately. | Keep disk/WAL headroom checks; document pressure diagnostics; avoid equating swap policy with RAM guard (§5, §6.1). |
| `q-cache-procfs-status-handles-between-rss-polls` | Reopening `/proc/<pid>/status` and rescanning children on every poll added high overhead; cache handles/descendants and refresh on tree change. | Low-frequency allocation-free pressure/sampling pollers with cached procfs handles (§5.1). |
| `q-attribute-massif-memory-to-app-code-vs-debug-runtime` | Debug runtime bookkeeping is mixed into Massif peaks; measure release and attribute app allocations separately. | Release-build measurement and attribution guidance in diagnostics/testing (§6). |
| `q-attribute-cargo-storage-and-test-memory-to-the-correct-phase` | Build-phase memory and test-run memory must be attributed to their own phases. | Separate build vs runtime memory documentation and CI gates (§6.2, MEM-12). |
| `q-separate-glibc-arena-retention-from-live-allocations` | glibc arena retention can keep RSS high even after frees; separate retained vs live allocation accounting. | Retained vs live counters and helper isolation where needed (MEM-7/8/10). |

If a future change adds a cache, thread, queue, persisted index or process
boundary, update both [spec-memory-budget.md](spec-memory-budget.md) and this
table when a new lesson applies.
