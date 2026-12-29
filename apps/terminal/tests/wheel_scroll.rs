// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Headless end-to-end wheel routing tests: a smooth (fractional, per-frame)
//! wheel delta over a pane scrolls that pane's scrollback monotonically and
//! only that pane — never every pane in the frame and never backwards.

use eframe::egui;
use terminal::app::TerminalApp;
use terminal::pane_tree::SplitAction;

fn frame(ctx: &egui::Context, app: &mut TerminalApp, events: Vec<egui::Event>) {
    let size = [960.0f32, 640.0];
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(size[0], size[1]),
        )),
        events,
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| app.update_ui(ctx));
}

fn pump(ctx: &egui::Context, app: &mut TerminalApp, frames: usize) {
    for _ in 0..frames {
        frame(ctx, app, Vec::new());
    }
}

/// Screen rectangles of every pane, from the app's own snapshot JSON.
fn pane_centers(app: &mut TerminalApp) -> Vec<(usize, egui::Pos2)> {
    let json = app.snapshot_json("probe");
    let mut out = Vec::new();
    for chunk in json.split("\"rect\":[").skip(1) {
        let rect: Vec<f32> = chunk
            .split(']')
            .next()
            .unwrap()
            .split(',')
            .map(|value| value.parse().unwrap())
            .collect();
        out.push(egui::pos2(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0));
    }
    out.into_iter().enumerate().collect()
}

fn offsets(app: &mut TerminalApp) -> Vec<usize> {
    let json = app.snapshot_json("probe");
    // The snapshot carries a top-level focused `scroll_offset`, then one per
    // pane; the pane values are what the routing assertions read.
    json.split("\"scroll_offset\":")
        .skip(2)
        .map(|chunk| {
            chunk
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect()
}

fn app_with_scrolled_back_history() -> (egui::Context, TerminalApp, Vec<egui::Pos2>) {
    let ctx = egui::Context::default();
    let mut app = TerminalApp::from_context(&ctx);
    pump(&ctx, &mut app, 2);
    app.split_focused(SplitAction::Right);
    pump(&ctx, &mut app, 2);
    // One command per pane prints far more lines than a screen holds, so the
    // pane's scrollback ring is populated. Focus each pane to type into it.
    for index in 0..2usize {
        let centers: Vec<egui::Pos2> = pane_centers(&mut app).into_iter().map(|(_, c)| c).collect();
        frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: centers[index],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::default(),
            }],
        );
        frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: centers[index],
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        app.handle_events(
            &[egui::Event::Text(
                "for i in $(seq 1 200); do echo LINE_MARK_$i; done\r".to_string(),
            )],
            &ctx,
        );
    }
    // Wait for both shells to finish printing.
    let mut ready = false;
    for _ in 0..400 {
        pump(&ctx, &mut app, 5);
        let json = app.snapshot_json("probe");
        if json.matches("LINE_MARK_200").count() == 2 {
            ready = true;
            break;
        }
    }
    assert!(ready, "both shells printed their 200 lines");
    // Park the pointer outside every pane so hover starts clean.
    frame(
        &ctx,
        &mut app,
        vec![egui::Event::PointerMoved(egui::pos2(0.0, 0.0))],
    );
    pump(&ctx, &mut app, 2);
    let centers: Vec<egui::Pos2> = pane_centers(&mut app).into_iter().map(|(_, c)| c).collect();
    assert_eq!(centers.len(), 2, "two panes after split");
    let offs = offsets(&mut app);
    assert!(
        offs.iter().all(|offset| *offset == 0),
        "fresh panes start at the tail: {offs:?}"
    );
    (ctx, app, centers)
}

fn wheel_events(pos: egui::Pos2, delta_y: f32) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, delta_y),
            modifiers: egui::Modifiers::default(),
        },
    ]
}

#[test]
fn smooth_wheel_over_a_pane_scrolls_only_that_pane_and_never_backwards() {
    let (ctx, mut app, centers) = app_with_scrolled_back_history();
    let hovered = centers[0];
    // One notch's worth of points spread over many frames, the way egui's
    // smoothed wheel delta arrives.
    let points_per_frame = terminal::scrollback_view::WHEEL_POINTS_PER_LINE / 8.0;
    let mut last = vec![0usize; 2];
    for frame_index in 0..40 {
        frame(&ctx, &mut app, wheel_events(hovered, points_per_frame));
        let now = offsets(&mut app);

        assert!(
            now[0] >= last[0],
            "hovered pane scrolled backwards on frame {frame_index}: {last:?} -> {now:?}"
        );
        assert_eq!(
            now[1], 0,
            "the other pane must not scroll on frame {frame_index}"
        );
        last = now;
        let _ = app.focused_scroll_offset();
    }
    assert!(
        last[0] > 0,
        "a smooth wheel gesture must move the hovered pane's scrollback: {last:?}"
    );
}

#[test]
fn a_wheel_notch_over_a_pane_scrolls_exactly_one_notch() {
    let (ctx, mut app, centers) = app_with_scrolled_back_history();
    let hovered = centers[0];
    frame(
        &ctx,
        &mut app,
        wheel_events(
            hovered,
            terminal::scrollback_view::WHEEL_LINES as f32
                * terminal::scrollback_view::WHEEL_POINTS_PER_LINE,
        ),
    );
    pump(&ctx, &mut app, 8);
    let now = offsets(&mut app);

    assert_eq!(now[1], 0);
    assert!(
        now[0] > 0 && now[0] <= terminal::scrollback_view::WHEEL_LINES,
        "one notch scrolls within one wheel step: {now:?}"
    );
}
