// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Focus navigation and input-routing math (task 12, MP-4/§3.3/§3.6 of
//! `docs/spec-multipane.md`): pane hit-testing, geometric directional
//! navigation with deterministic tie-breaking, next/previous pane cycling
//! with configurable wrap, keyboard routing to the focused pane only, and
//! mouse-wheel routing to the pane under the pointer (scrollback unless the
//! app is mouse-reporting).

use eframe::egui;

use crate::pane_tree::PaneId;

/// Focus configuration (per app).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusConfig {
    /// Focus the pane under the mouse pointer without a click (off by
    /// default, §3.3).
    pub focus_follows_mouse: bool,
    /// Wrap next/previous pane cycling at the ends (default true).
    pub focus_wrap: bool,
}

impl Default for FocusConfig {
    fn default() -> Self {
        Self {
            focus_follows_mouse: false,
            focus_wrap: true,
        }
    }
}

/// Direction for directional focus navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// Where a keyboard event goes: only the focused pane (MP-4/§3.6).
pub fn route_key(focused: PaneId) -> PaneId {
    focused
}

/// Where a mouse-wheel event over `pointer_pane` goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelTarget {
    /// Scroll that pane's scrollback viewport (no PTY write).
    Scrollback(PaneId),
    /// The pane's app is mouse-reporting: encode a wheel event for its PTY.
    Pty(PaneId),
}

/// Route a wheel event to the pane under the pointer. When that pane's
/// terminal has mouse reporting enabled (`?9/?1000/?1002/?1003`) the wheel is
/// sent to its PTY; otherwise it scrolls that pane's scrollback viewport.
/// The focused pane is irrelevant for wheel routing (§3.6).
pub fn route_wheel(pointer_pane: PaneId, mouse_reporting: bool) -> WheelTarget {
    if mouse_reporting {
        WheelTarget::Pty(pointer_pane)
    } else {
        WheelTarget::Scrollback(pointer_pane)
    }
}

/// Return the pane containing `pos`, if any.
pub fn hit_test(rects: &[(PaneId, egui::Rect)], pos: egui::Pos2) -> Option<PaneId> {
    rects
        .iter()
        .find(|(_, rect)| rect.contains(pos))
        .map(|(pane, _)| *pane)
}

fn center(rect: &egui::Rect) -> egui::Pos2 {
    rect.center()
}

/// Directional focus: the geometrically nearest pane in `direction` by rect
/// centers; ties break by smaller distance then layout order.
pub fn directional(
    rects: &[(PaneId, egui::Rect)],
    current: PaneId,
    direction: Direction,
) -> Option<PaneId> {
    let current_rect = rects
        .iter()
        .find(|(pane, _)| *pane == current)
        .map(|(_, rect)| *rect)?;
    let from = center(&current_rect);
    let mut best: Option<(PaneId, f32, usize)> = None;
    for (order, (pane, rect)) in rects.iter().enumerate() {
        if *pane == current {
            continue;
        }
        let to = center(rect);
        let in_direction = match direction {
            Direction::Left => to.x < from.x,
            Direction::Right => to.x > from.x,
            Direction::Up => to.y < from.y,
            Direction::Down => to.y > from.y,
        };
        if !in_direction {
            continue;
        }
        let distance = (to - from).length();
        let replace = match best {
            None => true,
            Some((_, best_distance, best_order)) => {
                distance < best_distance || (distance == best_distance && order < best_order)
            }
        };
        if replace {
            best = Some((*pane, distance, order));
        }
    }
    best.map(|(pane, _, _)| pane)
}

/// Next/previous pane in depth-first layout order (left-to-right,
/// top-to-bottom). With `wrap == false`, returns `current` at the ends.
pub fn cycle(rects: &[(PaneId, egui::Rect)], current: PaneId, forward: bool, wrap: bool) -> PaneId {
    let count = rects.len();
    if count == 0 {
        return current;
    }
    let Some(index) = rects.iter().position(|(pane, _)| *pane == current) else {
        return rects[0].0;
    };
    if forward {
        if index + 1 < count {
            rects[index + 1].0
        } else if wrap {
            rects[0].0
        } else {
            current
        }
    } else if index > 0 {
        rects[index - 1].0
    } else if wrap {
        rects[count - 1].0
    } else {
        current
    }
}

/// Apply hover focus: when `config.focus_follows_mouse` is true and the
/// pointer is over `hovered`, return that pane; otherwise return `focused`.
pub fn hover_focus(config: FocusConfig, focused: PaneId, hovered: Option<PaneId>) -> PaneId {
    if config.focus_follows_mouse {
        hovered.unwrap_or(focused)
    } else {
        focused
    }
}

/// Convert a wheel event into a mouse-reporting button code: wheel up (64)
/// or wheel down (65) as used by xterm/SGR/urxvt encodings.
pub fn wheel_button_code(up: bool) -> u8 {
    if up {
        64
    } else {
        65
    }
}
