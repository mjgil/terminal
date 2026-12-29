// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Multi-pane rendering tests (task 10): headless egui render smoke for a
//! 4-pane layout with expected rect/cell placement, tab bar geometry, active
//! tab and focus border visual assertions, and per-pane painting without
//! full-grid clones.

use eframe::egui;
use terminal::pane_render::{
    paint_pane, paint_pane_selected, paint_tab_bar, pane_header, pane_rects, tab_rect, CellMetrics,
    TabItem, ACCENT, FOCUSED_BG, SELECTION_BG, TAB_BAR_HEIGHT,
};
use terminal::pane_tree::{IdGen, Node, SplitAxis, TabTree};
use terminal::selection::{Selection, SelectionKind};
use terminal_core::Terminal;

fn four_pane_tree() -> (TabTree, Vec<terminal::pane_tree::PaneId>) {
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
    (tree, vec![a, b, c, d])
}

#[test]
fn four_pane_layout_places_rects_without_overlap_and_covers_container() {
    let (tree, panes) = four_pane_tree();
    let container =
        egui::Rect::from_min_size(egui::pos2(0.0, TAB_BAR_HEIGHT), egui::vec2(800.0, 600.0));
    let metrics = CellMetrics::default();
    let rects = pane_rects(container, &tree.root, metrics);
    assert_eq!(rects.len(), 4);
    for (id, _rect, too_small) in &rects {
        assert!(panes.contains(id));
        assert!(!too_small, "800x600 must fit 4 panes");
    }
    // Left column (a above c) and right column (b above d).
    let find = |pane| rects.iter().find(|(id, _, _)| *id == pane).unwrap().1;
    let (ra, rb, rc, rd) = (
        find(panes[0]),
        find(panes[1]),
        find(panes[2]),
        find(panes[3]),
    );
    assert!(ra.left() == container.left().min(0.0) || ra.left() >= 0.0);
    assert_eq!(ra.left(), rc.left());
    assert_eq!(rb.left(), rd.left());
    assert!(rc.top() >= ra.bottom() - 0.01);
    assert!(rd.top() >= rb.bottom() - 0.01);
    // The two columns partition the cell-aligned container width within one
    // cell of the exact pixel width.
    assert!((ra.width() + rb.width() - container.width()).abs() <= metrics.char_width + 0.01);
}

#[test]
fn cell_placement_follows_metrics_and_grid_size_matches_rect() {
    let metrics = CellMetrics::default();
    let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(84.0, 34.0));
    let (rows, cols) = metrics.grid_size(rect);
    assert!(rows >= 1 && cols >= 1);
    let origin = metrics.cell_pos(rect, 0, 0);
    assert_eq!(origin.x, rect.left() + metrics.padding);
    assert_eq!(origin.y, rect.top() + metrics.padding);
    let next = metrics.cell_pos(rect, 1, 1);
    assert!((next.x - (origin.x + metrics.char_width)).abs() < 0.001);
    assert!((next.y - (origin.y + metrics.line_height)).abs() < 0.001);
}

#[test]
fn tab_bar_segments_partition_the_bar_and_active_tab_is_highlighted() {
    let bar = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(300.0, TAB_BAR_HEIGHT));
    let first = tab_rect(bar, 3, 0);
    let second = tab_rect(bar, 3, 1);
    let third = tab_rect(bar, 3, 2);
    assert!((first.left() - bar.left()).abs() < 0.01);
    assert!((third.right() - bar.right()).abs() < 0.01);
    assert!((first.width() - second.width()).abs() < 0.01);
    assert!(second.left() >= first.right() - 0.01);

    // Headless egui pass: painting the tab bar emits shapes, and the active
    // tab is marked by its background only — no accent underline.
    let ctx = egui::Context::default();
    let tabs = vec![
        TabItem {
            title: "one".to_string(),
            active: false,
        },
        TabItem {
            title: "two".to_string(),
            active: true,
        },
    ];
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_tab_bar(ui.painter(), bar, &tabs);
        });
    });
    let shapes = &output.shapes;
    assert!(!shapes.is_empty());
    let mut accent_found = 0usize;
    for clipped in shapes {
        if let egui::Shape::Rect(rect) = &clipped.shape {
            if rect.fill == ACCENT {
                accent_found += 1;
            }
        }
    }
    assert_eq!(accent_found, 0, "no active-tab underline");
}

#[test]
fn headless_four_pane_render_paints_all_panes_without_panics() {
    let (tree, panes) = four_pane_tree();
    let metrics = CellMetrics::default();
    let container =
        egui::Rect::from_min_size(egui::pos2(0.0, TAB_BAR_HEIGHT), egui::vec2(800.0, 600.0));
    let mut terminals: Vec<(terminal::pane_tree::PaneId, Terminal)> = Vec::new();
    for (index, pane) in panes.iter().enumerate() {
        let mut terminal = Terminal::new(10, 20);
        terminal.feed(&format!("pane{index}"));
        terminals.push((*pane, terminal));
    }
    let ctx = egui::Context::default();
    let rects = pane_rects(container, &tree.root, metrics);
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let painter = ui.painter();
            for (pane_id, rect, _too_small) in &rects {
                let (_, terminal) = terminals.iter().find(|(id, _)| id == pane_id).unwrap();
                let focused = *pane_id == tree.focused;
                paint_pane(painter, *rect, terminal, metrics, focused, Some("pane"));
            }
        });
    });
    // Each pane has glyphs painted: shapes must be non-empty, no accent focus
    // border may be drawn, and exactly the focused pane uses the lighter bg.
    assert!(!output.shapes.is_empty());
    let mut focus_strokes = 0usize;
    let mut lighter_bgs = 0usize;
    for clipped in &output.shapes {
        if let egui::Shape::Rect(rect) = &clipped.shape {
            if rect.stroke.color == ACCENT {
                focus_strokes += 1;
            }
            if rect.fill == FOCUSED_BG {
                lighter_bgs += 1;
            }
        }
    }
    assert_eq!(focus_strokes, 0, "no blue focus box around panes");
    assert_eq!(lighter_bgs, 1, "exactly one focused pane background");
}

#[test]
fn focused_pane_has_lighter_background_and_no_focus_border() {
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 50.0));
    let metrics = CellMetrics::default();
    let terminal = Terminal::new(2, 10);
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_pane(ui.painter(), rect, &terminal, metrics, true, Some("pane"));
            paint_pane(
                ui.painter(),
                rect.translate(egui::vec2(110.0, 0.0)),
                &terminal,
                metrics,
                false,
                Some("pane"),
            );
        });
    });
    let mut focused_bg = 0;
    let mut default_bg = 0;
    let mut strokes = 0;
    for clipped in &output.shapes {
        if let egui::Shape::Rect(shape) = &clipped.shape {
            if shape.fill == FOCUSED_BG {
                focused_bg += 1;
            } else if shape.fill == terminal::pane_render::DEFAULT_BG {
                default_bg += 1;
            }
            if shape.stroke.width > 0.0 && shape.stroke.color != egui::Color32::TRANSPARENT {
                strokes += 1;
            }
        }
    }
    assert_eq!(focused_bg, 1, "focused pane uses the lighter background");
    assert_eq!(default_bg, 1, "unfocused pane keeps the default background");
    assert_eq!(strokes, 0, "pane edges are not outlined");
}

#[test]
fn pane_header_marks_focused_pane_and_uses_title() {
    assert_eq!(pane_header(0, None, true), "[0] shell *");
    assert_eq!(pane_header(2, Some("vim"), false), "[2] vim");
}

#[test]
fn paint_pane_returns_glyph_count_and_skips_continuation_cells() {
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 100.0));
    let mut terminal = Terminal::new(5, 20);
    terminal.feed("abc日本");
    let metrics = CellMetrics::default();
    let mut count = 0;
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            count = paint_pane(ui.painter(), rect, &terminal, metrics, true, None);
        });
    });
    // 3 ASCII + 2 wide glyphs, continuation cells skipped.
    assert_eq!(count, 5);
}

#[test]
fn selected_pane_paints_selection_highlight_over_the_selected_cells() {
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 100.0));
    let mut terminal = Terminal::new(5, 20);
    terminal.feed("hello world");
    let metrics = CellMetrics::default();
    let selection = Selection {
        pane: 1,
        kind: SelectionKind::Cell,
        anchor: (0, 6),
        head: (0, 10),
    };
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_pane_selected(
                ui.painter(),
                rect,
                &terminal,
                metrics,
                false,
                None,
                Some(&selection),
            );
        });
    });
    let mut highlight = 0usize;
    for clipped in &output.shapes {
        if let egui::Shape::Rect(shape) = &clipped.shape {
            if shape.fill == SELECTION_BG && shape.rect.width() > metrics.char_width * 4.0 {
                highlight += 1;
            }
        }
    }
    assert_eq!(highlight, 1, "one highlight span across the selected cells");
}

#[test]
fn single_pane_node_rect_covers_container() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let node = Node::leaf(a);
    let container = egui::Rect::from_min_size(egui::pos2(0.0, 24.0), egui::vec2(640.0, 480.0));
    let rects = pane_rects(container, &node, CellMetrics::default());
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].0, a);
    assert!((rects[0].1.width() - container.width()).abs() < 10.0);
}
