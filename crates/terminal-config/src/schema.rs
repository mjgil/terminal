// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! `layouts.toml` and `terminal.toml` schema v1
//! (see `docs/spec-layouts-and-profiles.md` §3 and §5.1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::profiles::Profile;

/// Top-level `layouts.toml` document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutsFile {
    /// Schema version; must be `1`.
    pub version: i64,
    /// Saved layouts in file order.
    #[serde(default, rename = "layout")]
    pub layouts: Vec<Layout>,
}

/// One saved layout entry (`[[layout]]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// Unique CLI identifier (slug).
    pub id: String,
    /// Selects the tab schema.
    pub kind: LayoutKind,
    /// Optional display name; defaults to `id`.
    #[serde(default)]
    pub name: Option<String>,
    /// Optional free-text description.
    #[serde(default)]
    pub description: Option<String>,
    /// Optional initial window geometry.
    #[serde(default)]
    pub window: Option<WindowGeometry>,
    /// Tabs in launch order (at least one).
    #[serde(default)]
    pub tabs: Vec<TabSpec>,
    /// 0-based initially focused tab.
    #[serde(default)]
    pub active_tab: Option<usize>,
    /// Initially focused pane path, e.g. `root.first.second`.
    #[serde(default)]
    pub active_pane: Option<String>,
}

/// Layout kind selecting the tab schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutKind {
    /// Tabs may contain nested split trees of panes.
    Multipane,
    /// Ordered single-pane tabs (no splits).
    Tabset,
}

/// Optional window geometry in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowGeometry {
    /// Initial window width in logical pixels.
    pub width: u32,
    /// Initial window height in logical pixels.
    pub height: u32,
}

/// One tab in a layout. A `tabset` tab is a pane spec directly; a `multipane`
/// tab carries `root` instead.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabSpec {
    /// Tab title.
    #[serde(default)]
    pub title: Option<String>,
    /// Profile name (defaults to `"default"`).
    #[serde(default)]
    pub profile: Option<String>,
    /// Optional starting location (see `StartLocation`).
    #[serde(default)]
    pub start_location: Option<String>,
    /// Optional direct argv command.
    #[serde(default)]
    pub command: Option<Vec<String>>,
    /// Extra literal environment variables.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Keep the pane open after `command` exits (default `true`).
    #[serde(default)]
    pub hold: Option<bool>,
    /// Multipane tab root node.
    #[serde(default)]
    pub root: Option<PaneNode>,
}

/// A node in a multipane split tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum PaneNode {
    /// Leaf pane.
    Pane(PaneSpec),
    /// Split node with two children.
    Split {
        /// Split axis.
        axis: SplitAxis,
        /// Fraction allocated to `first`, in `(0, 1)`; default `0.5`.
        #[serde(default = "default_ratio")]
        ratio: f64,
        /// First (top/left) child.
        first: Box<PaneNode>,
        /// Second (bottom/right) child.
        second: Box<PaneNode>,
    },
}

fn default_ratio() -> f64 {
    0.5
}

/// Split orientation (same meaning as `spec-multipane.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitAxis {
    /// Side-by-side children.
    Horizontal,
    /// Stacked children.
    Vertical,
}

/// Pane leaf specification.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaneSpec {
    /// Optional initial title.
    #[serde(default)]
    pub title: Option<String>,
    /// Named profile; defaults to `"default"`.
    #[serde(default)]
    pub profile: Option<String>,
    /// Optional working directory/target.
    #[serde(default)]
    pub start_location: Option<String>,
    /// Optional direct argv command.
    #[serde(default)]
    pub command: Option<Vec<String>>,
    /// Extra literal environment variables.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Keep the pane open after `command` exits (default `true`).
    #[serde(default)]
    pub hold: Option<bool>,
}

/// Top-level `terminal.toml` document (profiles and defaults).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalFile {
    /// Schema version; must be `1`.
    pub version: i64,
    /// Named profiles keyed by profile name.
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
}
