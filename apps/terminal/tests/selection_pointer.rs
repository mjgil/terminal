// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Headless pointer-selection regression tests: hovering a pane must show the
//! text cursor, and pressing then dragging across cells must create and extend
//! a cell selection anchored at the press origin.

use eframe::egui;
use terminal::app::TerminalApp;
use terminal::pane_render::CellMetrics;
use terminal::selection::SelectionKind;

fn frame(
    ctx: &egui::Context,
    app: &mut TerminalApp,
    events: Vec<egui::Event>,
    time: f64,
) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(960.0, 640.0),
        )),
        time: Some(time),
        events,
        ..Default::default()
    };
    ctx.run(input, |ctx| app.update_ui(ctx))
}

fn pump(ctx: &egui::Context, app: &mut TerminalApp, start: f64, frames: usize) -> f64 {
    let mut time = start;
    for _ in 0..frames {
        frame(ctx, app, Vec::new(), time);
        time += 0.016;
    }
    time
}

fn first_pane_rect(app: &mut TerminalApp) -> egui::Rect {
    let json = app.snapshot_json("probe");
    let chunk = json
        .split("\"rect\":[")
        .nth(1)
        .expect("pane rect in snapshot");
    let values: Vec<f32> = chunk
        .split(']')
        .next()
        .unwrap()
        .split(',')
        .map(|value| value.parse().unwrap())
        .collect();
    egui::Rect::from_min_size(
        egui::pos2(values[0], values[1]),
        egui::vec2(values[2], values[3]),
    )
}

fn cell_center(rect: egui::Rect, metrics: CellMetrics, row: usize, col: usize) -> egui::Pos2 {
    let at = metrics.cell_pos(rect, row, col);
    egui::pos2(
        at.x + metrics.char_width / 2.0,
        at.y + metrics.line_height / 2.0,
    )
}

#[test]
fn pane_hover_uses_text_cursor_and_drag_creates_selection() {
    let ctx = egui::Context::default();
    let mut app = TerminalApp::from_context(&ctx);
    let mut time = pump(&ctx, &mut app, 0.0, 2);
    let rect = first_pane_rect(&mut app);
    let metrics = CellMetrics::default();
    let start = cell_center(rect, metrics, 3, 2);
    let end = cell_center(rect, metrics, 3, 10);

    let hover = frame(&ctx, &mut app, vec![egui::Event::PointerMoved(start)], time);
    time += 0.016;
    assert_eq!(
        hover.platform_output.cursor_icon,
        egui::CursorIcon::Text,
        "hovering a terminal pane must show an I-beam text cursor"
    );

    frame(
        &ctx,
        &mut app,
        vec![egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        }],
        time,
    );
    time += 0.016;
    assert!(
        app.current_selection().is_none(),
        "pressing without moving does not start a drag selection yet"
    );

    frame(&ctx, &mut app, vec![egui::Event::PointerMoved(end)], time);
    time += 0.016;
    let mid = app
        .current_selection()
        .copied()
        .expect("dragging must create a selection");
    assert_eq!(mid.kind, SelectionKind::Cell);
    assert_eq!(mid.anchor, (3, 2), "anchor must be the press origin");
    assert_eq!(mid.head, (3, 10), "head must follow the pointer");

    frame(
        &ctx,
        &mut app,
        vec![egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        }],
        time,
    );
    let after = app
        .current_selection()
        .copied()
        .expect("selection must remain after release");
    assert_eq!(after.anchor, (3, 2));
    assert_eq!(after.head, (3, 10));
}
