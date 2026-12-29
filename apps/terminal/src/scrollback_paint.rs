// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Rendering of the scrollback viewport (task 11, MP-8): paints the compact
//! `ScrollbackRing` window at a per-pane offset inside the pane rect, plus a
//! vertical scroll indicator. Scrolling never writes to the PTY or resizes
//! the pane; the caller only passes the current view state.
//!
//! Each ring line carries run-length encoded style runs (fg/bg/attrs), so the
//! scrollback window is painted with the same per-run colours, backgrounds,
//! reverse video, underline/strike and bold/hidden handling as the live grid
//! (`pane_render::flush_run`) — scrolling must not flatten styled text to
//! plain default-coloured text.

use eframe::egui;
use terminal_core::{Attrs, Color, ScrollbackLine, StyleRun};

use crate::pane_render::{resolve_color, CellMetrics, ACCENT, DEFAULT_BG, DEFAULT_FG, FOCUSED_BG};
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

/// Paint one compact ring line with its recorded style runs. `runs` are
/// run-length encoded one unit per base glyph, in step with `line.text`; each
/// run advances by one column per glyph plus one extra column for a wide
/// character, so wide glyphs land on the same columns as on the live grid.
fn paint_compact_line(
    painter: &egui::Painter,
    rect: egui::Rect,
    row: usize,
    line: &ScrollbackLine,
    metrics: CellMetrics,
    font: &egui::FontId,
) {
    let max_cols = metrics.grid_size(rect).1;
    let mut col = 0usize;
    let mut chars = line.text.chars().peekable();
    for run in &line.runs {
        let cells = run.len as usize;
        if cells == 0 {
            continue;
        }
        let mut text = String::new();
        let mut extra = 0usize;
        for _ in 0..cells {
            let Some(ch) = chars.next() else {
                break;
            };
            text.push(ch);
            if terminal_core::char_width(ch) == 2 {
                extra += 1;
            }
        }
        let span = text.chars().count().max(1) + extra;
        if col < max_cols && !text.is_empty() {
            paint_run(painter, rect, row, col, span, &text, run, metrics, font);
        }
        col += span;
    }
    // Defensive: any text beyond the recorded runs is painted in the default
    // style rather than dropped.
    if chars.peek().is_some() {
        let rest: String = chars.collect();
        let len = rest.chars().count();
        let style = StyleRun {
            len: len as u16,
            fg: Color::Default,
            bg: Color::Default,
            attrs: Attrs::default(),
        };
        paint_run(painter, rect, row, col, len, &rest, &style, metrics, font);
    }
}

/// Paint one styled run at `(row, col)` with `len` visual cells — the same
/// colour/attribute resolution as the live grid's `flush_run`.
#[allow(clippy::too_many_arguments)]
fn paint_run(
    painter: &egui::Painter,
    rect: egui::Rect,
    row: usize,
    col: usize,
    len: usize,
    text: &str,
    run: &StyleRun,
    metrics: CellMetrics,
    font: &egui::FontId,
) {
    let attrs = run.attrs;
    let fg = resolve_color(run.fg, DEFAULT_FG, attrs.bold);
    let bg = resolve_color(run.bg, DEFAULT_BG, false);
    let (fg, bg) = if attrs.reverse { (bg, fg) } else { (fg, bg) };
    let run_rect = egui::Rect::from_min_size(
        metrics.cell_pos(rect, row, col),
        egui::vec2(metrics.char_width * len as f32, metrics.line_height),
    );
    if bg != DEFAULT_BG || attrs.reverse {
        painter.rect_filled(run_rect, 0.0, bg);
    }
    if !text.is_empty() && !attrs.hidden {
        painter.text(run_rect.min, egui::Align2::LEFT_TOP, text, font.clone(), fg);
    }
    if attrs.underline {
        let y = run_rect.bottom() - 1.0;
        painter.line_segment(
            [
                egui::pos2(run_rect.left(), y),
                egui::pos2(run_rect.right(), y),
            ],
            egui::Stroke::new(1.0, fg),
        );
    }
    if attrs.strike {
        let y = run_rect.center().y;
        painter.line_segment(
            [
                egui::pos2(run_rect.left(), y),
                egui::pos2(run_rect.right(), y),
            ],
            egui::Stroke::new(1.0, fg),
        );
    }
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
