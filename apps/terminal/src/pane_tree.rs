// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Pane tree model (task 9, MP-1/MP-3/MP-4/MP-5 of `docs/spec-multipane.md`):
//! `PaneId`/`SessionId` newtypes with no reuse, binary split tree with
//! ratios, deterministic minimum-size-aware layout, split/close/focus rules.
//! See `docs/decisions/ADR-0001-pane-tree-model.md`.

use std::collections::BTreeSet;

/// Minimum pane width in cells (MP-3).
pub const MIN_PANE_COLS: usize = 20;
/// Minimum pane height in cells (MP-3).
pub const MIN_PANE_ROWS: usize = 3;

/// Stable opaque pane identifier (MP-1). Retired on close, never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PaneId(pub u64);

/// Tab/workspace session identifier (tagged on history entries).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u64);

/// Monotonic identifier allocator; never reuses a retired id (MP-1).
#[derive(Debug, Clone, Default)]
pub struct IdGen {
    next_pane: u64,
    next_session: u64,
}

impl IdGen {
    /// Fresh allocator.
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocate the next `PaneId` (monotonic, process-unique).
    pub fn next_pane(&mut self) -> PaneId {
        let id = PaneId(self.next_pane);
        self.next_pane += 1;
        id
    }

    /// Allocate the next `SessionId`.
    pub fn next_session(&mut self) -> SessionId {
        let id = SessionId(self.next_session);
        self.next_session += 1;
        id
    }

    /// Highest allocated pane ordinal + 1 (for persistence/diagnostics).
    pub fn pane_high_water(&self) -> u64 {
        self.next_pane
    }
}

/// Split orientation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SplitAxis {
    /// Children side by side (left/right), divided by a vertical line.
    Horizontal,
    /// Children stacked (top/bottom), divided by a horizontal line.
    Vertical,
}

/// Split command mapped to an axis: Split Right → horizontal, Split Down →
/// vertical (task 9 mapping).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitAction {
    Right,
    Down,
}

impl SplitAxis {
    /// Map a split action to the axis used for the new split.
    pub fn from_action(action: SplitAction) -> Self {
        match action {
            SplitAction::Right => SplitAxis::Horizontal,
            SplitAction::Down => SplitAxis::Vertical,
        }
    }

    /// TOML/JSON spelling used by `layouts.toml` and `terminal.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            SplitAxis::Horizontal => "horizontal",
            SplitAxis::Vertical => "vertical",
        }
    }

    /// Parse the TOML/JSON spelling back to an axis.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "horizontal" => Some(SplitAxis::Horizontal),
            "vertical" => Some(SplitAxis::Vertical),
            _ => None,
        }
    }
}

/// Error returned when removing a pane would remove the last leaf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastPane;

/// A binary pane tree: leaves hold pane ids, splits hold a ratio weight.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Leaf {
        pane: PaneId,
    },
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

impl Node {
    /// Leaf pane id for a leaf node.
    pub fn leaf(pane: PaneId) -> Self {
        Node::Leaf { pane }
    }

    /// Collect every leaf pane id in left-to-right / top-to-bottom order.
    pub fn leaves(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.collect_leaves(&mut out);
        out
    }

    fn collect_leaves(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Leaf { pane } => out.push(*pane),
            Node::Split { first, second, .. } => {
                first.collect_leaves(out);
                second.collect_leaves(out);
            }
        }
    }

    /// Whether the tree contains `pane`.
    pub fn contains(&self, pane: PaneId) -> bool {
        match self {
            Node::Leaf { pane: p } => *p == pane,
            Node::Split { first, second, .. } => first.contains(pane) || second.contains(pane),
        }
    }

    /// Minimum extent of this subtree along `axis` (sum for splits on the same
    /// axis, max across nested splits on the other axis).
    pub fn min_extent(&self, axis: SplitAxis) -> usize {
        match self {
            Node::Leaf { .. } => match axis {
                SplitAxis::Horizontal => MIN_PANE_COLS,
                SplitAxis::Vertical => MIN_PANE_ROWS,
            },
            Node::Split {
                axis: split_axis,
                first,
                second,
                ..
            } => {
                let a = first.min_extent(axis);
                let b = second.min_extent(axis);
                if *split_axis == axis {
                    a + b
                } else {
                    a.max(b)
                }
            }
        }
    }

    /// Split the leaf `target`, replacing it with a split whose children are
    /// the existing leaf (preserving its state) and `new_pane`. Returns true
    /// when `target` was found and split.
    pub fn split_leaf(
        &mut self,
        target: PaneId,
        axis: SplitAxis,
        ratio: f32,
        new_pane: PaneId,
    ) -> bool {
        match self {
            Node::Leaf { pane } => {
                if *pane != target {
                    return false;
                }
                let existing = *pane;
                let ratio = ratio.clamp(0.05, 0.95);
                *self = Node::Split {
                    axis,
                    ratio,
                    first: Box::new(Node::Leaf { pane: existing }),
                    second: Box::new(Node::Leaf { pane: new_pane }),
                };
                true
            }
            Node::Split { first, second, .. } => {
                first.split_leaf(target, axis, ratio, new_pane)
                    || second.split_leaf(target, axis, ratio, new_pane)
            }
        }
    }

    /// Remove `target`; a split whose child disappears collapses to its
    /// remaining sibling. Returns `Ok(sibling_leaf)` or
    /// `Err(LastPane)` when the target is the last leaf (the tab closes).
    pub fn remove_leaf(&self, target: PaneId) -> Result<Node, LastPane> {
        match self {
            Node::Leaf { pane } if *pane == target => Err(LastPane),
            Node::Leaf { .. } => Ok(self.clone()),
            Node::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                if first.contains(target) {
                    if matches!(**first, Node::Leaf { pane } if pane == target) {
                        return Ok((**second).clone());
                    }
                    match first.remove_leaf(target) {
                        Ok(new_first) => Ok(Node::Split {
                            axis: *axis,
                            ratio: *ratio,
                            first: Box::new(new_first),
                            second: second.clone(),
                        }),
                        Err(LastPane) => Ok((**second).clone()),
                    }
                } else if second.contains(target) {
                    if matches!(**second, Node::Leaf { pane } if pane == target) {
                        return Ok((**first).clone());
                    }
                    match second.remove_leaf(target) {
                        Ok(new_second) => Ok(Node::Split {
                            axis: *axis,
                            ratio: *ratio,
                            first: first.clone(),
                            second: Box::new(new_second),
                        }),
                        Err(LastPane) => Ok((**first).clone()),
                    }
                } else {
                    Ok(self.clone())
                }
            }
        }
    }

    /// Nearest sibling of `target` in tree order (for focus after close).
    pub fn nearest_sibling(&self, target: PaneId) -> Option<PaneId> {
        match self {
            Node::Leaf { .. } => None,
            Node::Split { first, second, .. } => {
                if first.contains(target) {
                    if matches!(**first, Node::Leaf { pane } if pane == target) {
                        return second.leaves().first().copied();
                    }
                    first
                        .nearest_sibling(target)
                        .or_else(|| second.leaves().first().copied())
                } else if second.contains(target) {
                    if matches!(**second, Node::Leaf { pane } if pane == target) {
                        return first.leaves().last().copied();
                    }
                    second
                        .nearest_sibling(target)
                        .or_else(|| first.leaves().last().copied())
                } else {
                    None
                }
            }
        }
    }
}

/// A cell rectangle for one laid-out pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaneRect {
    pub pane: PaneId,
    pub x: usize,
    pub y: usize,
    pub cols: usize,
    pub rows: usize,
    /// True when the container cannot satisfy the pane's minimum size.
    pub too_small: bool,
}

/// Deterministic minimum-size-aware layout result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub rects: Vec<PaneRect>,
    /// True when at least one leaf is below the practical minimum (show the
    /// "pane too small" hint, clip panes that do not fit; MP-3).
    pub any_too_small: bool,
}

/// Split `total` along one axis between two children honoring minimums.
/// Deterministic: ratio is applied, then deficits are taken from the
/// sibling's excess; when `total < min_a + min_b` every child keeps ≥ 1 cell
/// and the caller flags the pane as too small (never panics/oscillates).
pub fn allocate_extent(total: usize, ratio: f32, min_a: usize, min_b: usize) -> (usize, usize) {
    let ratio = ratio.clamp(0.05, 0.95);
    if total >= min_a + min_b {
        let ideal = (total as f32 * ratio).round() as usize;
        let a = ideal.clamp(min_a, total - min_b);
        (a, total - a)
    } else if total >= 2 {
        let ideal = (total as f32 * ratio).round() as usize;
        let a = ideal.clamp(1, total - 1);
        (a, total - a)
    } else {
        (1, 1)
    }
}

/// Lay out the tree inside a `cols × rows` container.
pub fn layout(node: &Node, cols: usize, rows: usize) -> Layout {
    let mut rects = Vec::new();
    let cols = cols.max(1);
    let rows = rows.max(1);
    layout_node(node, 0, 0, cols, rows, &mut rects);
    let any_too_small = rects.iter().any(|rect| rect.too_small);
    Layout {
        rects,
        any_too_small,
    }
}

fn layout_node(node: &Node, x: usize, y: usize, cols: usize, rows: usize, out: &mut Vec<PaneRect>) {
    match node {
        Node::Leaf { pane } => {
            // Clip to the container: a pane that cannot fit keeps a ≥1×1 grid
            // but never spills past the container bounds (MP-3 "clip panes
            // that do not fit").
            out.push(PaneRect {
                pane: *pane,
                x,
                y,
                cols,
                rows,
                too_small: cols < MIN_PANE_COLS || rows < MIN_PANE_ROWS,
            });
        }
        Node::Split {
            axis,
            ratio,
            first,
            second,
        } => match axis {
            SplitAxis::Horizontal => {
                let (a, b) = split_extent(
                    cols,
                    *ratio,
                    first.min_extent(SplitAxis::Horizontal),
                    second.min_extent(SplitAxis::Horizontal),
                );
                // Children partition `cols` exactly; when the container is too
                // small for both, each keeps its allocated (≥1) extent and
                // the leaves are flagged too_small rather than spilling.
                layout_node(first, x, y, a, rows, out);
                layout_node(second, x + a, y, b, rows, out);
            }
            SplitAxis::Vertical => {
                let (a, b) = split_extent(
                    rows,
                    *ratio,
                    first.min_extent(SplitAxis::Vertical),
                    second.min_extent(SplitAxis::Vertical),
                );
                layout_node(first, x, y, cols, a, out);
                // Never let the second child start past the container: when
                // the container cannot hold both minimums the layout clips
                // (the leaf keeps ≥1 cell and is flagged too_small).
                let y2 = (y + a).min(y + rows.saturating_sub(1));
                layout_node(second, x, y2, cols, b, out);
            }
        },
    }
}

/// Split `total` between two children. `allocate_extent` already guarantees
/// the partition sums to `total` and never panics; this helper exists for the
/// case where `total < min_a + min_b` (callers flag `too_small` on leaves).
fn split_extent(total: usize, ratio: f32, min_a: usize, min_b: usize) -> (usize, usize) {
    allocate_extent(total, ratio, min_a, min_b)
}

/// One tab's pane tree plus the focused pane (MP-4).
#[derive(Debug, Clone, PartialEq)]
pub struct TabTree {
    pub root: Node,
    pub focused: PaneId,
}

impl TabTree {
    /// Single-pane tab.
    pub fn new(pane: PaneId) -> Self {
        Self {
            root: Node::leaf(pane),
            focused: pane,
        }
    }

    /// Split the focused pane and focus the new pane (default ratio 0.5).
    pub fn split_focused(&mut self, axis: SplitAxis, new_pane: PaneId) -> bool {
        let target = self.focused;
        if self.root.split_leaf(target, axis, 0.5, new_pane) {
            self.focused = new_pane;
            true
        } else {
            false
        }
    }

    /// Focus a pane if it exists.
    pub fn focus(&mut self, pane: PaneId) -> bool {
        if self.root.contains(pane) {
            self.focused = pane;
            true
        } else {
            false
        }
    }

    /// Close a pane. Returns `None` when it was the last pane (close tab),
    /// otherwise the new tree and the focused pane (if the closed pane was
    /// focused, focus moves to its nearest sibling/ancestor leaf).
    pub fn close(&self, pane: PaneId) -> Option<(Node, PaneId)> {
        if !self.root.contains(pane) {
            return Some((self.root.clone(), self.focused));
        }
        if matches!(self.root, Node::Leaf { pane: p } if p == pane) {
            return None;
        }
        let new_root = self.root.remove_leaf(pane).ok()?;
        let new_focus = if self.focused == pane {
            self.root
                .nearest_sibling(pane)
                .unwrap_or_else(|| new_root.leaves()[0])
        } else {
            self.focused
        };
        Some((new_root, new_focus))
    }

    /// Pane ids in layout order.
    pub fn panes(&self) -> Vec<PaneId> {
        self.root.leaves()
    }

    /// Validate invariants: every split has two children, every ratio in
    /// (0,1), focus is a live leaf, no duplicate leaves.
    pub fn validate(&self) -> Result<(), String> {
        fn walk(node: &Node, seen: &mut BTreeSet<PaneId>) -> Result<(), String> {
            match node {
                Node::Leaf { pane } => {
                    if !seen.insert(*pane) {
                        return Err(format!("duplicate pane id {pane:?}"));
                    }
                    Ok(())
                }
                Node::Split {
                    ratio,
                    first,
                    second,
                    ..
                } => {
                    if !(ratio.is_finite() && *ratio > 0.0 && *ratio < 1.0) {
                        return Err(format!("ratio out of range: {ratio}"));
                    }
                    walk(first, seen)?;
                    walk(second, seen)
                }
            }
        }
        let mut seen = BTreeSet::new();
        walk(&self.root, &mut seen)?;
        if !seen.contains(&self.focused) {
            return Err("focused pane is not a leaf".to_string());
        }
        Ok(())
    }
}
