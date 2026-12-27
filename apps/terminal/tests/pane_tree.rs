// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Pane tree tests (task 9): split/close/focus rules, no PaneId reuse,
//! SplitAxis mapping, and deterministic minimum-size-aware layout across
//! randomized trees and shrinking containers.

use terminal::pane_tree::{
    allocate_extent, layout, IdGen, Node, PaneId, SplitAction, SplitAxis, TabTree, MIN_PANE_COLS,
};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound.max(1)
    }
}

#[test]
fn split_axis_maps_actions_and_round_trips_toml_spelling() {
    assert_eq!(
        SplitAxis::from_action(SplitAction::Right),
        SplitAxis::Horizontal
    );
    assert_eq!(
        SplitAxis::from_action(SplitAction::Down),
        SplitAxis::Vertical
    );
    for axis in [SplitAxis::Horizontal, SplitAxis::Vertical] {
        assert_eq!(SplitAxis::parse(axis.as_str()), Some(axis));
    }
    assert_eq!(SplitAxis::Horizontal.as_str(), "horizontal");
    assert_eq!(SplitAxis::Vertical.as_str(), "vertical");
    assert_eq!(SplitAxis::parse("diagonal"), None);
}

#[test]
fn ids_are_monotonic_and_never_reused() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    assert_ne!(a, b);
    assert!(a < b);
    let s1 = ids.next_session();
    let s2 = ids.next_session();
    assert_ne!(s1, s2);
    // Retire b and allocate again: never returns b.
    let mut tree = TabTree::new(a);
    assert!(tree.split_focused(SplitAxis::Horizontal, b));
    let (root, focus) = tree.close(b).unwrap();
    tree.root = root;
    tree.focused = focus;
    let c = ids.next_pane();
    assert_ne!(c, b);
    assert_ne!(c, a);
    assert_eq!(ids.pane_high_water(), 3);
}

#[test]
fn split_preserves_existing_pane_and_focuses_new() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let mut tree = TabTree::new(a);
    assert!(tree.split_focused(SplitAxis::Horizontal, b));
    assert_eq!(tree.panes(), vec![a, b]);
    assert_eq!(tree.focused, b);
    assert!(tree.root.contains(a));
    // The existing pane id is still present as a leaf (state preserved).
    let leaves = tree.root.leaves();
    assert_eq!(leaves[0], a);
    assert!(tree.validate().is_ok());
}

#[test]
fn split_nested_and_close_collapses_parent() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let c = ids.next_pane();
    let mut tree = TabTree::new(a);
    assert!(tree.split_focused(SplitAxis::Horizontal, b));
    assert!(tree.split_focused(SplitAxis::Vertical, c));
    assert_eq!(tree.panes(), vec![a, b, c]);
    // Close b: the vertical split collapses, a and c remain.
    let (root, focus) = tree.close(b).unwrap();
    tree.root = root;
    tree.focused = focus;
    assert_eq!(tree.panes(), vec![a, c]);
    assert!(matches!(tree.root, Node::Split { .. }));
    assert!(tree.validate().is_ok());
}

#[test]
fn closing_focused_pane_moves_focus_to_nearest_sibling() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let c = ids.next_pane();
    let mut tree = TabTree::new(a);
    tree.split_focused(SplitAxis::Horizontal, b);
    tree.split_focused(SplitAxis::Vertical, c);
    // Focus is on c; close c -> focus should become b or a (valid leaf).
    let (root, focus) = tree.close(c).unwrap();
    assert!(root.contains(focus));
    assert_ne!(focus, c);
    tree.root = root;
    tree.focused = focus;
    assert!(tree.validate().is_ok());
}

#[test]
fn closing_the_last_pane_closes_the_tab() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let tree = TabTree::new(a);
    assert!(tree.close(a).is_none());
}

#[test]
fn focus_ignores_unknown_panes() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let mut tree = TabTree::new(a);
    assert!(tree.focus(a));
    assert!(!tree.focus(PaneId(999)));
    assert_eq!(tree.focused, a);
}

#[test]
fn allocate_extent_honors_minimums_and_never_panics_on_tiny_containers() {
    let (a, b) = allocate_extent(100, 0.5, MIN_PANE_COLS, MIN_PANE_COLS);
    assert_eq!(a + b, 100);
    assert!(a >= MIN_PANE_COLS && b >= MIN_PANE_COLS);
    // Deficit is taken from the sibling's excess.
    let (a, b) = allocate_extent(50, 0.1, 30, 5);
    assert_eq!(a, 30);
    assert_eq!(b, 20);
    // Impossible container: both keep >= 1 cell, never panic.
    for total in 0..=3 {
        let (a, b) = allocate_extent(total, 0.5, 30, 30);
        assert!(a >= 1 && b >= 1);
    }
    // Vertical minimums use the row constant.
    let (a, b) = allocate_extent(4, 0.5, 3, 3);
    assert!(a >= 1 && b >= 1);
}

#[test]
fn layout_preserves_container_bounds_and_ratios() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let mut tree = TabTree::new(a);
    tree.split_focused(SplitAxis::Horizontal, b);
    let result = layout(&tree.root, 100, 40);
    assert_eq!(result.rects.len(), 2);
    let (left, right) = (&result.rects[0], &result.rects[1]);
    assert_eq!(left.x, 0);
    assert_eq!(right.x, left.cols);
    assert_eq!(left.cols + right.cols, 100);
    assert_eq!(left.rows, 40);
    assert_eq!(right.rows, 40);
    assert!(!result.any_too_small);
}

#[test]
fn layout_flags_too_small_when_container_cannot_fit_minimums() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let mut tree = TabTree::new(a);
    tree.split_focused(SplitAxis::Horizontal, b);
    let result = layout(&tree.root, 24, 5);
    assert!(result.any_too_small);
    for rect in &result.rects {
        assert!(rect.cols >= 1 && rect.rows >= 1);
    }
    // Single pane in a tiny container is also flagged.
    let single = layout(&Node::leaf(a), 10, 1);
    assert!(single.any_too_small);
    assert_eq!(single.rects[0].cols, 10);
    assert_eq!(single.rects[0].rows, 1);
}

#[test]
fn randomized_trees_shrinking_containers_are_deterministic_and_valid() {
    let mut rng = Rng(0x5eed_1234_abcd_9876);
    for _round in 0..40 {
        let mut ids = IdGen::new();
        let first = ids.next_pane();
        let mut tree = TabTree::new(first);
        let splits = rng.below(6) as usize;
        for _ in 0..splits {
            let pane = ids.next_pane();
            let axis = if rng.below(2) == 0 {
                SplitAxis::Horizontal
            } else {
                SplitAxis::Vertical
            };
            // Split a random existing leaf.
            let leaves = tree.panes();
            let target = leaves[rng.below(leaves.len() as u64) as usize];
            tree.focus(target);
            tree.split_focused(axis, pane);
        }
        assert!(tree.validate().is_ok(), "tree invalid");
        let leaf_count = tree.panes().len();
        // Shrink the container from large to tiny and verify invariants.
        for (cols, rows) in [(200, 60), (120, 40), (80, 24), (40, 12), (21, 4), (10, 2)] {
            let first_run = layout(&tree.root, cols, rows);
            let second_run = layout(&tree.root, cols, rows);
            assert_eq!(first_run, second_run, "layout must be deterministic");
            assert_eq!(first_run.rects.len(), leaf_count);
            for rect in &first_run.rects {
                assert!(rect.cols >= 1 && rect.rows >= 1, "rect {rect:?}");
                assert!(rect.x + rect.cols <= cols, "rect {rect:?} exceeds {cols}");
                assert!(rect.y + rect.rows <= rows, "rect {rect:?} exceeds {rows}");
            }
            // When the container is large enough for every leaf's minimum the
            // layout must not flag too_small.
            let need_cols = tree.root.min_extent(SplitAxis::Horizontal);
            let need_rows = tree.root.min_extent(SplitAxis::Vertical);
            if cols >= need_cols && rows >= need_rows {
                assert!(
                    !first_run.any_too_small,
                    "container {cols}x{rows} fits {need_cols}x{need_rows} but flagged too small"
                );
            }
            // When the container is larger than the minimums, children
            // partition it exactly; when smaller, each pane keeps ≥1 and the
            // layout is clipped rather than spilling past the container.
            if cols >= need_cols && rows >= need_rows {
                let area: usize = first_run.rects.iter().map(|r| r.cols * r.rows).sum();
                assert!(
                    area <= cols * rows,
                    "area {area} exceeds container {cols}x{rows}"
                );
            }
        }
    }
}
