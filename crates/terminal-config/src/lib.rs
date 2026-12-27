// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! `terminal-config` owns the versioned `layouts.toml` and `terminal.toml`
//! configuration schemas (profiles, saved multi-pane/tabset layouts and
//! starting-location resolution) described in
//! `docs/spec-layouts-and-profiles.md`.
//!
//! The crate has no UI and no PTY dependencies; the binary converts it into
//! spawn requests. This module tree is the scaffolding delivered by task 2;
//! strict validation, profile merging, resolution and atomic save are filled
//! in by the later layout tasks.

mod error;
mod layouts;
mod profiles;
mod resolution;
mod save;
mod schema;
mod validate;

pub use error::{ConfigError, LayoutError};
pub use layouts::{
    default_layouts_path, default_layouts_path_under, default_terminal_config_path, load_layouts,
    parse_layouts, resolve_active_pane, PanePath, PathStep,
};
pub use profiles::Profile;
pub use resolution::{resolve, ResolveContext, StartLocation};
pub use save::save_layouts;
pub use schema::{
    Layout, LayoutKind, LayoutsFile, PaneNode, PaneSpec, SplitAxis, TabSpec, TerminalFile,
    WindowGeometry,
};
pub use validate::validate_layouts;

/// Current schema version written by this release.
pub const SCHEMA_VERSION: i64 = 1;
