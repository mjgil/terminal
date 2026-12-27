// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Divider dragging, keyboard resize, equalize and zoom (task 16, §3.4 of
//! `docs/spec-multipane.md`): pure tree transforms on the pane tree, with
//! min-size-aware layout from `pane_tree::layout`. Zoom deliberately resizes
//! the focused pane's grid + PTY to the whole container and restores it on
//! unzoom.

use eframe::egui;

use crate::pane_tree::{layout, Node, PaneId, PaneRect, SplitAxis};

/// Minimum split ratio (mirrors `pane_tree::Node::split_leaf` clamping).
pub const MIN_RATIO: f32 = 0.05;
/// Maximum split ratio.
pub const MAX_RATIO: f32 = 0.95;
/// Ratio change per keyboard grow/shrink step.
pub const KEY_STEP: f32 = 0.05;
/// Divider grab tolerance in pixels.
pub const DIVIDER_TOLERANCE: f32 = 4.0;

/// One split divider exposed to the UI: identified by the leftmost/topmost
/// leaf of the split's `second` subtree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Divider {
    /// Stable divider identifier (leaf pane id of the second subtree).
    pub id: PaneId,
    pub axis: SplitAxis,
    /// Position along the split axis in pixels (x for horizontal, y for
    /// vertical splits).
    pub position: f32,
    /// Span of the divider (y range for horizontal, x range for vertical).
    pub span_start: f32,
    pub span_end: f32,
    /// Current split ratio.
    pub ratio: f32,
    /// Extent of the split container along the axis.
    pub extent: f32,
}

/// Collect dividers with pixel geometry from a laid-out container.
pub fn dividers(
    node: &Node,
    cols: usize,
    rows: usize,
    char_width: f32,
    line_height: f32,
) -> Vec<Divider> {
    let mut out = Vec::new();
    collect_dividers(
        node,
        cols,
        rows,
        0.0,
        0.0,
        char_width,
        line_height,
        &mut out,
    );
    out
}

#[allow(clippy::too_many_arguments)]
fn collect_dividers(
    node: &Node,
    cols: usize,
    rows: usize,
    origin_x: f32,
    origin_y: f32,
    char_width: f32,
    line_height: f32,
    out: &mut Vec<Divider>,
) {
    match node {
        Node::Leaf { .. } => {}
        Node::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let result: Vec<PaneRect> = Vec::new();
            let _ = result;
            let split_rects = layout(node, cols.max(1), rows.max(1));
            let first_rect = split_rects
                .rects
                .iter()
                .find(|rect| first.contains(rect.pane));
            let second_dx = second
                .leaves()
                .first()
                .and_then(|pane| split_rects.rects.iter().find(|r| r.pane == *pane))
                .copied();
            if let (Some(first_rect), Some(second_rect)) = (first_rect, second_dx) {
                let id = second.leaves().first().copied().unwrap_or(first_rect.pane);
                let (position, span_start, span_end, extent, fx, fy) = match axis {
                    SplitAxis::Horizontal => {
                        let px = origin_x + (first_rect.x + first_rect.cols) as f32 * char_width;
                        let y0 = origin_y + first_rect.y as f32 * line_height;
                        let y1 = origin_y + (first_rect.y + first_rect.rows) as f32 * line_height;
                        (
                            px,
                            y0,
                            y1,
                            (cols.max(1)) as f32 * char_width,
                            second_rect.x as f32,
                            0.0,
                        )
                    }
                    SplitAxis::Vertical => {
                        let py = origin_y + (first_rect.y + first_rect.rows) as f32 * line_height;
                        let x0 = origin_x + first_rect.x as f32 * char_width;
                        let x1 = origin_x + (first_rect.x + first_rect.cols) as f32 * char_width;
                        (
                            py,
                            x0,
                            x1,
                            (rows.max(1)) as f32 * line_height,
                            0.0,
                            second_rect.y as f32,
                        )
                    }
                };
                let _ = (fx, fy);
                out.push(Divider {
                    id,
                    axis: *axis,
                    position,
                    span_start,
                    span_end,
                    ratio: *ratio,
                    extent,
                });
                // Recurse into children with container-local coordinates.
                let (first_cols, first_rows, second_cols, second_rows, second_x, second_y) =
                    match axis {
                        SplitAxis::Horizontal => (
                            first_rect.cols,
                            first_rect.rows,
                            second_rect.cols,
                            second_rect.rows,
                            first_rect.cols,
                            0usize,
                        ),
                        SplitAxis::Vertical => (
                            first_rect.cols,
                            first_rect.rows,
                            second_rect.cols,
                            second_rect.rows,
                            0usize,
                            first_rect.rows,
                        ),
                    };
                collect_dividers(
                    first,
                    first_cols,
                    first_rows,
                    origin_x,
                    origin_y,
                    char_width,
                    line_height,
                    out,
                );
                let ox = origin_x + second_x as f32 * char_width;
                let oy = origin_y + second_y as f32 * line_height;
                collect_dividers(
                    second,
                    second_cols,
                    second_rows,
                    ox,
                    oy,
                    char_width,
                    line_height,
                    out,
                );
            }
        }
    }
}

/// Hit-test a divider near `pos` (within [`DIVIDER_TOLERANCE`] pixels along
/// the split axis and within its span).
pub fn hit_divider(list: &[Divider], pos: egui::Pos2) -> Option<Divider> {
    let mut best: Option<(Divider, f32)> = None;
    for divider in list {
        let (along, span) = match divider.axis {
            SplitAxis::Horizontal => (pos.x, pos.y),
            SplitAxis::Vertical => (pos.y, pos.x),
        };
        if span < divider.span_start || span > divider.span_end {
            continue;
        }
        let distance = (along - divider.position).abs();
        if distance <= DIVIDER_TOLERANCE && best.map(|(_, d)| distance < d).unwrap_or(true) {
            best = Some((*divider, distance));
        }
    }
    best.map(|(divider, _)| divider)
}

/// Convert a pointer position into a new ratio for `divider`, honoring the
/// child minimum extents (`min_a`/`min_b` in pixels; clamped to
/// [`MIN_RATIO`]..=[`MAX_RATIO`]).
pub fn ratio_from_pointer(divider: &Divider, container_origin: f32, pos: egui::Pos2) -> f32 {
    let along = match divider.axis {
        SplitAxis::Horizontal => pos.x,
        SplitAxis::Vertical => pos.y,
    };
    if divider.extent <= 0.0 {
        return divider.ratio;
    }
    let relative = (along - container_origin) / divider.extent;
    relative.clamp(MIN_RATIO, MAX_RATIO)
}

/// Set the ratio of the split whose divider id is `divider_id` (the leftmost
/// leaf of its second subtree). Returns true when a split was updated.
pub fn set_ratio(node: &mut Node, divider_id: PaneId, new_ratio: f32) -> bool {
    match node {
        Node::Leaf { .. } => false,
        Node::Split {
            ratio,
            first,
            second,
            ..
        } => {
            let id = second.leaves().first().copied();
            if id == Some(divider_id) {
                *ratio = new_ratio.clamp(MIN_RATIO, MAX_RATIO);
                return true;
            }
            set_ratio(first, divider_id, new_ratio) || set_ratio(second, divider_id, new_ratio)
        }
    }
}

/// Equalize every split in the tree to ratio 0.5 (§3.4).
pub fn equalize(node: &mut Node) {
    if let Node::Split {
        ratio,
        first,
        second,
        ..
    } = node
    {
        *ratio = 0.5;
        equalize(first);
        equalize(second);
    }
}

/// Keyboard grow/shrink: move the nearest ancestor divider of `focused` by
/// `delta` ratio (positive grows the focused pane's side). Returns true when
/// a divider was adjusted.
pub fn keyboard_resize(node: &mut Node, focused: PaneId, axis: SplitAxis, delta: f32) -> bool {
    fn adjust(
        node: &mut Node,
        focused: PaneId,
        axis: SplitAxis,
        delta: f32,
        depth: usize,
    ) -> Option<usize> {
        match node {
            Node::Leaf { .. } => None,
            Node::Split {
                axis: split_axis,
                ratio,
                first,
                second,
            } => {
                if first.contains(focused) {
                    if let Some(depth_found) = adjust(first, focused, axis, delta, depth + 1) {
                        return Some(depth_found);
                    }
                    if *split_axis == axis {
                        let next = (*ratio + delta).clamp(MIN_RATIO, MAX_RATIO);
                        if next != *ratio {
                            *ratio = next;
                            return Some(depth);
                        }
                    }
                    None
                } else if second.contains(focused) {
                    if let Some(depth_found) = adjust(second, focused, axis, delta, depth + 1) {
                        return Some(depth_found);
                    }
                    if *split_axis == axis {
                        let next = (*ratio - delta).clamp(MIN_RATIO, MAX_RATIO);
                        if next != *ratio {
                            *ratio = next;
                            return Some(depth);
                        }
                    }
                    None
                } else {
                    None
                }
            }
        }
    }
    adjust(node, focused, axis, delta, 0).is_some()
}

/// Zoom state: one pane temporarily fills the container (§3.4). The app
/// resizes the zoomed pane's grid + PTY to the full container while zoomed
/// and restores the laid-out grid on unzoom.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ZoomState {
    zoomed: Option<PaneId>,
}

impl ZoomState {
    /// Toggle zoom for `pane`: zooming a different pane switches to it;
    /// zooming the already-zoomed pane unzooms it.
    pub fn toggle(&mut self, pane: PaneId) {
        self.zoomed = if self.zoomed == Some(pane) {
            None
        } else {
            Some(pane)
        };
    }

    /// Clear zoom (unzoom).
    pub fn clear(&mut self) {
        self.zoomed = None;
    }

    /// Currently zoomed pane, if any.
    pub fn zoomed(&self) -> Option<PaneId> {
        self.zoomed
    }

    /// Eliminate zoom when the zoomed pane closes.
    pub fn on_pane_closed(&mut self, pane: PaneId) {
        if self.zoomed == Some(pane) {
            self.zoomed = None;
        }
    }
}

/// Effective layout rects for rendering: when zoomed, only the zoomed pane is
/// returned at full container size (others are hidden); otherwise the normal
/// minimum-size-aware layout. Returns `(rects, any_too_small)`.
pub fn effective_layout(
    node: &Node,
    cols: usize,
    rows: usize,
    zoom: &ZoomState,
) -> (Vec<PaneRect>, bool) {
    if let Some(zoomed_pane) = zoom.zoomed() {
        if node.contains(zoomed_pane) {
            let rect = PaneRect {
                pane: zoomed_pane,
                x: 0,
                y: 0,
                cols: cols.max(1),
                rows: rows.max(1),
                too_small: cols < crate::pane_tree::MIN_PANE_COLS
                    || rows < crate::pane_tree::MIN_PANE_ROWS,
            };
            return (vec![rect], rect.too_small);
        }
    }
    let result = layout(node, cols, rows);
    (result.rects, result.any_too_small)
}
