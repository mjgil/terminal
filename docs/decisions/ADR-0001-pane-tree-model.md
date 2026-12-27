# ADR-0001: Pane tree model, split axis mapping and minimum-size layout

Status: **Accepted** (reviewed and finalized in task 52) · Last updated: 2026-12-26  
Related: [multipane spec](../spec-multipane.md) (MP-1, MP-3, MP-4, MP-5) ·
[architecture](../architecture.md)

## Context

Multi-pane tabs need a tree model with stable pane identifiers, a deterministic
minimum-size-aware layout pass that survives shrinking windows, and a clear
mapping between split commands and layout axis. The layout must never panic or
oscillate on tiny containers and must keep structural rects ≥1×1.

## Decision

- `PaneId(u64)` and `SessionId(u64)` are opaque newtypes allocated by a
  monotonic `IdGen`; a closed pane retires its id and the id is never reused in
  the process (MP-1).
- The tree is binary: `Node::Leaf { pane }` or
  `Node::Split { axis, ratio, first, second }` with `ratio ∈ (0,1)` clamped to
  `0.05..=0.95`. Every tab has exactly one root (MP-3).
- `SplitAxis::{Horizontal, Vertical}`: `SplitAction::Right` maps to
  `Horizontal` (side-by-side), `SplitAction::Down` maps to `Vertical`
  (stacked). The TOML spelling is `"horizontal"`/`"vertical"`
  (`as_str`/`from_str`).
- Layout is a pure deterministic function `layout(node, cols, rows)`. Each
  split computes child minimums (`MIN_PANE_COLS = 20`, `MIN_PANE_ROWS = 3`;
  sums for splits on the same axis, max across the other axis) and calls
  `allocate_extent(total, ratio, min_a, min_b)`: ratio applied first, then the
  deficit is taken from the sibling's excess; if `total < min_a + min_b` both
  children keep ≥1 cell and leaves are flagged `too_small` (the app shows the
  "pane too small" hint and clips). Children partition the container exactly
  when the container can hold the minimums; the vertical second child's origin
  is clamped inside the container.
- Splits preserve the existing pane (the leaf stays `first`, the new pane is
  `second`) and focus moves to the new pane. Closing a pane collapses its
  parent to the sibling; closing the last pane closes the tab; closing the
  focused pane moves focus to its nearest sibling/ancestor leaf (MP-4).
- Implementation: `apps/terminal/src/pane_tree.rs`; tests
  `apps/terminal/tests/pane_tree.rs`.

## Consequences

- Layout is reproducible and testable with randomized trees/shrinking
  containers.
- Pixel-to-cell conversion and `Terminal::resize`/`Session::resize`
  propagation per leaf (MP-5) are applied by the renderer using these rects.
- Reflow on resize is not part of the v1 tree model.

## Alternatives considered

- N-ary splits per node (simpler resizing) — deferred; binary splits with
  ratios match the layout schema and keep collapse trivial.
- Storing absolute pixel sizes per leaf — rejected: breaks on window resize
  and complicates layouts.toml.

## Requirement and test traceability

| Requirement | Implementation | Tests |
| --- | --- | --- |
| MP-1 (stable ids, no reuse) | `apps/terminal/src/pane_tree.rs` `PaneId`/`IdGen` | `apps/terminal/tests/pane_tree.rs` (`ids_are_monotonic_and_never_reused`) |
| MP-3 (binary tree, min-size layout, deterministic shrinking) | `Node`, `allocate_extent`, `layout`, `MIN_PANE_COLS=20`, `MIN_PANE_ROWS=3` | `pane_tree.rs` (`allocate_extent_*`, `layout_*`, `randomized_trees_shrinking_containers_are_deterministic_and_valid`) |
| MP-4 (focus rules) | `TabTree::split_focused`/`focus`/`close`/`nearest_sibling` | `pane_tree.rs` (`closing_focused_pane_moves_focus_to_nearest_sibling`, `closing_the_last_pane_closes_the_tab`) |
| MP-5 (grid size from rect) | `pane_render.rs::CellMetrics::grid_size` | `apps/terminal/tests/pane_render.rs` (`cell_placement_follows_metrics_and_grid_size_matches_rect`) |
| Split axis mapping / TOML spelling | `SplitAxis::{from_action, as_str, parse}` | `pane_tree.rs` (`split_axis_maps_actions_and_round_trips_toml_spelling`) |

## Review sign-off (task 52)

Reviewed against the implemented interfaces and tests above on 2026-12-26:
interfaces match the decision (binary splits, clamped ratios, deficit/excess
redistribution, clamp-only curves, `too_small` flags, no id reuse), the
rendered layout/zoom/min-size work in tasks 10/16 uses these interfaces, and
the relative links resolve via `bash scripts/check-docs.sh`. No open
contradictions with the measured baselines in `docs/testing-and-benchmarks.md`.
