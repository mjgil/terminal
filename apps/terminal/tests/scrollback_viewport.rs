// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Scrollback viewport tests (task 11, MP-8): per-pane independent offsets,
//! scroll operations are inert (no PTY writes, no resizes), follow-tail on
//! typing/bottom/output, resize bounds the offset, indicator fraction, and
//! rendering reads compact ring rows.

use terminal::scrollback_paint::{paint_scrollback, visible_rows};
use terminal::scrollback_view::{
    is_scrolled, viewport_rows, viewport_window, ScrollEffect, ScrollbackView,
    ScrollbackViewConfig, ViewportRow, PAGE_LINES, WHEEL_LINES, WHEEL_POINTS_PER_LINE,
};
use terminal_core::{ScrollbackLimits, Terminal};

fn terminal_with_scrollback(lines: usize) -> Terminal {
    let mut terminal = Terminal::new(3, 20);
    terminal.set_scrollback_limits(ScrollbackLimits {
        max_lines: 200,
        max_bytes: 1024 * 1024,
    });
    for index in 0..lines {
        terminal.feed(&format!("line{index}\r\n"));
    }
    terminal
}

#[test]
fn per_pane_offsets_are_independent() {
    let mut left = ScrollbackView::default();
    let mut right = ScrollbackView::default();
    assert_eq!(left.offset(), 0);
    assert_eq!(right.offset(), 0);
    left.page_up(100);
    assert!(left.offset() > 0);
    assert_eq!(
        right.offset(),
        0,
        "scrolling one pane must not move another"
    );
    right.scroll_up(2, 100);
    assert_eq!(right.offset(), 2);
    assert_ne!(left.offset(), right.offset());
}

#[test]
fn scroll_operations_are_inert_and_never_write_or_resize() {
    let mut view = ScrollbackView::default();
    let effects: Vec<ScrollEffect> = vec![
        view.wheel(WHEEL_LINES as f32 * WHEEL_POINTS_PER_LINE, 50),
        view.page_up(50),
        view.scroll_up(5, 50),
        view.page_down(50),
        view.scroll_down(2, 50),
        view.scroll_home(50),
        view.scroll_end(),
        view.on_output(50),
        view.on_typing(),
        view.on_resize(50),
    ];
    for effect in effects {
        assert_eq!(effect, ScrollEffect::default());
        assert!(
            effect.is_inert(),
            "scroll must never write to the PTY or resize"
        );
    }
}

#[test]
fn wheel_page_and_keyboard_scrolling_move_the_viewport() {
    let mut view = ScrollbackView::default();
    // egui's smoothed wheel delta is in points; one notch is
    // WHEEL_LINES rows = WHEEL_LINES * WHEEL_POINTS_PER_LINE points.
    let notch = WHEEL_LINES as f32 * WHEEL_POINTS_PER_LINE;
    view.wheel(notch, 100);
    assert_eq!(view.offset(), WHEEL_LINES);
    view.wheel(-notch, 100);
    assert_eq!(view.offset(), 0);
    view.page_up(100);
    assert_eq!(view.offset(), PAGE_LINES);
    view.page_down(100);
    assert_eq!(view.offset(), 0);
    view.scroll_up(7, 100);
    assert_eq!(view.offset(), 7);
    view.scroll_down(3, 100);
    assert_eq!(view.offset(), 4);
    view.scroll_home(100);
    assert_eq!(view.offset(), 100);
    view.scroll_end();
    assert_eq!(view.offset(), 0);
}

#[test]
fn smooth_wheel_gesture_accumulates_and_keeps_its_remainder() {
    // A smooth (trackpad/momentum) gesture arrives as many tiny deltas. Each
    // one must accumulate: the old code rounded every small delta up to a
    // whole notch and threw the remainder away, so the viewport jumped back
    // and forth (flicker) instead of scrolling.
    let mut view = ScrollbackView::default();
    let per_frame = WHEEL_POINTS_PER_LINE / 4.0; // a quarter row per frame
    for frame in 1..=4 {
        view.wheel(per_frame, 100);
        assert_eq!(view.offset(), frame / 4, "one row per four tiny deltas");
    }
    // Not enough motion for a row: the offset does not move, and the partial
    // row is still remembered for the next frame.
    let before = view.offset();
    view.wheel(20.0, 100);
    assert_eq!(view.offset(), before);
    assert!(view.is_mid_scroll(), "partial row kept for the next frame");
    view.wheel(30.0, 100);
    assert_eq!(view.offset(), before + 1);
    assert!(!view.is_mid_scroll());

    // Half a row is not enough for a row, but a further half is.
    view.wheel(WHEEL_POINTS_PER_LINE / 2.0, 100);
    assert_eq!(view.offset(), before + 1);
    assert!(view.is_mid_scroll());
    view.wheel(WHEEL_POINTS_PER_LINE / 2.0, 100);
    assert_eq!(view.offset(), before + 2);
    assert!(!view.is_mid_scroll());
    let up = view.offset();

    // Downwards mirrors upwards.
    for frame in 1..=4 {
        view.wheel(-per_frame, 100);
        assert_eq!(view.offset(), up - frame / 4);
    }
}

#[test]
fn offset_is_clamped_to_retained_lines() {
    let mut view = ScrollbackView::default();
    view.scroll_up(500, 12);
    assert_eq!(view.offset(), 12);
    view.wheel(WHEEL_LINES as f32 * WHEEL_POINTS_PER_LINE * 100.0, 12);
    assert_eq!(view.offset(), 12);
    view.page_down(12);
    assert!(view.offset() < 12);
}

#[test]
fn follow_tail_returns_on_typing_and_on_reaching_bottom() {
    let mut view = ScrollbackView::default();
    view.page_up(100);
    assert!(!view.is_following());
    view.on_typing();
    assert!(view.is_following(), "typing returns to the live tail");

    view.page_up(100);
    let offset = view.offset();
    view.scroll_down(offset, 100);
    assert!(
        view.is_following(),
        "reaching the bottom resumes follow-tail"
    );

    // Config can disable follow-on-typing.
    let mut pin = ScrollbackView::new(ScrollbackViewConfig {
        follow_on_typing: false,
        ..ScrollbackViewConfig::default()
    });
    pin.page_up(100);
    let before = pin.offset();
    pin.on_typing();
    assert_eq!(pin.offset(), before);
}

#[test]
fn on_output_keeps_pinned_viewport_stable_and_tracks_evictions() {
    let mut view = ScrollbackView::default();
    view.on_output(10);
    view.scroll_up(5, 10);
    assert_eq!(view.offset(), 5);
    // New lines arrive without eviction: offset unchanged (pinned view stays).
    view.on_output(12);
    assert_eq!(view.offset(), 5);
    // Eviction shrinks the ring below the offset: offset adjusts.
    view.on_output(8);
    assert!(view.offset() <= 8);
    // At the tail, offset stays 0 while following.
    let mut tail = ScrollbackView::default();
    tail.on_output(4);
    assert_eq!(tail.offset(), 0);
}

#[test]
fn resize_bounds_the_offset() {
    let mut view = ScrollbackView::default();
    view.scroll_up(10, 10);
    assert_eq!(view.offset(), 10);
    view.on_resize(4);
    assert_eq!(view.offset(), 4);
    view.on_resize(0);
    assert_eq!(view.offset(), 0);
}

#[test]
fn indicator_fraction_tracks_offset() {
    let mut view = ScrollbackView::default();
    assert_eq!(view.indicator(0), 0.0);
    assert_eq!(view.indicator(10), 0.0);
    view.scroll_up(5, 10);
    assert!((view.indicator(10) - 0.5).abs() < 0.001);
    view.scroll_home(10);
    assert!((view.indicator(10) - 1.0).abs() < 0.001);
}

#[test]
fn viewport_window_reads_compact_ring_rows() {
    let terminal = terminal_with_scrollback(30);
    let ring = terminal.scrollback();
    assert!(ring.len() > 10);
    // At offset 0 the window ends at the newest retained line (the tail).
    let tail = viewport_window(ring, 0, 3);
    assert_eq!(tail.len(), 3);
    assert_eq!(tail[2].text, ring.line(ring.len() - 1).unwrap().text);
    // Scrolled by 5 lines, the window ends 5 lines before the tail.
    let scrolled = viewport_window(ring, 5, 3);
    assert_eq!(scrolled.len(), 3);
    assert_eq!(scrolled[2].text, ring.line(ring.len() - 6).unwrap().text);
    // Height 0 yields nothing.
    assert!(viewport_window(ring, 0, 0).is_empty());
}

#[test]
fn viewport_rows_use_ring_when_scrolled_and_live_screen_at_tail() {
    let terminal = terminal_with_scrollback(30);
    let mut view = ScrollbackView::default();
    let live = viewport_rows(&terminal, &view, 3);
    assert_eq!(live.len(), 3);
    assert!(live.iter().all(|row| matches!(row, ViewportRow::Live(_))));
    assert!(!is_scrolled(&view, terminal.scrollback()));

    view.scroll_up(5, terminal.scrollback().len());
    assert!(is_scrolled(&view, terminal.scrollback()));
    let rows = viewport_rows(&terminal, &view, 3);
    assert_eq!(rows.len(), 3);
    assert!(rows
        .iter()
        .all(|row| matches!(row, ViewportRow::Scrollback(_))));
}

#[test]
fn paint_scrollback_reads_ring_rows_headlessly_and_paints_indicator() {
    let terminal = terminal_with_scrollback(40);
    let mut view = ScrollbackView::default();
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(160.0, 85.0));
    let metrics = terminal::pane_render::CellMetrics::default();
    let height = visible_rows(rect, metrics);
    assert!(height >= 3);

    let ctx = egui::Context::default();
    // At the live tail nothing is painted by the scrollback view.
    let mut painted_at_tail = usize::MAX;
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            painted_at_tail = paint_scrollback(
                ui.painter(),
                rect,
                terminal.scrollback(),
                &view,
                metrics,
                true,
            );
        });
    });
    assert_eq!(painted_at_tail, 0);

    view.scroll_up(6, terminal.scrollback().len());
    let expected_rows = terminal.scrollback().len().min(height);
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let painted = paint_scrollback(
                ui.painter(),
                rect,
                terminal.scrollback(),
                &view,
                metrics,
                true,
            );
            assert_eq!(painted, expected_rows);
        });
    });
    // The scroll indicator thumb is painted with the accent colour.
    let mut accent_shapes = 0;
    for clipped in &output.shapes {
        if let egui::Shape::Rect(shape) = &clipped.shape {
            if shape.fill == terminal::pane_render::ACCENT {
                accent_shapes += 1;
            }
        }
    }
    assert_eq!(accent_shapes, 1, "scroll indicator painted once");
}

#[test]
fn paint_scrollback_keeps_per_run_colors_and_attributes() {
    // Scrolled-away lines must render with their original SGR colors and
    // attributes (bold brightening, reverse video, underline), not as flat
    // default-coloured text.
    let mut terminal = Terminal::new(3, 20);
    terminal.set_scrollback_limits(ScrollbackLimits {
        max_lines: 50,
        max_bytes: 1024 * 1024,
    });
    terminal.feed("plain\r\n\x1b[31mred\x1b[0m \x1b[1;32mbold\x1b[0m \x1b[7mrev\x1b[0m\r\n\x1b[4munder\x1b[0m\r\n");
    for index in 0..10 {
        terminal.feed(&format!("tail{index}\r\n"));
    }
    let mut view = ScrollbackView::default();
    view.scroll_home(terminal.scrollback().len() / 2);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 400.0));
    let metrics = terminal::pane_render::CellMetrics::default();
    let ctx = egui::Context::default();
    // First frame: egui lays out fonts lazily; run once so the second frame
    // produces the painted tessellation shapes.
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_scrollback(
                ui.painter(),
                rect,
                terminal.scrollback(),
                &view,
                metrics,
                false,
            );
        });
    });

    let output = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_scrollback(
                ui.painter(),
                rect,
                terminal.scrollback(),
                &view,
                metrics,
                false,
            );
        });
    });
    let mut text_colors: Vec<egui::Color32> = Vec::new();
    let mut underline_strokes = 0usize;
    for clipped in &output.shapes {
        match &clipped.shape {
            egui::Shape::Text(text) => text_colors.push(text.galley.job.sections[0].format.color),
            egui::Shape::LineSegment { stroke, .. } => {
                if stroke.width > 0.0 {
                    underline_strokes += 1;
                }
            }
            _ => {}
        }
    }
    // Red (ANSI 1) and bright green (ANSI 2 + bold -> 10) glyph runs.
    let red = terminal::pane_render::ansi_color(1);
    let bright_green = terminal::pane_render::ansi_color(10);
    assert!(
        text_colors.contains(&red),
        "red run must keep its color: {text_colors:?}"
    );
    assert!(
        text_colors.contains(&bright_green),
        "bold green run must keep its brightened color: {text_colors:?}"
    );
    assert!(
        !text_colors.iter().all(|color| *color
            == terminal::pane_render::resolve_color(
                terminal_core::Color::Default,
                terminal::pane_render::DEFAULT_FG,
                false
            )),
        "scrolled text must not be flat default-colored"
    );
    assert!(underline_strokes >= 1, "underline run keeps its underline");
}
