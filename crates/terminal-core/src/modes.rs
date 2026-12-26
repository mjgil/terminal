// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Terminal mode state tracked from SM/RM (`CSI h`/`CSI l`) sequences,
//! including DEC private modes (`?` prefix). Queryable by the app so input
//! encoding and rendering can honor application cursor keys and the other
//! supported modes (task 4 / `docs/protocol-coverage.md`).

/// Modes set or reset by SM/RM. Only modes with observable behaviour are
/// tracked; unknown modes are counted and ignored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modes {
    /// DECCKM (`?1`): arrow keys send application sequences (`ESC O A`).
    pub app_cursor_keys: bool,
    /// DECAWM (`?7`): autowrap at the right margin (default on).
    pub autowrap: bool,
    /// DECTCEM (`?25`): cursor visible (default on).
    pub cursor_visible: bool,
    /// Alternate screen buffer active (`?47`/`?1047`/`?1049`).
    pub alt_screen: bool,
    /// Number of SM/RM mode parameters that were not recognized.
    pub unknown_modes: u64,
}

impl Modes {
    /// Default mode state for a new terminal.
    pub fn new() -> Self {
        Self {
            app_cursor_keys: false,
            autowrap: true,
            cursor_visible: true,
            alt_screen: false,
            unknown_modes: 0,
        }
    }

    /// Set or reset a private (`?`) mode number. Returns the number of
    /// mode parameters that were unrecognized.
    pub fn set_private(&mut self, mode: usize, enabled: bool) -> u64 {
        match mode {
            1 => self.app_cursor_keys = enabled,
            7 => self.autowrap = enabled,
            25 => self.cursor_visible = enabled,
            _ => return 1,
        }
        0
    }

    /// Set or reset an ANSI (non-private) mode number. Returns 1 when the
    /// mode is unrecognized.
    pub fn set_ansi(&mut self, _mode: usize, _enabled: bool) -> u64 {
        1
    }
}
