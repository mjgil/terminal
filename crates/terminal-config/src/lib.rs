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
mod launch;
mod layouts;
mod profiles;
mod resolution;
mod save;
mod schema;
mod terminal_toml;
mod validate;

pub use error::{ConfigError, LayoutError};
pub use launch::{
    build_launch_plan, exit_behavior, merged_env, resolve_location, resolve_program, ExitBehavior,
    LaunchOptions, LocationSource, PaneLaunch,
};
pub use layouts::{
    default_layouts_path, default_layouts_path_under, default_terminal_config_path, load_layouts,
    parse_layouts, resolve_active_pane, resolve_start, PanePath, PathStep, ResolvedStart,
};
pub use profiles::Profile;
pub use resolution::{resolve, ResolveContext, StartLocation};
pub use save::{
    check_saveable, copy_layout, delete_layout, load_layouts_file, normalize_for_save,
    render_layouts, save_layout, save_layouts, SaveOptions,
};
pub use schema::{
    Layout, LayoutKind, LayoutsFile, PaneNode, PaneSpec, SplitAxis, TabSpec, TerminalFile,
    WindowGeometry,
};
pub use terminal_toml::{
    builtin_default_profile, load_default_terminal_config, load_terminal_config,
    parse_terminal_config, resolve_pane_start, validate_terminal_config, ProfileSet,
};
pub use validate::validate_layouts;

/// Current schema version written by this release.
pub const SCHEMA_VERSION: i64 = 1;
