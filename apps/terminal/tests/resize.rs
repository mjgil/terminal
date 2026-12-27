// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Divider resize, keyboard resize, equalize and zoom tests (task 16):
//! drag/clamp with shrinking containers, equalize to 0.5, zoom/unzoom grid
//! sizes and restore, tiny-window no panic/zero grid, and PTY `stty size`
//! propagation after a resize.

use std::time::{Duration, Instant};

use eframe::egui;
use terminal::pane_tree::{layout, IdGen, Node, PaneId, SplitAxis, TabTree, MIN_PANE_COLS};
use terminal::resize::{
    dividers, effective_layout, equalize, hit_divider, keyboard_resize, ratio_from_pointer,
    set_ratio, ZoomState, KEY_STEP, MAX_RATIO, MIN_RATIO,
};
use terminal::session_manager::SessionManager;
use terminal_core::Terminal;

fn tree_two() -> (TabTree, PaneId, PaneId) {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let mut tree = TabTree::new(a);
    tree.split_focused(SplitAxis::Horizontal, b);
    (tree, a, b)
}

#[test]
fn divider_geometry_matches_layout_and_hits_within_tolerance() {
    let (tree, _a, b) = tree_two();
    let list = dividers(&tree.root, 100, 40, 8.0, 16.0);
    assert_eq!(list.len(), 1);
    let divider = list[0];
    assert_eq!(divider.id, b);
    assert_eq!(divider.axis, SplitAxis::Horizontal);
    // 50/50 split of 100 cols at 8 px/col -> divider at x = 400.
    assert!((divider.position - 400.0).abs() < 0.01);
    assert!((divider.span_start - 0.0).abs() < 0.01);
    assert!((divider.span_end - 640.0).abs() < 0.01);

    assert!(hit_divider(&list, egui::pos2(402.0, 200.0)).is_some());
    assert!(hit_divider(&list, egui::pos2(400.0, 200.0)).is_some());
    assert!(hit_divider(&list, egui::pos2(420.0, 200.0)).is_none());
    // Outside the span no hit.
    assert!(hit_divider(&list, egui::pos2(400.0, 700.0)).is_none());
}

#[test]
fn drag_updates_ratio_and_clamps_for_shrinking_containers() {
    let (tree, _a, b) = tree_two();
    let mut root = tree.root.clone();
    let list = dividers(&root, 100, 40, 8.0, 16.0);
    let divider = list[0];
    // Drag to 70% of the container (560 px of 800 px).
    let ratio = ratio_from_pointer(&divider, 0.0, egui::pos2(560.0, 100.0));
    assert!((ratio - 0.7).abs() < 0.001);
    assert!(set_ratio(&mut root, b, ratio));
    match &root {
        Node::Split { ratio, .. } => assert!((*ratio - 0.7).abs() < 0.001),
        _ => panic!("expected split"),
    }
    // Dragging past the edges clamps to MIN_RATIO/MAX_RATIO.
    let far_left = ratio_from_pointer(&divider, 0.0, egui::pos2(-500.0, 0.0));
    assert_eq!(far_left, MIN_RATIO);
    let far_right = ratio_from_pointer(&divider, 0.0, egui::pos2(5000.0, 0.0));
    assert_eq!(far_right, MAX_RATIO);
    assert!(set_ratio(&mut root, b, far_right));
    // Layout with a shrinking container keeps rects inside the container and
    // flags too_small when it cannot fit the minimums.
    for cols in [200usize, 100, 50, 30, 21, 10] {
        let result = layout(&root, cols, 20);
        assert_eq!(result.rects.len(), 2);
        for rect in &result.rects {
            assert!(rect.cols >= 1 && rect.rows >= 1);
            assert!(rect.x + rect.cols <= cols, "rect {rect:?} in {cols}");
        }
        if cols >= MIN_PANE_COLS * 2 {
            assert!(!result.any_too_small);
            for rect in &result.rects {
                assert!(
                    rect.cols >= MIN_PANE_COLS,
                    "min-size redistribution {rect:?}"
                );
            }
        }
    }
}

#[test]
fn set_ratio_ignores_unknown_divider_ids() {
    let (tree, _a, _b) = tree_two();
    let mut root = tree.root.clone();
    assert!(!set_ratio(&mut root, PaneId(9999), 0.4));
    assert_eq!(root, tree.root);
}

#[test]
fn equalize_sets_every_split_to_half() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let c = ids.next_pane();
    let mut tree = TabTree::new(a);
    tree.split_focused(SplitAxis::Horizontal, b);
    tree.split_focused(SplitAxis::Vertical, c);
    let mut root = tree.root.clone();
    // Skew both ratios.
    let dividers_list = dividers(&root, 100, 40, 8.0, 16.0);
    for divider in &dividers_list {
        set_ratio(&mut root, divider.id, 0.8);
    }
    equalize(&mut root);
    fn assert_all_half(node: &Node) {
        if let Node::Split {
            ratio,
            first,
            second,
            ..
        } = node
        {
            assert!((*ratio - 0.5).abs() < 0.0001);
            assert_all_half(first);
            assert_all_half(second);
        }
    }
    assert_all_half(&root);
}

#[test]
fn keyboard_resize_grows_and_shrinks_the_focused_side() {
    let (tree, a, b) = tree_two();
    let mut root = tree.root.clone();
    // Grow the focused (second/right) pane: ratio decreases.
    assert!(keyboard_resize(
        &mut root,
        b,
        SplitAxis::Horizontal,
        KEY_STEP
    ));
    match &root {
        Node::Split { ratio, .. } => assert!((*ratio - (0.5 - KEY_STEP)).abs() < 0.0001),
        _ => panic!("expected split"),
    }
    // Grow the first (left) pane: ratio increases back and past 0.5.
    assert!(keyboard_resize(
        &mut root,
        a,
        SplitAxis::Horizontal,
        KEY_STEP
    ));
    assert!(keyboard_resize(
        &mut root,
        a,
        SplitAxis::Horizontal,
        KEY_STEP
    ));
    match &root {
        Node::Split { ratio, .. } => assert!((*ratio - (0.5 + KEY_STEP)).abs() < 0.0001),
        _ => panic!("expected split"),
    }
    // Wrong axis: no split found -> false, unchanged.
    let before = root.clone();
    assert!(!keyboard_resize(
        &mut root,
        a,
        SplitAxis::Vertical,
        KEY_STEP
    ));
    assert_eq!(root, before);
    // Repeated growth clamps at MAX_RATIO.
    for _ in 0..100 {
        keyboard_resize(&mut root, a, SplitAxis::Horizontal, KEY_STEP);
    }
    match &root {
        Node::Split { ratio, .. } => assert!((*ratio - MAX_RATIO).abs() < 0.0001),
        _ => panic!("expected split"),
    }
}

#[test]
fn zoom_shows_only_the_zoomed_pane_at_full_container_and_restores() {
    let (tree, a, b) = tree_two();
    let mut zoom = ZoomState::default();
    assert_eq!(zoom.zoomed(), None);
    let (normal, _) = effective_layout(&tree.root, 100, 40, &zoom);
    assert_eq!(normal.len(), 2);

    zoom.toggle(b);
    assert_eq!(zoom.zoomed(), Some(b));
    let (zoomed, _) = effective_layout(&tree.root, 100, 40, &zoom);
    assert_eq!(zoomed.len(), 1);
    assert_eq!(zoomed[0].pane, b);
    assert_eq!((zoomed[0].x, zoomed[0].y), (0, 0));
    assert_eq!((zoomed[0].cols, zoomed[0].rows), (100, 40));

    // Zooming a different pane switches zoom.
    zoom.toggle(a);
    assert_eq!(zoom.zoomed(), Some(a));
    // Toggling the same pane unzooms and restores the split layout.
    zoom.toggle(a);
    assert_eq!(zoom.zoomed(), None);
    let (restored, _) = effective_layout(&tree.root, 100, 40, &zoom);
    assert_eq!(restored.len(), 2);
    assert_eq!(restored, normal);

    // Closing the zoomed pane clears zoom.
    zoom.toggle(b);
    zoom.on_pane_closed(b);
    assert_eq!(zoom.zoomed(), None);
}

#[test]
fn zoom_grid_size_is_the_full_container_and_restore_returns_split_size() {
    let (mut tree, _a, b) = tree_two();
    let mut zoom = ZoomState::default();
    tree.focus(b);
    let (normal, _) = effective_layout(&tree.root, 100, 40, &zoom);
    let normal_rect = *normal.iter().find(|rect| rect.pane == b).unwrap();
    // Zoom -> full container grid.
    zoom.toggle(b);
    let (zoomed, _) = effective_layout(&tree.root, 100, 40, &zoom);
    let zoom_rect = zoomed[0];
    assert_eq!((zoom_rect.cols, zoom_rect.rows), (100, 40));
    // The zoomed grid is deliberately larger than the split grid.
    assert!(zoom_rect.cols > normal_rect.cols);
    // Apply to a Terminal as the app does (MP-5): zoomed size then restore.
    let mut terminal = Terminal::new(normal_rect.rows, normal_rect.cols);
    terminal.resize(zoom_rect.rows, zoom_rect.cols);
    assert_eq!((terminal.rows(), terminal.cols()), (40, 100));
    zoom.clear();
    let (restored, _) = effective_layout(&tree.root, 100, 40, &zoom);
    let restored_rect = *restored.iter().find(|rect| rect.pane == b).unwrap();
    terminal.resize(restored_rect.rows, restored_rect.cols);
    assert_eq!(
        (terminal.rows(), terminal.cols()),
        (normal_rect.rows, normal_rect.cols)
    );
}

#[test]
fn tiny_container_never_panics_or_produces_zero_grids() {
    let (tree, _a, _b) = tree_two();
    let mut zoom = ZoomState::default();
    for cols in [0usize, 1, 2, 5] {
        for rows in [0usize, 1, 2] {
            let (rects, any_too_small) = effective_layout(&tree.root, cols, rows, &zoom);
            assert!(any_too_small);
            for rect in &rects {
                assert!(rect.cols >= 1 && rect.rows >= 1, "rect {rect:?}");
            }
        }
    }
    zoom.toggle(tree.root.leaves()[1]);
    let (rects, any_too_small) = effective_layout(&tree.root, 0, 0, &zoom);
    assert!(any_too_small);
    assert_eq!(rects.len(), 1);
    assert!(rects[0].cols >= 1 && rects[0].rows >= 1);
}

fn shell_available() -> bool {
    std::path::Path::new("/bin/sh").exists()
}

#[test]
fn zoom_pty_size_matches_container_and_restores_after_unzoom() {
    if !shell_available() {
        return;
    }
    let mut manager = SessionManager::new();
    manager.spawn_pane(24, 80).expect("spawn pane");
    // Zoom: resize the PTY to the full container and ask `stty size`.
    manager.pane_mut(0).unwrap().resize(40, 120);
    let mut chunks = Vec::new();
    manager.drain_frame(&mut chunks);
    manager.pane_mut(0).unwrap().write(b"stty size\n");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut zoomed_seen = false;
    while Instant::now() < deadline && !zoomed_seen {
        let mut chunks = Vec::new();
        manager.drain_frame(&mut chunks);
        for (_id, data) in chunks {
            if String::from_utf8_lossy(&data).contains("40 120") {
                zoomed_seen = true;
            }
        }
    }
    assert!(zoomed_seen, "zoomed PTY did not report 40 120");
    // Unzoom: restore the split size and confirm.
    manager.pane_mut(0).unwrap().resize(24, 80);
    let _ = Instant::now();
    std::thread::sleep(Duration::from_millis(50));
    let mut chunks = Vec::new();
    manager.drain_frame(&mut chunks);
    manager.pane_mut(0).unwrap().write(b"stty size\n");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut restored_seen = false;
    while Instant::now() < deadline && !restored_seen {
        let mut chunks = Vec::new();
        manager.drain_frame(&mut chunks);
        for (_id, data) in chunks {
            if String::from_utf8_lossy(&data).contains("24 80") {
                restored_seen = true;
            }
        }
    }
    assert!(restored_seen, "restored PTY did not report 24 80");
    manager.close_all();
}
