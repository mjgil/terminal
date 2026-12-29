// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Rendering of the scrollback viewport (task 11, MP-8): paints the compact
//! `ScrollbackRing` window at a per-pane offset inside the pane rect, plus a
//! vertical scroll indicator. Scrolling never writes to the PTY or resizes
//! the pane; the caller only passes the current view state.

use eframe::egui;
use terminal_core::ScrollbackLine;

use crate::pane_render::{CellMetrics, ACCENT, DEFAULT_BG, DEFAULT_FG, FOCUSED_BG};
use crate::scrollback_view::{is_scrolled, viewport_window, ScrollbackView};

/// Number of rows that fit in `rect` at `metrics`.
pub fn visible_rows(rect: egui::Rect, metrics: CellMetrics) -> usize {
    metrics.grid_size(rect).0
}

/// Paint the scrollback window of `ring` at `view`'s offset. Returns the
/// number of rows painted. When the view is at the live tail (`offset == 0`)
/// this paints nothing and returns 0 so the caller paints the live grid.
pub fn paint_scrollback(
    painter: &egui::Painter,
    rect: egui::Rect,
    ring: &terminal_core::ScrollbackRing,
    view: &ScrollbackView,
    metrics: CellMetrics,
    focused: bool,
) -> usize {
    if !is_scrolled(view, ring) {
        return 0;
    }
    let bg = if focused { FOCUSED_BG } else { DEFAULT_BG };
    painter.rect_filled(rect, 0.0, bg);
    let height = visible_rows(rect, metrics);
    let font = egui::FontId::monospace(metrics.line_height * 0.82);
    let window = viewport_window(ring, view.offset(), height);
    let mut painted = 0usize;
    for (row, line) in window.iter().enumerate() {
        paint_compact_line(painter, rect, row, line, metrics, &font);
        painted += 1;
    }
    paint_scroll_indicator(painter, rect, view.indicator(ring.len()), metrics);
    painted
}

fn paint_compact_line(
    painter: &egui::Painter,
    rect: egui::Rect,
    row: usize,
    line: &ScrollbackLine,
    metrics: CellMetrics,
    font: &egui::FontId,
) {
    let at = metrics.cell_pos(rect, row, 0);
    painter.text(
        at,
        egui::Align2::LEFT_TOP,
        &line.text,
        font.clone(),
        DEFAULT_FG,
    );
}

/// Vertical scroll indicator at the right edge: track plus thumb positioned by
/// the indicator fraction (`0.0` = live tail, `1.0` = oldest line).
pub fn paint_scroll_indicator(
    painter: &egui::Painter,
    rect: egui::Rect,
    fraction: f32,
    metrics: CellMetrics,
) {
    let track = egui::Rect::from_min_size(
        egui::pos2(rect.right() - metrics.char_width * 0.5, rect.top()),
        egui::vec2(metrics.char_width * 0.4, rect.height()),
    );
    painter.rect_filled(
        track,
        0.0,
        egui::Color32::from_rgba_unmultiplied(60, 64, 74, 180),
    );
    let thumb_height = (track.height() * 0.2).max(8.0);
    let thumb_top = track.top() + fraction.clamp(0.0, 1.0) * (track.height() - thumb_height);
    let thumb = egui::Rect::from_min_size(
        egui::pos2(track.left(), thumb_top),
        egui::vec2(track.width(), thumb_height),
    );
    painter.rect_filled(thumb, 2.0, ACCENT);
}
