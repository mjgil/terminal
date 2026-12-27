// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Pane swap and tab reorder tests (task 18): swap preserves pane state/PTY/
//! history and updates focus/rects; tab reorder changes active/order;
//! invariants hold after swaps; move-to-new-tab is declared v1.1.

use terminal::arrange::{
    move_pane_to_new_tab_note, move_pane_to_new_tab_supported, move_tab, reorder, swap_panes,
};
use terminal::pane_tree::{layout, IdGen, SplitAxis, TabTree};

fn three_pane_tree() -> (
    TabTree,
    terminal::pane_tree::PaneId,
    terminal::pane_tree::PaneId,
    terminal::pane_tree::PaneId,
) {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let c = ids.next_pane();
    let mut tree = TabTree::new(a);
    tree.split_focused(SplitAxis::Horizontal, b);
    tree.focus(a);
    tree.split_focused(SplitAxis::Vertical, c);
    (tree, a, b, c)
}

#[test]
fn swap_exchanges_positions_and_leaves_pane_ids_in_place() {
    let (mut tree, a, b, c) = three_pane_tree();
    let before = tree.panes();
    assert_eq!(before, vec![a, c, b]);
    let result = layout(&tree.root, 100, 40);
    let rect_of = |rects: &[terminal::pane_tree::PaneRect], pane| {
        *rects.iter().find(|r| r.pane == pane).unwrap()
    };
    let a_before = rect_of(&result.rects, a);
    let b_before = rect_of(&result.rects, b);
    assert_ne!(a_before.x, b_before.x);
    assert!(swap_panes(&mut tree, a, b));
    let after = tree.panes();
    // Same set of panes, positions swapped: a now sits where b was and vice versa.
    assert_eq!(after, vec![b, c, a]);
    assert_eq!(after.len(), 3);
    assert!(tree.validate().is_ok());
    let result = layout(&tree.root, 100, 40);
    let a_after = rect_of(&result.rects, a);
    let b_after = rect_of(&result.rects, b);
    assert_eq!((a_after.x, a_after.y), (b_before.x, b_before.y));
    assert_eq!((b_after.x, b_after.y), (a_before.x, a_before.y));
    // Focus remains a valid leaf (MP-4).
    assert!(tree.panes().contains(&tree.focused));
}

#[test]
fn swap_with_unknown_or_same_pane_is_rejected() {
    let (mut tree, a, _b, _c) = three_pane_tree();
    let before = tree.clone();
    assert!(!swap_panes(&mut tree, a, a));
    assert!(!swap_panes(&mut tree, a, terminal::pane_tree::PaneId(999)));
    assert_eq!(tree, before);
}

#[test]
fn swap_twice_restores_the_original_order() {
    let (mut tree, a, b, _c) = three_pane_tree();
    let before = tree.panes();
    assert!(swap_panes(&mut tree, a, b));
    assert!(swap_panes(&mut tree, a, b));
    assert_eq!(tree.panes(), before);
    assert!(tree.validate().is_ok());
}

#[test]
fn tab_move_left_right_and_reorder_change_order_and_active_index() {
    let mut order = vec![0usize, 1, 2, 3];
    // Move the tab at index 2 left: [0,2,1,3], new index 1.
    let new_index = move_tab(&mut order, 2, true);
    assert_eq!(new_index, 1);
    assert_eq!(order, vec![0, 2, 1, 3]);
    // Move it right again: back to start.
    let new_index = move_tab(&mut order, 1, false);
    assert_eq!(new_index, 2);
    assert_eq!(order, vec![0, 1, 2, 3]);
    // Edges do not wrap.
    assert_eq!(move_tab(&mut order, 0, true), 0);
    assert_eq!(order, vec![0, 1, 2, 3]);
    assert_eq!(move_tab(&mut order, 3, false), 3);
    // Drag reorder: move item at 0 to 2.
    let mut tabs = vec!["a", "b", "c", "d"];
    reorder(&mut tabs, 0, 2);
    assert_eq!(tabs, vec!["b", "c", "a", "d"]);
    reorder(&mut tabs, 9, 1);
    assert_eq!(tabs, vec!["b", "c", "a", "d"]);
}

#[test]
fn move_pane_to_new_tab_is_declared_v1_1() {
    assert!(!move_pane_to_new_tab_supported());
    assert!(move_pane_to_new_tab_note().contains("v1.1"));
}
