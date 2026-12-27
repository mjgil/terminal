// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! In-app "Save Layout…" capture for the live window (task 36; §6/LAY-7 of
//! `docs/spec-layouts-and-profiles.md`). Captures the current tab/split tree
//! and ratios, active tab/pane, pane titles and profiles, with dialog options
//! "Include starting locations" (default off) and "Include commands" (default
//! off, provenance only: layout-origin commands are preserved, live shell
//! commands are never captured unless explicitly opted in — and are only
//! available when the captured pane carries an explicit opt-in command).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use terminal_config::{
    normalize_for_save, save_layout, Layout, LayoutError, LayoutKind, PaneNode, PaneSpec,
    SaveOptions, SplitAxis,
};

use crate::pane_tree::{Node, PaneId};

/// Live capture data for one pane.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapturedPane {
    /// User title if set, else the live title.
    pub title: Option<String>,
    /// Resolved profile name (`default` when unset).
    pub profile: Option<String>,
    /// Live working directory (recorded only when the dialog opts in).
    pub start_location: Option<PathBuf>,
    /// Layout-origin command from the layout the pane was loaded from.
    pub layout_command: Option<Vec<String>>,
    /// Live shell command currently typed (explicit opt-in only).
    pub live_command: Option<Vec<String>>,
    pub env: BTreeMap<String, String>,
    pub hold: Option<bool>,
}

/// One live tab: title, split tree and pane captures.
#[derive(Debug, Clone, PartialEq)]
pub struct CapturedTab {
    pub title: String,
    pub root: Node,
    pub panes: BTreeMap<PaneId, CapturedPane>,
}

/// The live window to capture.
#[derive(Debug, Clone, PartialEq)]
pub struct CapturedWindow {
    pub tabs: Vec<CapturedTab>,
    pub active_tab: usize,
    /// Focused pane per tab (index = tab).
    pub active_panes: Vec<PaneId>,
}

/// Dialog options ("Include starting locations"/"Include commands" default
/// off).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureOptions {
    pub include_start_locations: bool,
    pub include_commands: bool,
}

/// Requested layout kind from the dialog (defaults to multipane when any tab
/// has splits, otherwise tabset is allowed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindChoice {
    Auto,
    Tabset,
    Multipane,
}

fn has_splits(root: &Node) -> bool {
    match root {
        Node::Leaf { .. } => false,
        Node::Split { first, second, .. } => {
            // A split at this level is already a split; recurse for clarity.
            let _ = (has_splits(first), has_splits(second));
            true
        }
    }
}

/// Whether any tab in the window contains a split.
pub fn window_has_splits(window: &CapturedWindow) -> bool {
    window.tabs.iter().any(|tab| has_splits(&tab.root))
}

fn pane_path(root: &Node, target: PaneId) -> Option<String> {
    fn walk(node: &Node, target: PaneId, path: &mut String) -> bool {
        match node {
            Node::Leaf { pane } => *pane == target,
            Node::Split { first, second, .. } => {
                path.push_str(".first");
                if walk(first, target, path) {
                    return true;
                }
                let len = path.len();
                path.truncate(len - ".first".len());
                path.push_str(".second");
                if walk(second, target, path) {
                    return true;
                }
                let len = path.len();
                path.truncate(len - ".second".len());
                false
            }
        }
    }
    let mut path = String::from("root");
    if walk(root, target, &mut path) {
        Some(path)
    } else {
        None
    }
}

fn capture_node(
    node: &Node,
    panes: &BTreeMap<PaneId, CapturedPane>,
    options: CaptureOptions,
) -> PaneNode {
    match node {
        Node::Leaf { pane } => {
            let captured = panes.get(pane).cloned().unwrap_or_default();
            let start_location = if options.include_start_locations {
                captured
                    .start_location
                    .as_ref()
                    .map(|path| path.display().to_string())
            } else {
                None
            };
            // Command provenance: layout-origin commands are kept only with
            // opt-in; live shell commands are never captured unless the
            // explicit opt-in also includes them (live_command is a separate
            // opt-in field).
            let command = if options.include_commands {
                captured
                    .layout_command
                    .clone()
                    .or_else(|| captured.live_command.clone())
            } else {
                None
            };
            PaneNode::Pane(PaneSpec {
                title: captured.title.clone(),
                profile: captured
                    .profile
                    .clone()
                    .or_else(|| Some("default".to_string())),
                start_location,
                command,
                env: captured.env.clone(),
                hold: captured.hold,
            })
        }
        Node::Split {
            axis,
            ratio,
            first,
            second,
        } => PaneNode::Split {
            axis: match axis {
                crate::pane_tree::SplitAxis::Horizontal => SplitAxis::Horizontal,
                crate::pane_tree::SplitAxis::Vertical => SplitAxis::Vertical,
            },
            // Runtime-clamped ratios are normalized for saving (LAY-7).
            ratio: (*ratio as f64).clamp(0.05, 0.95),
            first: Box::new(capture_node(first, panes, options)),
            second: Box::new(capture_node(second, panes, options)),
        },
    }
}

/// Capture the live window into a layout spec. A tabset containing splits is
/// refused with a message suggesting multipane (LAY-7).
pub fn capture_layout(
    id: &str,
    window: &CapturedWindow,
    kind: KindChoice,
    options: CaptureOptions,
) -> Result<Layout, String> {
    if window.tabs.is_empty() {
        return Err("cannot save a layout with no tabs".to_string());
    }
    let splits = window_has_splits(window);
    if splits && kind == KindChoice::Tabset {
        return Err(
            "tabset layouts cannot contain splits; save as kind = \"multipane\" instead"
                .to_string(),
        );
    }
    let kind = match (kind, splits) {
        (KindChoice::Auto, true) => LayoutKind::Multipane,
        (KindChoice::Auto, false) => LayoutKind::Tabset,
        (KindChoice::Tabset, _) => LayoutKind::Tabset,
        (KindChoice::Multipane, _) => LayoutKind::Multipane,
    };
    let mut tabs = Vec::new();
    for tab in &window.tabs {
        match kind {
            LayoutKind::Tabset => {
                // Tabset: each tab is one pane (the first leaf); splits were
                // refused above.
                let leaf = tab.root.leaves();
                let pane = tab.panes.get(&leaf[0]).cloned().unwrap_or_default();
                let start_location = if options.include_start_locations {
                    pane.start_location
                        .as_ref()
                        .map(|path| path.display().to_string())
                } else {
                    None
                };
                let command = if options.include_commands {
                    pane.layout_command
                        .clone()
                        .or_else(|| pane.live_command.clone())
                } else {
                    None
                };
                tabs.push(terminal_config::TabSpec {
                    title: Some(tab.title.clone()),
                    profile: pane.profile.clone().or_else(|| Some("default".to_string())),
                    start_location,
                    command,
                    env: pane.env.clone(),
                    hold: pane.hold,
                    root: None,
                });
            }
            LayoutKind::Multipane => {
                let root = capture_node(&tab.root, &tab.panes, options);
                let title = tab.title.clone();
                tabs.push(terminal_config::TabSpec {
                    title: Some(title),
                    root: Some(root),
                    ..Default::default()
                });
            }
        }
    }
    let active_tab = window.active_tab.min(tabs.len() - 1);
    let active_pane = if kind == LayoutKind::Multipane {
        window
            .active_panes
            .get(active_tab)
            .and_then(|pane| pane_path(&window.tabs[active_tab].root, *pane))
    } else {
        None
    };
    let layout = Layout {
        id: id.to_string(),
        kind,
        name: Some(id.to_string()),
        description: None,
        window: None,
        tabs,
        active_tab: Some(active_tab),
        active_pane,
    };
    Ok(layout)
}

/// Save status shown by the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved(PathBuf),
    /// The layout id already exists; the dialog must prompt before-overwrite.
    OverwritePrompt {
        path: PathBuf,
    },
}

/// Persist a captured layout: writes atomically through
/// `terminal_config::save_layout` (temp + fsync + rename). When the id exists
/// and `force` is false, returns `OverwritePrompt` without modifying the file.
pub fn save_captured(
    path: &Path,
    layout: &Layout,
    options: CaptureOptions,
    force: bool,
) -> Result<SaveOutcome, String> {
    let normalized = normalize_for_save(
        layout,
        SaveOptions {
            with_start_locations: options.include_start_locations,
            save_commands: options.include_commands,
        },
    )
    .map_err(|error| error.to_string())?;
    match save_layout(path, normalized, force) {
        Ok(()) => Ok(SaveOutcome::Saved(path.to_path_buf())),
        Err(LayoutError::WouldOverwrite { path }) => Ok(SaveOutcome::OverwritePrompt { path }),
        Err(error) => Err(error.to_string()),
    }
}
