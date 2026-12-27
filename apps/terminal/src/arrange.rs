// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Pane swap and tab reorder (task 18, §3.5 of `docs/spec-multipane.md`):
//! swap two leaves in the tree (pane state, history and PTY stay with the
//! pane id; only rects change), reorder tabs by drag or keyboard
//! move-left/right, and keep MP-1/MP-2/MP-4 invariants. Moving a pane to a
//! new tab/window is declared v1.1 with no misleading v1 action.

use crate::pane_tree::{Node, PaneId, TabTree};

/// Swap the positions of two leaves in a tab tree. The pane ids (and thus
/// their terminals, sessions and history streams) are unchanged; only their
/// placement in the tree changes. Returns true when both panes were found.
pub fn swap_panes(tree: &mut TabTree, a: PaneId, b: PaneId) -> bool {
    if a == b || !tree.root.contains(a) || !tree.root.contains(b) {
        return false;
    }
    swap_in_node(&mut tree.root, a, b);
    true
}

fn swap_in_node(node: &mut Node, a: PaneId, b: PaneId) {
    match node {
        Node::Leaf { pane } => {
            if *pane == a {
                *pane = b;
            } else if *pane == b {
                *pane = a;
            }
        }
        Node::Split { first, second, .. } => {
            swap_in_node(first, a, b);
            swap_in_node(second, a, b);
        }
    }
}

/// Move a tab one position left or right; returns the new index of the moved
/// tab (unchanged when already at the edge).
pub fn move_tab(order: &mut [usize], active_index: usize, left: bool) -> usize {
    let len = order.len();
    if len <= 1 || active_index >= len {
        return active_index;
    }
    if left {
        if active_index > 0 {
            order.swap(active_index, active_index - 1);
            active_index - 1
        } else {
            0
        }
    } else if active_index + 1 < len {
        order.swap(active_index, active_index + 1);
        active_index + 1
    } else {
        len - 1
    }
}

/// Reorder a list of tab items by moving the item at `from` to `to`.
pub fn reorder<T>(items: &mut Vec<T>, from: usize, to: usize) {
    if from >= items.len() || to >= items.len() || from == to {
        return;
    }
    let item = items.remove(from);
    items.insert(to, item);
}

/// Whether "move pane to new tab/window" is available in v1 (declared v1.1).
pub fn move_pane_to_new_tab_supported() -> bool {
    false
}

/// An explicit action description for the v1.1 move-pane feature, used so
/// the v1 menu does not offer a misleading enabled action.
pub fn move_pane_to_new_tab_note() -> &'static str {
    "moving a pane to a new tab/window is planned for v1.1"
}
