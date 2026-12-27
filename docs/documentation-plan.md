# Documentation plan

Status: **Living plan** · Last updated: 2026-12-26 · Owner: terminal maintainers  
Scope: all documentation in the `terminal` repository, including the specification
set for the next implementation slices (multi-pane, history index, layouts/profiles,
memory budget).

Related: [README](../README.md) · [CONTRIBUTING](../CONTRIBUTING.md) ·
[Architecture](architecture.md) · [Protocol coverage](protocol-coverage.md)

---

## 1. Purpose and principles

1. **Spec before code for user-visible or stateful features.** Panes, history,
   saved layouts and memory limits have schema/ordering semantics that must be
   written down before implementation.
2. **One source of truth per fact.** Sequence support lives in
   `docs/protocol-coverage.md`; pipeline and license policy in
   `docs/architecture.md`; order/retention in `docs/spec-history-index.md`;
   budgets in `docs/spec-memory-budget.md`. Other docs link instead of copying.
3. **Traceable requirements.** Each spec uses stable requirement IDs
   (`MP-n`, `HIST-n`, `LAY-n`, `MEM-n`) that tests and PR descriptions cite.
4. **0BSD docs.** Markdown files under `docs/*.md` are covered by the `REUSE.toml`
   aggregate (license `0BSD`); docs must not embed GPL/AGPL/BUSL
   code or copied prose.
5. **Docs travel with code.** A PR that changes parser behaviour, persisted data,
   memory-relevant structures or CLI/config surface updates the matching doc in
   the same change.
6. **Honest status.** Every non-trivial doc carries a status line
   (`Draft` / `Accepted` / `Implemented` / `Planned`) and a last-updated date.

---

## 2. Current documentation inventory (2026-12-26)

*(Task 54 status: inventory refreshed — all P0/P1/P2 documents below are now
delivered: `cli-reference.md`, `config-reference.md`, `storage-format.md`,
`testing-and-benchmarks.md`, `security-privacy.md`, `accessibility.md`,
`release-and-packaging.md`, `decisions/ADR-0001..0003`, and
`user-guide/{keybindings,layouts,history-search,recipes}.md`; the four specs
carry **Implemented** status lines; the superseded 38-task list
`docs/task-list-2026-12-26.md` keeps its superseded note pointing at the r2
list; requirement IDs `MP-*`/`HIST-*`/`LAY-*`/`MEM-*` are referenced across
docs and tests; `docs/memory-lessons-from-chat-logs.md` links resolve. D1–D3
are complete; the only remaining backlog items are the future session-server
and agent-surface specs.)*

*(Task 53 status: `docs/user-guide/{keybindings,layouts,history-search,recipes}.md`
completed with platform defaults/differences, multipane/tabset examples with
and without starting locations, Save Layout flow, history picker ordering,
scrollback/selection/zoom-reflow notes and dev-workspace/logs/project-tabs
recipes; every `terminal ...` example executed headlessly by
`scripts/verify-user-guide.sh`; TOML examples parsed by
`apps/terminal/tests/user_guide.rs`; docs index/README links verified.)*

*(Task 52 status: ADR-0001 reviewed and set to Accepted with requirement/test
traceability + sign-off; ADR-0002 (history storage/ordering/dedup/FTS) and
ADR-0003 (memory budgets/pressure policy/launcher) written and Accepted with
context, decision, consequences, alternatives, measured baselines, traceability
tables and sign-off; linked from `docs/architecture.md` and the specs; verified
by `apps/terminal/tests/adr_docs.rs`.)*

*(Task 51 status: `docs/release-and-packaging.md` written (release-only gate,
dependency/license checklist, SBOM generation `scripts/generate-sbom.sh` ->
`docs/sbom.json` (416 packages), macOS bundle/signing/notarization flow, Linux
install/desktop entry, rollback/uninstall and config/history reset table,
release checklist); README install/status link and docs index link added; Linux
installer verified in a disposable prefix; tests in
`apps/terminal/tests/release_docs.rs`.)*

*(Task 50 status: `apps/terminal/src/a11y.rs` accessibility model (AT names/
roles for tabs/panes/focus/selection/history/status, WCAG contrast helpers,
dark/light/high-contrast theme palettes, keyboard-only action map) and
`docs/accessibility.md` (keyboard-only flows, AT exposure table, themes/
contrast, manual VoiceOver/AT-SPI2 checklist deferred to a workstation, known
limits); tests in `apps/terminal/tests/accessibility.rs`; keyboard select-all
(`Ctrl+Shift+A`) added.)*

*(Task 49 status: `docs/testing-and-benchmarks.md` completed with the
environment-variable table, suite map, baselines/thresholds table with
pinned-runner policy, CI jobs, failure reproduction/rollback evidence and the
MEM-12 ship LTO note; verified by `apps/terminal/tests/testing_docs.rs`, which
checks every referenced test file/script/env var/gate command and CI
workflow match the workspace and threshold constants.)*

*(Task 48 status: `docs/security-privacy.md` completed with threat model and
out-of-scope boundaries (socket/control-plane future, sibling processes,
physical access, best-effort redaction), a data/actions table, the OSC 8/52/
titles/launcher/log-hygiene/history sections and a review checklist mapped to
tests; linked from the history, memory and multipane specs and the docs
index.)*

*(Task 47 status: `docs/storage-format.md` completed as the single source of
truth for on-disk layout with backup/export/restore, reset/clear and migration
procedures, and a live-DB verification test
`crates/terminal-history/tests/storage_format.rs` checking every documented
schema object/PRAGMA/trigger against `sqlite_master`, executing the
checkpoint → clear → fresh-reopen procedure and FTS trigger integrity; linked
from `docs/README.md`, `docs/security-privacy.md` and
`docs/spec-history-index.md`.)*

*(Task 46 status: `docs/config-reference.md` completed with verified example
blocks (multipane with command/profile/hold/active_pane/window, tabset with
and without starting locations, `terminal.toml` profile example), a per-OS
config/data path and mode table, and a validation-error shape table;
`crates/terminal-config/tests/config_reference.rs` parses every TOML block
from the document, checks every documented profile key/default and layout key,
and matches the documented error messages against the parser.)*

*(Task 45 status: `docs/cli-reference.md` written and verified against the
release binary via `scripts/verify-cli-docs.sh` and
`apps/terminal/tests/cli_reference.rs`; `docs/README.md` links the reference
and guide set; `README.md` usage points at the CLI reference; maintenance
triggers below include any new CLI flag, `--help` text change or exit code —
update `docs/cli-reference.md`, `scripts/verify-cli-docs.sh` and the
`cli_reference` test together. Other delivered reference docs in the same
pass: `config-reference.md`, `storage-format.md`, `security-privacy.md`,
`testing-and-benchmarks.md`, `docs/user-guide/{layouts,keybindings,history-search,recipes}.md`.)*

| Document | Audience | Purpose | Status | Gaps / next update |
| --- | --- | --- | --- | --- |
| [README.md](../README.md) | users, contributors | overview, install, usage, env | Current | add links to specs/user guide when panes/layouts/history ship; document new CLI flags and config file |
| [CONTRIBUTING.md](../CONTRIBUTING.md) | contributors | DCO, SPDX, checks, license rules | Current | add doc-update checklist and requirement-ID convention |
| [docs/architecture.md](architecture.md) | contributors | core/UI split, PTY/render pipeline, license policy, roadmap | Current (v0.1 slice) | update pipeline for multi-pane/history/index threads; link new specs |
| [docs/protocol-coverage.md](protocol-coverage.md) | contributors, testers | VT/ESC/CSI/SGR matrix | Current | update on every parser change (conformance tests already enforce) |
| [docs/documentation-plan.md](documentation-plan.md) | maintainers | this plan | Living | review at each milestone |
| [docs/spec-multipane.md](spec-multipane.md) | maintainers, implementers | pane/tab/split model, UX, lifecycle, parity matrix | Draft (accepted for next slice) | implement; split implementation notes into PRs |
| [docs/spec-history-index.md](spec-history-index.md) | maintainers, implementers | pane + global history, ordering, retention, storage | Draft | refine budgets after memory measurements |
| [docs/spec-layouts-and-profiles.md](spec-layouts-and-profiles.md) | maintainers, users | saved multi-pane layouts + single-pane tab sets, starting locations | Draft | freeze schema v1 with implementation |
| [docs/spec-memory-budget.md](spec-memory-budget.md) | maintainers, implementers | memory budgets, pressure behaviour, chat-log lessons applied | Draft | set measured baselines in CI |
| [docs/memory-lessons-from-chat-logs.md](memory-lessons-from-chat-logs.md) | maintainers, implementers | durable summary of chat-derived memory lessons | Reference snapshot | review when a new memory lesson applies |
| [docs/task-list-2026-12-26-r2.md](task-list-2026-12-26-r2.md) | maintainers, implementers | revised implementation task list after review | Current plan | keep in sync with specs; evidence on completion |
| `LICENSE`, `LICENSES/0BSD.txt`, `THIRD_PARTY_NOTICES.md`, `deny.toml`, `REUSE.toml` | everyone | license/compliance | Current | regenerate notices and SBOM per release |

---

## 3. Target document tree

```
README.md                       user entry point (install, run, docs links)
CONTRIBUTING.md                 contribution + doc update rules
docs/
  README.md                     documentation index (new)
  documentation-plan.md         this plan (new)
  architecture.md               existing; update with pane/history/memory pipeline
  protocol-coverage.md          existing; sequence matrix
  spec-multipane.md             new — pane/tab/split model and UX
  spec-history-index.md         new — per-pane/global history and ordering
  spec-layouts-and-profiles.md  new — saved layouts/tabsets/profiles/start locations
  spec-memory-budget.md         new — budgets, pressure, SQLite/index limits
  memory-lessons-from-chat-logs.md  new — durable chat-log memory rules
  task-list-2026-12-26-r2.md    revised task list (supersedes earlier list)
  spec-session-server.md        planned — persistent sessions, socket protocol
  spec-agent-surface.md         planned — OSC 9/99/777 notifications, metadata, JSON API
  cli-reference.md              planned — every flag, exit code, env var
  config-reference.md           planned — terminal.toml keys, profiles, layouts
  storage-format.md             planned — history DB schema, migrations, backup/reset
  testing-and-benchmarks.md     planned — vtebench, latency, RSS soak, CI gates
  security-privacy.md           planned — history privacy, clipboard, socket auth, crash data
  accessibility.md              planned — screen reader/AT-SPI2/VoiceOver, high contrast
  release-and-packaging.md      planned — macOS bundle/signing, Linux packages, SBOM
  decisions/                    planned — ADRs for architecture choices
    ADR-0001-pane-tree-model.md
    ADR-0002-history-storage.md
    ADR-0003-memory-pressure-policy.md
  user-guide/
    keybindings.md              planned
    layouts.md                  planned
    history-search.md           planned
    recipes.md                  planned
```

### Planned documents (backlog)

| Priority | Document | Acceptance criteria | Trigger |
| --- | --- | --- | --- |
| P0 | docs/README.md, documentation-plan.md | index links resolve; plan lists owners/triggers | now |
| P0 | spec-multipane.md | model, operations, shortcuts, invariants, tests, parity matrix | before pane code |
| P0 | spec-history-index.md | schema, ordering algorithm, retention, privacy, query examples | before history code |
| P0 | spec-layouts-and-profiles.md | TOML schema v1 with examples (multipane + single-pane tabs, with/without cwd), CLI verbs | before layout code |
| P0 | spec-memory-budget.md | numeric budgets, eviction rules, pressure modes, test gates, chat-log citations | before scrollback/history code |
| P1 | cli-reference.md | `terminal --help` and docs match (CI check optional) | when new flags land |
| P1 | config-reference.md | every config key has type/default/example/version | when config file lands |
| P1 | storage-format.md | schema + migration + reset/backup path | with history DB |
| P1 | testing-and-benchmarks.md | commands, baselines, CI jobs, thresholds | first benchmark run |
| P1 | security-privacy.md | threats, data at rest, socket perms, redaction | before history persistence |
| P1 | accessibility.md | key paths, keyboard-only, screen reader checks | before beta |
| P1 | release-and-packaging.md | step-by-step OS matrix, signing, SBOM | before release |
| P2 | decisions/ ADRs | one ADR per cross-cutting choice | as decisions are made |
| P2 | user-guide/* | screenshots/keys/examples checked against release binary | at beta |
| P2 | spec-session-server.md, spec-agent-surface.md | protocol, auth, failure modes | when roadmap picks them up |

---

## 4. Required structure for every feature spec

Each spec in `docs/spec-*.md` must contain, in order:

1. **Header**: Status, last updated, owner, related docs.
2. **Problem & non-goals** — what is explicitly out of scope.
3. **Terminology/model** — entities, IDs, hierarchy, invariants.
4. **User-visible behaviour** — operations, defaults, keyboard/mouse, error states.
5. **Data model / schema** — on-disk and in-memory; versioning/migrations.
6. **Ordering, retention or budget rules** — deterministic and testable (e.g.,
   history ranking and eviction).
7. **Failure modes** — spawn failures, corrupt DB, low memory, pressure, crash
   recovery; what the user sees.
8. **Memory & performance budget** — per-component caps and how they are measured
   (link [spec-memory-budget.md](spec-memory-budget.md)).
9. **Security & privacy** — data stored, permissions, redaction, opt-out.
10. **Test plan** — unit/integration/soak/benchmark; requirement IDs mapped to tests.
11. **Open questions** — decisions still needed; default assumption stated.

---

## 5. Writing and review standards

- **Status labels** at top of every spec:
  - `Draft` — under review, may change.
  - `Accepted` — agreed direction; implementation may be partial.
  - `Implemented` — shipped; docs checked against behaviour.
  - `Planned` — placeholder only.
- **Requirement IDs** are permanent: `MP-*` (multi-pane), `HIST-*` (history),
  `LAY-*` (layouts/profiles), `MEM-*` (memory), plus module prefixes as needed.
  Tests cite the ID in a comment or test name where practical.
- **Links**: relative links only; `docs/README.md` is the index.
- **Diagrams**: ASCII inside fenced blocks (e.g., split trees, pipelines).
- **Dates**: ISO `YYYY-MM-DD` (UTC).
- **No secrets or personal data** in examples; use `/home/user/...` or `~/...`.
- **License**: new `docs/*.md` files are covered by `REUSE.toml` aggregate
  (`0BSD`); do not copy text or code from GPL/AGPL/BUSL projects.

---

## 6. Documentation lifecycle and maintenance triggers

| Change in code | Documents that must be updated in the same PR |
| --- | --- |
| New/changed CSI/ESC/OSC/SGR support | `docs/protocol-coverage.md` + conformance test |
| Pane/tab/split operation or keybinding | `docs/spec-multipane.md`, `docs/user-guide/keybindings.md`, README usage |
| History schema/ordering/retention query | `docs/spec-history-index.md`, `docs/storage-format.md` |
| Saved layout/profile schema or CLI flag | `docs/spec-layouts-and-profiles.md`, `docs/cli-reference.md`, `docs/config-reference.md` |
| New cache, thread, buffer, queue or persisted index | `docs/spec-memory-budget.md` (budget + test) |
| New dependency or license | `THIRD_PARTY_NOTICES.md`, `deny.toml`, `docs/architecture.md` policy, SBOM |
| Installer/packaging change | `README.md`, `scripts/*`, `docs/release-and-packaging.md` |
| Release | `CHANGELOG`/release notes (when added), docs status lines, benchmark table |

**Review gates**
- Every PR touching an area above links the doc diff or states explicitly why no
  doc change is needed.
- `scripts/check-docs.sh` and the `apps/terminal/tests/docs_links.rs`
  integration test provide the relative Markdown link check; the Rust test runs
  in the existing `cargo test --release --workspace` CI job (no workflow-file
  edit required). At each milestone also review status lines, verify requirement
  IDs in tests, and verify README/CLI commands against the built binary.

---

## 7. Rollout plan for the specs written now

| Milestone | Docs delivered | Code slice unblocked |
| --- | --- | --- |
| **D0 (today)** | docs/README.md, documentation-plan.md, spec-multipane.md, spec-history-index.md, spec-layouts-and-profiles.md, spec-memory-budget.md; link from architecture/README | review + implementation task list for panes, history, layouts, memory guards |
| **D1 (done)** | cli-reference.md, config-reference.md, storage-format.md, testing-and-benchmarks.md | first multi-pane + config + history persistence |
| **D2 (done)** | security-privacy.md, accessibility.md, release-and-packaging.md, ADRs | beta hardening, packaging |
| **D3 (done)** | user-guide/* (keybindings, layouts, history search, recipes) | public release |

**Definition of done for D0 (all D0–D3 now delivered):** all links resolve; specs carry requirement IDs and
explicit defaults for open choices; every memory rule cites the chat-log lesson
it comes from; architecture roadmap points to the new specs.

---

## 8. Open documentation decisions

1. **User-guide format**: keep Markdown in `docs/user-guide/` or generate a small
   static site? Default for now: Markdown only, no generated site.
2. **Changelog**: add `CHANGELOG.md` at first tagged release; until then release
   notes live in GitHub releases.
3. **Doc CI**: relative-link check is implemented in `scripts/check-docs.sh`
   and the `docs_links` test in the CI `cargo test` job; extend it to compare
   `--help` against `cli-reference.md` once the CLI stabilises.
4. **Screenshots**: add only after the native shells stabilise; store under
   `docs/assets/` and list in `REUSE.toml`.
