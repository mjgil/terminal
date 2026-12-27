# Documentation index

`terminal` is a 0BSD cross-platform terminal emulator for macOS and Linux.

## Core documents

- [README](../README.md) — project overview, install, usage, environment.
- [CONTRIBUTING](../CONTRIBUTING.md) — DCO sign-off, SPDX headers, checks, license rules.
- [Architecture](architecture.md) — current core/UI split, PTY/render pipeline, license policy, roadmap.
- [Protocol coverage](protocol-coverage.md) — VT/ESC/CSI/SGR matrix and what is still ignored or planned.
- [Documentation plan](documentation-plan.md) — the full documentation map, standards, ownership and rollout.

## Specifications (current slices)

- [Multi-pane model](spec-multipane.md) — iTerm/Terminator-style tabs, splits, focus, resize and lifecycle.
- [History index](spec-history-index.md) — per-pane and global history, ordering (current session panes first, then most recent overall), retention.
- [Layouts and profiles](spec-layouts-and-profiles.md) — saved multi-pane layouts and single-pane tabbed configurations, with/without starting locations.
- [Memory budget](spec-memory-budget.md) — bounded memory, low-memory survival, eviction, SQLite/index limits, chat-log lessons applied.
- [Memory lessons from chat logs](memory-lessons-from-chat-logs.md) — durable summary of the chat-derived memory rules applied.
- [Task list (2026-12-26 revision 2)](task-list-2026-12-26-r2.md) — updated implementation breakdown (supersedes the initial 38-task list).

## Reference and guides

- [CLI reference](cli-reference.md) — every flag, exit code, environment variable, conflicts and examples (verified against the release binary, task 45).
- [Config reference](config-reference.md) — `layouts.toml` and `terminal.toml` fields, verified examples, per-OS paths, save options, starting-location semantics, validation error shapes.
- [Storage format](storage-format.md) — history SQLite schema/version/pragmas/FTS triggers/WAL/coalescing, FK prune order and retention, reset/clear, corrupt recovery, backup/export, file modes and per-OS paths, layouts.toml/terminal.toml formats (verified against a live DB by `tests/storage_format.rs`).
- [Release and packaging](release-and-packaging.md) — release-only gate, dependency/license checklist, SBOM/notices, macOS bundle/signing/notarization, Linux install/desktop entry, rollback/uninstall and config/history reset, release checklist.
- [Accessibility](accessibility.md) — keyboard-only flows, AT-SPI2/VoiceOver names/roles, themes/high contrast, manual checklist, known limits.
- [Security and privacy](security-privacy.md) — threat model, local-only history, default-off output capture, file modes, redaction, clear/export, OSC 52/OSC 8 policy, `--memory-max` isolation, log hygiene, socket/control-plane future boundaries, review checklist.
- [Testing and benchmarks](testing-and-benchmarks.md) — standard gate, suite map, soak/cycle commands, environment variables, baselines/thresholds, CI jobs, seed-control procedure, MEM-12 ship LTO note, failure reproduction/rollback evidence, search/render/memory baselines, daily-driver checklist (verified by `tests/testing_docs.rs`).
- User guide: [layouts](user-guide/layouts.md), [keybindings](user-guide/keybindings.md), [history search](user-guide/history-search.md), [recipes](user-guide/recipes.md) (examples verified against the release binary by `scripts/verify-user-guide.sh`).
- ADRs: [ADR-0001 pane tree model](decisions/ADR-0001-pane-tree-model.md), [ADR-0002 history storage](decisions/ADR-0002-history-storage.md), [ADR-0003 memory pressure policy](decisions/ADR-0003-memory-pressure-policy.md).

## Planned documents

See [documentation-plan.md](documentation-plan.md#planned-documents) for the backlog:
CLI reference, config reference, session server, agent surface, testing/benchmarks,
security/privacy, accessibility, release/packaging, ADRs and users' guide.

## License and compliance

- [LICENSE](../LICENSE) and `LICENSES/0BSD.txt` — 0BSD for all original code.
- [THIRD_PARTY_NOTICES](../THIRD_PARTY_NOTICES.md) — dependency licenses.
- `deny.toml` — cargo-deny allow-list; `REUSE.toml` — REUSE metadata.
