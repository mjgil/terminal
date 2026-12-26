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
    /// Bracketed paste mode (`?2004`): paste wraps in `ESC[200~`/`ESC[201~`.
    pub bracketed_paste: bool,
    /// Synchronized output hint (`?2026`): app asks for coalesced redraws.
    pub synchronized_output: bool,
    /// Mouse reporting mode (`?9`/`?1000`/`?1002`/`?1003`).
    pub mouse_mode: MouseMode,
    /// Mouse coordinates/encoding (`?1006` SGR, `?1015` urxvt).
    pub mouse_encoding: MouseEncoding,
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
            bracketed_paste: false,
            synchronized_output: false,
            mouse_mode: MouseMode::Off,
            mouse_encoding: MouseEncoding::Legacy,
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
            1000 => self.mouse_mode = set_mouse(self.mouse_mode, enabled, MouseMode::Normal),
            1002 => self.mouse_mode = set_mouse(self.mouse_mode, enabled, MouseMode::Button),
            1003 => self.mouse_mode = set_mouse(self.mouse_mode, enabled, MouseMode::AnyEvent),
            9 => self.mouse_mode = set_mouse(self.mouse_mode, enabled, MouseMode::X10),
            1006 => {
                self.mouse_encoding = set_encoding(self.mouse_encoding, enabled, MouseEncoding::Sgr)
            }
            1015 => {
                self.mouse_encoding =
                    set_encoding(self.mouse_encoding, enabled, MouseEncoding::Urxvt)
            }
            2004 => self.bracketed_paste = enabled,
            2026 => self.synchronized_output = enabled,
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

/// Which mouse events the app should encode for the PTY.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MouseMode {
    /// No mouse reporting.
    #[default]
    Off,
    /// X10 compatible (press only) reporting (`?9`).
    X10,
    /// Normal: press + release (`?1000`).
    Normal,
    /// Button-event: press/release + drag while a button is held (`?1002`).
    Button,
    /// Any-event: press/release/drag/motion (`?1003`).
    AnyEvent,
}

/// Mouse reporting wire encoding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MouseEncoding {
    /// Classic X10 byte encoding.
    #[default]
    Legacy,
    /// SGR extended coordinates (`?1006`): `ESC [ < b ; x ; y M/m`.
    Sgr,
    /// urxvt extended coordinates (`?1015`): `ESC [ b ; x ; y M`.
    Urxvt,
}

fn set_mouse(current: MouseMode, enabled: bool, mode: MouseMode) -> MouseMode {
    if enabled {
        mode
    } else if current == mode {
        MouseMode::Off
    } else {
        current
    }
}

fn set_encoding(current: MouseEncoding, enabled: bool, encoding: MouseEncoding) -> MouseEncoding {
    if enabled {
        encoding
    } else if current == encoding {
        MouseEncoding::Legacy
    } else {
        current
    }
}
