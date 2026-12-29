// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Multi-pane rendering helpers (task 10): tab bar layout, pane pixel rects
//! from the layout tree, per-pane grid painting from borrowed cells, focus
//! border/accent and pane title/cwd display. Pure geometry functions live
//! here so they can be unit-tested headlessly with an `egui::Context`.

use eframe::egui;
use terminal_core::{Attrs, Color, Terminal, CONTINUATION};

use crate::pane_tree::{PaneId, PaneRect};
use crate::selection::{selection_spans, Selection};

/// Height of the tab bar in points.
pub const TAB_BAR_HEIGHT: f32 = 24.0;
/// Cell metrics used to convert laid-out pixel rects to grid sizes (MP-5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellMetrics {
    pub char_width: f32,
    pub line_height: f32,
    pub padding: f32,
}

impl Default for CellMetrics {
    fn default() -> Self {
        Self {
            char_width: 8.4,
            line_height: 17.0,
            padding: 2.0,
        }
    }
}

/// One tab bar entry.
#[derive(Debug, Clone, PartialEq)]
pub struct TabItem {
    pub title: String,
    pub active: bool,
}

/// Horizontal extent of tab `index` in a bar of `total` points.
pub fn tab_rect(bar: egui::Rect, count: usize, index: usize) -> egui::Rect {
    if count == 0 {
        return bar;
    }
    let width = (bar.width() / count as f32).max(1.0);
    let left = bar.left() + width * index as f32;
    egui::Rect::from_min_size(egui::pos2(left, bar.top()), egui::vec2(width, bar.height()))
}

/// Convert a cell-aligned pane rect from the layout tree into pixel space.
pub fn pane_pixel_rect(container: egui::Rect, rect: PaneRect, metrics: CellMetrics) -> egui::Rect {
    let cell = metrics.cell_extent();
    let min = egui::pos2(
        container.left() + rect.x as f32 * cell.x,
        container.top() + rect.y as f32 * cell.y,
    );
    egui::Rect::from_min_size(
        min,
        egui::vec2(rect.cols as f32 * cell.x, rect.rows as f32 * cell.y),
    )
}

impl CellMetrics {
    /// Pixel size of one cell including the inner padding.
    pub fn cell_extent(&self) -> egui::Vec2 {
        egui::vec2(self.char_width, self.line_height)
    }

    /// Grid size `(rows, cols)` of a laid-out pane pixel rect (MP-5; min 1×1).
    pub fn grid_size(&self, rect: egui::Rect) -> (usize, usize) {
        let usable = (rect.size() - egui::vec2(self.padding * 2.0, self.padding * 2.0))
            .max(egui::Vec2::ZERO);
        let rows = ((usable.y / self.line_height).floor() as usize).max(1);
        let cols = ((usable.x / self.char_width).floor() as usize).max(1);
        (rows, cols)
    }

    /// Pixel position of cell `(row, col)` inside a pane rect.
    pub fn cell_pos(&self, rect: egui::Rect, row: usize, col: usize) -> egui::Pos2 {
        egui::pos2(
            rect.left() + self.padding + col as f32 * self.char_width,
            rect.top() + self.padding + row as f32 * self.line_height,
        )
    }
}

/// Paint the tab bar: one segment per tab, active tab highlighted.
pub fn paint_tab_bar(painter: &egui::Painter, bar: egui::Rect, tabs: &[TabItem]) {
    painter.rect_filled(bar, 0.0, egui::Color32::from_rgb(28, 30, 36));
    let font = egui::FontId::proportional(12.0);
    for (index, tab) in tabs.iter().enumerate() {
        let rect = tab_rect(bar, tabs.len(), index);
        let bg = if tab.active {
            egui::Color32::from_rgb(52, 58, 70)
        } else {
            egui::Color32::from_rgb(34, 37, 44)
        };
        painter.rect_filled(rect.shrink2(egui::vec2(1.0, 2.0)), 2.0, bg);
        if tab.active {
            let underline = egui::Rect::from_min_size(
                egui::pos2(rect.left() + 4.0, rect.bottom() - 2.0),
                egui::vec2((rect.width() - 8.0).max(1.0), 2.0),
            );
            painter.rect_filled(underline, 0.0, ACCENT);
        }
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            &tab.title,
            font.clone(),
            if tab.active {
                egui::Color32::from_rgb(235, 238, 245)
            } else {
                egui::Color32::from_rgb(160, 166, 178)
            },
        );
    }
}

pub const DEFAULT_FG: egui::Color32 = egui::Color32::from_rgb(220, 220, 220);
pub const DEFAULT_BG: egui::Color32 = egui::Color32::from_rgb(18, 20, 24);
pub const ACCENT: egui::Color32 = egui::Color32::from_rgb(96, 165, 250);
pub const SELECTION_BG: egui::Color32 = egui::Color32::from_rgba_premultiplied(41, 71, 108, 110);

/// Paint a focus border around the active pane.
pub fn paint_focus_border(painter: &egui::Painter, rect: egui::Rect, focused: bool) {
    let stroke = if focused {
        egui::Stroke::new(2.0, ACCENT)
    } else {
        egui::Stroke::new(1.0, egui::Color32::from_rgb(48, 52, 62))
    };
    painter.rect_stroke(rect.shrink(0.5), 0.0, stroke);
}

/// Paint one pane's grid from borrowed cells (no full-grid clones), the cursor
/// and an optional title/cwd line. Returns the number of glyphs painted.
pub fn paint_pane(
    painter: &egui::Painter,
    rect: egui::Rect,
    terminal: &Terminal,
    metrics: CellMetrics,
    focused: bool,
    header: Option<&str>,
) -> usize {
    let mut scratch = crate::render_scratch::RenderScratch::new();
    paint_pane_with_scratch_selection(
        painter,
        rect,
        terminal,
        metrics,
        focused,
        header,
        None,
        true,
        &mut scratch,
    )
}

/// Paint one pane including its active text selection highlight.
#[allow(clippy::too_many_arguments)]
pub fn paint_pane_selected(
    painter: &egui::Painter,
    rect: egui::Rect,
    terminal: &Terminal,
    metrics: CellMetrics,
    focused: bool,
    header: Option<&str>,
    selection: Option<&Selection>,
) -> usize {
    paint_pane_selected_with_border(
        painter, rect, terminal, metrics, focused, header, selection, true,
    )
}

/// Paint one pane including its active selection highlight, optionally
/// drawing the pane focus border. Single-pane views pass `false` so the
/// terminal content is not boxed in.
#[allow(clippy::too_many_arguments)]
pub fn paint_pane_selected_with_border(
    painter: &egui::Painter,
    rect: egui::Rect,
    terminal: &Terminal,
    metrics: CellMetrics,
    focused: bool,
    header: Option<&str>,
    selection: Option<&Selection>,
    show_focus_border: bool,
) -> usize {
    let mut scratch = crate::render_scratch::RenderScratch::new();
    paint_pane_with_scratch_selection(
        painter,
        rect,
        terminal,
        metrics,
        focused,
        header,
        selection,
        show_focus_border,
        &mut scratch,
    )
}

/// Paint the translucent highlight for `selection` over a pane's live grid.
/// Returns the number of row-span rectangles painted.
pub fn paint_selection(
    painter: &egui::Painter,
    rect: egui::Rect,
    terminal: &Terminal,
    selection: &Selection,
    metrics: CellMetrics,
) -> usize {
    let (max_rows, max_cols) = metrics.grid_size(rect);
    let mut painted = 0usize;
    for (row, first, last) in selection_spans(terminal, selection) {
        if row >= max_rows || first >= max_cols {
            continue;
        }
        let last = last.min(max_cols - 1);
        if first > last {
            continue;
        }
        let min = metrics.cell_pos(rect, row, first);
        let span = egui::Rect::from_min_size(
            min,
            egui::vec2(
                metrics.char_width * (last - first + 1) as f32,
                metrics.line_height,
            ),
        );
        painter.rect_filled(span, 0.0, SELECTION_BG);
        painted += 1;
    }
    painted
}

#[allow(clippy::too_many_arguments)]
fn flush_run(
    painter: &egui::Painter,
    scratch: &mut crate::render_scratch::RenderScratch,
    rect: egui::Rect,
    metrics: CellMetrics,
    font: &egui::FontId,
    row: usize,
    start: usize,
    end: usize,
    style: (Color, Color, Attrs),
    non_space: usize,
    painted: &mut usize,
) {
    let len = end.saturating_sub(start);
    if len == 0 {
        return;
    }
    let attrs = style.2;
    let fg = resolve_color(style.0, DEFAULT_FG, attrs.bold);
    let bg = resolve_color(style.1, DEFAULT_BG, false);
    let (fg, bg) = if attrs.reverse { (bg, fg) } else { (fg, bg) };
    let run_rect = egui::Rect::from_min_size(
        metrics.cell_pos(rect, row, start),
        egui::vec2(metrics.char_width * len as f32, metrics.line_height),
    );
    if bg != DEFAULT_BG || attrs.reverse {
        painter.rect_filled(run_rect, 0.0, bg);
    }
    if non_space > 0 && !attrs.hidden {
        let at = metrics.cell_pos(rect, row, start);
        painter.text(
            at,
            egui::Align2::LEFT_TOP,
            &scratch.run_text,
            font.clone(),
            fg,
        );
        *painted += non_space;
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
    scratch.run_text.clear();
}

/// Paint one pane's grid using reusable row-run buffers (MEM-5): cells are
/// borrowed row by row, grouped into same-style runs written into the reused
/// `scratch.run_text` buffer and laid out once per run (not once per cell).
/// Returns the number of glyphs painted.
pub fn paint_pane_with_scratch(
    painter: &egui::Painter,
    rect: egui::Rect,
    terminal: &Terminal,
    metrics: CellMetrics,
    focused: bool,
    header: Option<&str>,
    scratch: &mut crate::render_scratch::RenderScratch,
) -> usize {
    paint_pane_with_scratch_selection(
        painter, rect, terminal, metrics, focused, header, None, true, scratch,
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_pane_with_scratch_selection(
    painter: &egui::Painter,
    rect: egui::Rect,
    terminal: &Terminal,
    metrics: CellMetrics,
    focused: bool,
    header: Option<&str>,
    selection: Option<&Selection>,
    show_focus_border: bool,
    scratch: &mut crate::render_scratch::RenderScratch,
) -> usize {
    painter.rect_filled(rect, 0.0, DEFAULT_BG);
    let font = egui::FontId::monospace(metrics.line_height * 0.82);
    let mut painted = 0usize;
    let rows = terminal.rows().min(metrics.grid_size(rect).0);
    let cols = terminal.cols().min(metrics.grid_size(rect).1);
    for row in 0..rows {
        let mut run_start = 0usize;
        let mut run_style: Option<(Color, Color, Attrs)> = None;
        let mut run_non_space = 0usize;
        for col in 0..cols {
            let Some(cell) = terminal.cell(row, col) else {
                continue;
            };
            if cell.ch == CONTINUATION {
                continue;
            }
            let style = (cell.fg, cell.bg, cell.attrs);
            if run_style != Some(style) {
                if let Some(previous) = run_style {
                    flush_run(
                        painter,
                        scratch,
                        rect,
                        metrics,
                        &font,
                        row,
                        run_start,
                        col,
                        previous,
                        run_non_space,
                        &mut painted,
                    );
                    run_non_space = 0;
                }
                run_style = Some(style);
                run_start = col;
            }
            if cell.ch != ' ' {
                run_non_space += 1;
            }
            scratch.run_text.push(cell.ch);
        }
        if let Some(style) = run_style {
            flush_run(
                painter,
                scratch,
                rect,
                metrics,
                &font,
                row,
                run_start,
                cols,
                style,
                run_non_space,
                &mut painted,
            );
        }
    }
    if let Some(selection) = selection {
        paint_selection(painter, rect, terminal, selection, metrics);
    }
    if focused {
        let (row, col) = terminal.cursor();
        let cursor_at = metrics.cell_pos(rect, row, col);
        let cursor = egui::Rect::from_min_size(
            cursor_at,
            egui::vec2(metrics.char_width, metrics.line_height),
        );
        painter.rect_filled(
            cursor,
            0.0,
            egui::Color32::from_rgba_unmultiplied(200, 220, 255, 90),
        );
    }
    if show_focus_border {
        paint_focus_border(painter, rect, focused);
    }
    if let Some(header) = header {
        let strip =
            egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), metrics.line_height));
        painter.rect_filled(
            strip,
            0.0,
            egui::Color32::from_rgba_unmultiplied(10, 12, 16, 200),
        );
        painter.text(
            egui::pos2(strip.left() + 4.0, strip.center().y),
            egui::Align2::LEFT_CENTER,
            header,
            egui::FontId::proportional(11.0),
            egui::Color32::from_rgb(190, 196, 208),
        );
    }
    painted
}

/// Pane header text: title (OSC 0/2) or cwd when known, plus focus marker.
pub fn pane_header(index: usize, title: Option<&str>, focused: bool) -> String {
    let label = title.unwrap_or("shell");
    if focused {
        format!("[{index}] {label} *")
    } else {
        format!("[{index}] {label}")
    }
}

/// xterm's 16 ANSI colours, the 6x6x6 colour cube (16-231) and the 24-step
/// grayscale ramp (232-255).
pub fn ansi_color(index: u8) -> egui::Color32 {
    const ANIS: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 0, 0),
        (0, 205, 0),
        (205, 205, 0),
        (0, 0, 238),
        (205, 0, 205),
        (0, 205, 205),
        (229, 229, 229),
        (127, 127, 127),
        (255, 0, 0),
        (0, 255, 0),
        (255, 255, 0),
        (92, 92, 255),
        (255, 0, 255),
        (0, 255, 255),
        (255, 255, 255),
    ];
    match index {
        0..=15 => {
            let (r, g, b) = ANIS[index as usize];
            egui::Color32::from_rgb(r, g, b)
        }
        16..=231 => {
            let i = index - 16;
            let steps = [0u8, 95, 135, 175, 215, 255];
            let r = steps[(i / 36) as usize];
            let g = steps[((i / 6) % 6) as usize];
            let b = steps[(i % 6) as usize];
            egui::Color32::from_rgb(r, g, b)
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            egui::Color32::from_gray(level)
        }
    }
}

/// Resolve a terminal colour to an egui colour (bold brightens base colours).
pub fn resolve_color(color: Color, default: egui::Color32, bold: bool) -> egui::Color32 {
    match color {
        Color::Default => default,
        Color::Indexed(index) => {
            let index = if bold && index < 8 { index + 8 } else { index };
            ansi_color(index)
        }
        Color::Rgb(r, g, b) => egui::Color32::from_rgb(r, g, b),
    }
}

/// Pane ids laid out inside `container` as pixel rects (in layout order).
pub fn pane_rects(
    container: egui::Rect,
    node: &crate::pane_tree::Node,
    metrics: CellMetrics,
) -> Vec<(PaneId, egui::Rect, bool)> {
    let cols = ((container.width() / metrics.char_width).floor() as usize).max(1);
    let rows = ((container.height() / metrics.line_height).floor() as usize).max(1);
    let result = crate::pane_tree::layout(node, cols, rows);
    result
        .rects
        .into_iter()
        .map(|rect| {
            (
                rect.pane,
                pane_pixel_rect(container, rect, metrics),
                rect.too_small,
            )
        })
        .collect()
}
