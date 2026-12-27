// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Strict structural validation for `layouts.toml` (task 30; LAY-11/LAY-12 of
//! `docs/spec-layouts-and-profiles.md` §3/§7): unique layout ids, ≥1 tab,
//! multipane tab roots and tabset restrictions, split children, ratios in
//! `(0,1`)` finite, non-empty command strings, profile references and
//! `active_tab`/`active_pane` resolution.

use crate::error::LayoutError;
use crate::layouts::resolve_active_pane;
use crate::schema::{Layout, LayoutKind, LayoutsFile, PaneNode, PaneSpec, TabSpec};
use crate::SCHEMA_VERSION;

/// Validate a parsed `layouts.toml` document before any pane is spawned
/// (profile references are not checked; use [`validate_layouts_with_profiles`]
/// to check them).
pub fn validate_layouts(file: &LayoutsFile) -> Result<(), LayoutError> {
    validate_layouts_with_profiles(file, None)
}

/// Validate a document, optionally checking `profile` references against the
/// available profile names (including the implicit `default`).
pub fn validate_layouts_with_profiles(
    file: &LayoutsFile,
    profiles: Option<&[String]>,
) -> Result<(), LayoutError> {
    if file.version <= 0 {
        return Err(LayoutError::Schema {
            path: "version".to_string(),
            message: "missing or non-positive schema version".to_string(),
        });
    }
    if file.version > SCHEMA_VERSION {
        return Err(LayoutError::Schema {
            path: "version".to_string(),
            message: format!(
                "written by a newer terminal (supported: {SCHEMA_VERSION}, found: {})",
                file.version
            ),
        });
    }
    let mut seen = std::collections::BTreeSet::new();
    for layout in &file.layouts {
        if layout.id.trim().is_empty() {
            return Err(LayoutError::Invalid {
                layout: None,
                message: "layout id must not be empty".to_string(),
            });
        }
        if !seen.insert(layout.id.clone()) {
            return Err(LayoutError::Invalid {
                layout: Some(layout.id.clone()),
                message: format!("duplicate layout id `{}`", layout.id),
            });
        }
        validate_layout(layout, profiles)?;
    }
    Ok(())
}

fn invalid(layout: &Layout, message: impl Into<String>) -> LayoutError {
    LayoutError::Invalid {
        layout: Some(layout.id.clone()),
        message: message.into(),
    }
}

fn validate_profile(
    layout: &Layout,
    profile: Option<&str>,
    profiles: Option<&[String]>,
) -> Result<(), LayoutError> {
    let Some(profile) = profile else {
        return Ok(());
    };
    if profile.trim().is_empty() {
        return Err(invalid(layout, "profile name must not be empty"));
    }
    if let Some(known) = profiles {
        if profile != "default" && !known.iter().any(|name| name == profile) {
            return Err(invalid(
                layout,
                format!(
                    "unknown profile `{profile}` (available: {})",
                    known.join(", ")
                ),
            ));
        }
    }
    Ok(())
}

fn validate_pane(
    layout: &Layout,
    pane: &PaneSpec,
    profiles: Option<&[String]>,
) -> Result<(), LayoutError> {
    validate_profile(layout, pane.profile.as_deref(), profiles)?;
    if let Some(command) = &pane.command {
        if command.is_empty() {
            return Err(invalid(
                layout,
                "command must not be an empty array (omit it for the interactive shell)",
            ));
        }
        if command
            .iter()
            .any(|arg| arg.is_empty() && command.len() == 1)
        {
            return Err(invalid(
                layout,
                "command argv[0] must be a non-empty string",
            ));
        }
        if command[0].trim().is_empty() {
            return Err(invalid(
                layout,
                "command argv[0] must be a non-empty string",
            ));
        }
    }
    if let Some(location) = &pane.start_location {
        if location.starts_with("ssh://") {
            return Err(LayoutError::StartLocation {
                value: location.clone(),
                message: "remote starting locations are not supported in v1".to_string(),
            });
        }
    }
    Ok(())
}

fn validate_node(
    layout: &Layout,
    node: &PaneNode,
    profiles: Option<&[String]>,
) -> Result<(), LayoutError> {
    match node {
        PaneNode::Pane(pane) => validate_pane(layout, pane, profiles),
        PaneNode::Split {
            ratio,
            first,
            second,
            ..
        } => {
            if !ratio.is_finite() || *ratio <= 0.0 || *ratio >= 1.0 {
                return Err(invalid(
                    layout,
                    format!("split ratio must be finite and in (0,1), got {ratio}"),
                ));
            }
            validate_node(layout, first, profiles)?;
            validate_node(layout, second, profiles)
        }
    }
}

fn validate_tab(
    layout: &Layout,
    tab: &TabSpec,
    profiles: Option<&[String]>,
) -> Result<(), LayoutError> {
    match layout.kind {
        LayoutKind::Multipane => {
            let Some(root) = &tab.root else {
                return Err(invalid(layout, "multipane tab requires a `root` node"));
            };
            if tab.profile.is_some()
                || tab.start_location.is_some()
                || tab.command.is_some()
                || !tab.env.is_empty()
                || tab.hold.is_some()
            {
                return Err(invalid(
                    layout,
                    "multipane tab pane fields belong on leaf nodes, not on the tab",
                ));
            }
            validate_node(layout, root, profiles)
        }
        LayoutKind::Tabset => {
            if tab.root.is_some() {
                return Err(invalid(
                    layout,
                    "tabset tabs must not have a `root`/split tree",
                ));
            }
            let pane = PaneSpec {
                title: tab.title.clone(),
                profile: tab.profile.clone(),
                start_location: tab.start_location.clone(),
                command: tab.command.clone(),
                env: tab.env.clone(),
                hold: tab.hold,
            };
            validate_pane(layout, &pane, profiles)
        }
    }
}

fn validate_layout(layout: &Layout, profiles: Option<&[String]>) -> Result<(), LayoutError> {
    if layout.tabs.is_empty() {
        return Err(invalid(layout, "layout must have at least one tab"));
    }
    if let Some(active_tab) = layout.active_tab {
        if active_tab >= layout.tabs.len() {
            return Err(invalid(
                layout,
                format!(
                    "active_tab {active_tab} is out of range (layout has {} tabs)",
                    layout.tabs.len()
                ),
            ));
        }
    }
    if let Some(window) = &layout.window {
        if window.width == 0 || window.height == 0 {
            return Err(invalid(layout, "window width/height must be positive"));
        }
    }
    for tab in &layout.tabs {
        validate_tab(layout, tab, profiles)?;
    }
    if let Some(active_pane) = &layout.active_pane {
        // Validated only for multipane layouts (tabset tabs are single panes).
        if layout.kind == LayoutKind::Multipane {
            resolve_active_pane(layout, active_pane)?;
        } else {
            return Err(invalid(
                layout,
                "active_pane path syntax applies to multipane layouts",
            ));
        }
    }
    Ok(())
}
