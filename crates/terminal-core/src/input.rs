// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Bracketed paste framing and mouse-report encoding helpers (task 5).
//! Pure functions over mode state so the app can encode input without
//! duplicating protocol rules.

use crate::modes::{Modes, MouseEncoding, MouseMode};

/// Wrap pasted text in bracketed-paste markers when `?2004` is active.
pub fn frame_paste(modes: &Modes, text: &str) -> Vec<u8> {
    if !modes.bracketed_paste {
        return text.as_bytes().to_vec();
    }
    let mut out = Vec::with_capacity(text.len() + 12);
    out.extend_from_slice(b"\x1b[200~");
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(b"\x1b[201~");
    out
}

/// Kind of mouse event to encode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEventKind {
    Press,
    Release,
    Drag,
    Motion,
}

/// One mouse event in zero-based cell coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseEvent {
    pub row: usize,
    pub col: usize,
    /// Button number: 0=left, 1=middle, 2=right, 3=release in legacy encoding.
    pub button: u8,
    pub kind: MouseEventKind,
    /// Modifier bits: shift=4, alt=8, ctrl=16.
    pub modifiers: u8,
}

/// Whether a mouse event of this kind should be reported under the current
/// mode. `Legacy`/`X10` only report presses; normal reports press+release;
/// button drag; any-event motion as well.
pub fn mouse_reporting_enabled(modes: &Modes, kind: MouseEventKind) -> bool {
    match modes.mouse_mode {
        MouseMode::Off => false,
        MouseMode::X10 => kind == MouseEventKind::Press,
        MouseMode::Normal => matches!(kind, MouseEventKind::Press | MouseEventKind::Release),
        MouseMode::Button => matches!(
            kind,
            MouseEventKind::Press | MouseEventKind::Release | MouseEventKind::Drag
        ),
        MouseMode::AnyEvent => true,
    }
}

/// Encode a mouse event as PTY bytes honoring the active mode/encoding, or
/// return `None` when reporting is disabled for that event kind.
/// Coordinates are emitted 1-based.
pub fn encode_mouse(modes: &Modes, event: &MouseEvent) -> Option<Vec<u8>> {
    if !mouse_reporting_enabled(modes, event.kind) {
        return None;
    }
    let col = (event.col + 1) as u32;
    let row = (event.row + 1) as u32;
    let mut code = u32::from(event.button & 0b11) | u32::from(event.modifiers & 0b11100);
    match event.kind {
        MouseEventKind::Drag => code |= 32,
        MouseEventKind::Motion => code |= 35,
        MouseEventKind::Press | MouseEventKind::Release => {}
    }
    match modes.mouse_encoding {
        MouseEncoding::Legacy => {
            if event.kind == MouseEventKind::Release {
                code |= 3;
            }
            if modes.mouse_mode == MouseMode::X10 && event.kind != MouseEventKind::Press {
                return None;
            }
            if col > 223 || row > 223 {
                return None;
            }
            let mut out = Vec::with_capacity(6);
            out.extend_from_slice(b"\x1b[M");
            out.push((32 + code) as u8);
            out.push((32 + col) as u8);
            out.push((32 + row) as u8);
            Some(out)
        }
        MouseEncoding::Sgr => {
            let final_byte = if event.kind == MouseEventKind::Release {
                b'm'
            } else {
                b'M'
            };
            let mut out = Vec::with_capacity(16);
            out.extend_from_slice(format!("\x1b[<{code};{col};{row}").as_bytes());
            out.push(final_byte);
            Some(out)
        }
        MouseEncoding::Urxvt => {
            if event.kind == MouseEventKind::Release {
                code |= 3;
            }
            let mut out = Vec::with_capacity(16);
            out.extend_from_slice(format!("\x1b[{code};{col};{row}M").as_bytes());
            Some(out)
        }
    }
}
