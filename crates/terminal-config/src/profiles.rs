// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Named launch/appearance profile (`terminal.toml` §5.1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A named profile from `terminal.toml`. Defaults follow the normative table
/// in `docs/spec-layouts-and-profiles.md` §5.1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Shell executable; omitted/empty resolves `$SHELL` then `/bin/sh`.
    #[serde(default)]
    pub shell: Option<String>,
    /// Extra shell arguments when no explicit command is given.
    #[serde(default)]
    pub args: Vec<String>,
    /// Literal environment additions.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Optional fallback starting location.
    #[serde(default)]
    pub start_location: Option<String>,
    /// UI font family; empty means the platform monospace default.
    #[serde(default)]
    pub font_family: String,
    /// UI font size in points.
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    /// Colour theme name.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// In-memory scrollback line cap (`scrollback.max_lines`, B3).
    #[serde(default = "default_scrollback_lines")]
    pub scrollback_lines: usize,
    /// In-memory scrollback byte cap (`scrollback.max_bytes`, B3).
    #[serde(default = "default_scrollback_max_bytes")]
    pub scrollback_max_bytes: usize,
    /// Prompt before closing a pane with a running process.
    #[serde(default = "default_true")]
    pub confirm_close: bool,
    /// Restart the shell automatically when it exits.
    #[serde(default)]
    pub restart_on_exit: bool,
}

fn default_font_size() -> f32 {
    14.0
}

fn default_theme() -> String {
    "dark".to_string()
}

fn default_scrollback_lines() -> usize {
    5000
}

fn default_scrollback_max_bytes() -> usize {
    2_097_152
}

fn default_true() -> bool {
    true
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            shell: None,
            args: Vec::new(),
            env: BTreeMap::new(),
            start_location: None,
            font_family: String::new(),
            font_size: default_font_size(),
            theme: default_theme(),
            scrollback_lines: default_scrollback_lines(),
            scrollback_max_bytes: default_scrollback_max_bytes(),
            confirm_close: true,
            restart_on_exit: false,
        }
    }
}
