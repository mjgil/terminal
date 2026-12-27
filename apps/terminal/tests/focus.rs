// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Focus navigation and input routing tests (task 12): pane hit-testing,
//! geometric directional navigation with tie-breaking, next/prev cycling and
//! wrap config, keyboard routing to the focused pane only, mouse-wheel
//! routing to the pointer pane unless the app is mouse-reporting, and hover
//! focus config.

use eframe::egui;
use terminal::focus::{
    cycle, directional, hit_test, hover_focus, route_key, route_wheel, wheel_button_code,
    Direction, FocusConfig, WheelTarget,
};
use terminal::pane_tree::{IdGen, SplitAxis, TabTree};

fn rect(x: f32, y: f32, w: f32, h: f32) -> egui::Rect {
    egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
}

fn two_by_two() -> (
    Vec<(terminal::pane_tree::PaneId, egui::Rect)>,
    terminal::pane_tree::PaneId,
) {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let c = ids.next_pane();
    let d = ids.next_pane();
    let mut tree = TabTree::new(a);
    tree.split_focused(SplitAxis::Horizontal, b);
    tree.focus(a);
    tree.split_focused(SplitAxis::Vertical, c);
    tree.focus(b);
    tree.split_focused(SplitAxis::Vertical, d);
    // Layout order: a (top-left), c (bottom-left), b (top-right), d (bottom-right).
    let rects = vec![
        (a, rect(0.0, 0.0, 400.0, 300.0)),
        (c, rect(0.0, 300.0, 400.0, 300.0)),
        (b, rect(400.0, 0.0, 400.0, 300.0)),
        (d, rect(400.0, 300.0, 400.0, 300.0)),
    ];
    (rects, a)
}

#[test]
fn hit_test_finds_the_pane_under_a_point() {
    let (rects, a) = two_by_two();
    assert_eq!(hit_test(&rects, egui::pos2(10.0, 10.0)), Some(a));
    assert_eq!(hit_test(&rects, egui::pos2(500.0, 400.0)), Some(rects[3].0));
    assert_eq!(hit_test(&rects, egui::pos2(999.0, 999.0)), None);
}

#[test]
fn directional_navigation_moves_to_the_nearest_pane() {
    let (rects, a) = two_by_two();
    let c = rects[1].0;
    let b = rects[2].0;
    let d = rects[3].0;
    assert_eq!(directional(&rects, a, Direction::Right), Some(b));
    assert_eq!(directional(&rects, a, Direction::Down), Some(c));
    assert_eq!(directional(&rects, b, Direction::Left), Some(a));
    assert_eq!(directional(&rects, d, Direction::Up), Some(b));
    assert_eq!(directional(&rects, c, Direction::Right), Some(d));
    // No pane to the left of a.
    assert_eq!(directional(&rects, a, Direction::Left), None);
    assert_eq!(directional(&rects, d, Direction::Down), None);
}

#[test]
fn directional_ties_break_by_distance_then_layout_order() {
    // Two panes equidistant to the right of `origin`; layout order picks first.
    let mut ids = IdGen::new();
    let origin = ids.next_pane();
    let first = ids.next_pane();
    let second = ids.next_pane();
    let rects = vec![
        (origin, rect(0.0, 0.0, 100.0, 100.0)),
        (first, rect(200.0, 0.0, 100.0, 100.0)),
        (second, rect(200.0, 100.0, 100.0, 100.0)),
    ];
    let pick = directional(&rects, origin, Direction::Right).unwrap();
    assert_eq!(pick, first, "equal distance must break by layout order");

    // A closer pane beats one further away regardless of order.
    let mut ids = IdGen::new();
    let origin = ids.next_pane();
    let far = ids.next_pane();
    let near = ids.next_pane();
    let rects = vec![
        (origin, rect(0.0, 0.0, 100.0, 100.0)),
        (far, rect(600.0, 0.0, 100.0, 100.0)),
        (near, rect(200.0, 0.0, 100.0, 100.0)),
    ];
    assert_eq!(directional(&rects, origin, Direction::Right), Some(near));
}

#[test]
fn cycle_follows_layout_order_with_configurable_wrap() {
    let (rects, a) = two_by_two();
    let c = rects[1].0;
    let b = rects[2].0;
    let d = rects[3].0;
    assert_eq!(cycle(&rects, a, true, true), c);
    assert_eq!(cycle(&rects, c, true, true), b);
    assert_eq!(cycle(&rects, b, true, true), d);
    assert_eq!(cycle(&rects, d, true, true), a, "wrap forward");
    assert_eq!(cycle(&rects, a, false, true), d, "wrap backward");
    assert!(FocusConfig::default().focus_wrap);
    assert_eq!(cycle(&rects, d, true, false), d, "no wrap at end");
    assert_eq!(cycle(&rects, a, false, false), a, "no wrap at start");
}

#[test]
fn keyboard_events_route_only_to_the_focused_pane() {
    let (rects, a) = two_by_two();
    let b = rects[2].0;
    assert_eq!(route_key(a), a);
    assert_eq!(route_key(b), b);
    assert_ne!(route_key(a), b, "unfocused pane never receives keys");
}

#[test]
fn wheel_routes_to_pointer_pane_scrollback_unless_mouse_reporting() {
    let (rects, _a) = two_by_two();
    let b = rects[2].0;
    // Pointer over b while focus is elsewhere: wheel still goes to b.
    assert_eq!(route_wheel(b, false), WheelTarget::Scrollback(b));
    // App in b is mouse-reporting: wheel goes to b's PTY instead.
    assert_eq!(route_wheel(b, true), WheelTarget::Pty(b));
    assert_eq!(wheel_button_code(true), 64);
    assert_eq!(wheel_button_code(false), 65);
}

#[test]
fn focus_follows_mouse_is_off_by_default_and_configurable() {
    let (rects, a) = two_by_two();
    let b = rects[2].0;
    let config = FocusConfig::default();
    assert!(!config.focus_follows_mouse);
    assert_eq!(
        hover_focus(config, a, Some(b)),
        a,
        "hover does not focus by default"
    );
    let follow = FocusConfig {
        focus_follows_mouse: true,
        ..config
    };
    assert_eq!(hover_focus(follow, a, Some(b)), b);
    assert_eq!(hover_focus(follow, a, None), a);
}
