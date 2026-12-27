// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Layouts parsing, strict validation entry points and `active_pane` path
//! resolution (task 30; §3 of `docs/spec-layouts-and-profiles.md`).

use std::path::{Path, PathBuf};

use crate::error::LayoutError;
use crate::schema::{Layout, LayoutsFile, PaneNode};
use crate::validate::validate_layouts_with_profiles;

/// One step in a pane path: `first` or `second` child of a split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathStep {
    First,
    Second,
}

/// Parsed `active_pane` path, e.g. `root.first.second` → `[First, Second]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanePath {
    pub steps: Vec<PathStep>,
}

impl PanePath {
    /// Parse the spec syntax `root(.first|.second)*`. `root` alone selects the
    /// root node (valid only when it is a leaf).
    pub fn parse(raw: &str) -> Result<Self, LayoutError> {
        let mut parts = raw.split('.');
        let first = parts.next().unwrap_or("");
        if first != "root" {
            return Err(LayoutError::Invalid {
                layout: None,
                message: format!("active_pane `{raw}` must start with `root`"),
            });
        }
        let mut steps = Vec::new();
        for part in parts {
            match part {
                "first" => steps.push(PathStep::First),
                "second" => steps.push(PathStep::Second),
                other => {
                    return Err(LayoutError::Invalid {
                        layout: None,
                        message: format!(
                            "active_pane `{raw}` has an unknown path segment `{other}`"
                        ),
                    })
                }
            }
        }
        Ok(Self { steps })
    }
}

/// Resolve a pane path against a tab root node. Returns the leaf node's
/// flattened pane index (depth-first left-to-right) when the path reaches a
/// leaf, or an error when it hits a missing child or ends on a split.
pub fn resolve_active_pane(layout: &Layout, raw: &str) -> Result<usize, LayoutError> {
    let path = PanePath::parse(raw)?;
    let tab_index = layout.active_tab.unwrap_or(0);
    let tab = layout
        .tabs
        .get(tab_index)
        .ok_or_else(|| LayoutError::Invalid {
            layout: Some(layout.id.clone()),
            message: format!("active_tab {tab_index} is out of range"),
        })?;
    let root = tab.root.as_ref().ok_or_else(|| LayoutError::Invalid {
        layout: Some(layout.id.clone()),
        message: "active_pane requires a multipane tab root".to_string(),
    })?;
    let mut node = root;
    for (depth, step) in path.steps.iter().enumerate() {
        match node {
            PaneNode::Split { first, second, .. } => {
                node = match step {
                    PathStep::First => first,
                    PathStep::Second => second,
                };
            }
            PaneNode::Pane(_) => {
                return Err(LayoutError::Invalid {
                    layout: Some(layout.id.clone()),
                    message: format!("active_pane `{raw}` descends past a leaf at segment {depth}"),
                });
            }
        }
    }
    match node {
        PaneNode::Pane(_) => Ok(leaf_index(root, node)),
        PaneNode::Split { .. } => Err(LayoutError::Invalid {
            layout: Some(layout.id.clone()),
            message: format!("active_pane `{raw}` must resolve to a leaf pane, not a split"),
        }),
    }
}

/// Depth-first left-to-right leaf index of the node identified by `target`
/// (pointer identity within `root`).
fn leaf_index(root: &PaneNode, target: &PaneNode) -> usize {
    let target_ptr = target as *const PaneNode;
    fn walk(node: &PaneNode, target: *const PaneNode, counter: &mut usize) -> Option<usize> {
        match node {
            PaneNode::Pane(_) => {
                let index = *counter;
                *counter += 1;
                if std::ptr::eq(node, target) {
                    Some(index)
                } else {
                    None
                }
            }
            PaneNode::Split { first, second, .. } => {
                walk(first, target, counter).or_else(|| walk(second, target, counter))
            }
        }
    }
    let mut counter = 0usize;
    if let Some(index) = walk(root, target_ptr, &mut counter) {
        return index;
    }
    // Fall back to counting total leaves (unreachable in practice).
    counter
}

/// Parse `layouts.toml` text strictly (unknown fields rejected with a
/// line/column message) and validate it against the given profile names
/// (`None` skips profile-reference checks).
pub fn parse_layouts(text: &str, profiles: Option<&[String]>) -> Result<LayoutsFile, LayoutError> {
    let file: LayoutsFile = toml::from_str(text).map_err(layout_parse_error)?;
    validate_layouts_with_profiles(&file, profiles)?;
    Ok(file)
}

fn layout_parse_error(error: toml::de::Error) -> LayoutError {
    let span = error.span();
    let message = match span {
        Some(range) => format!("{error} (byte offset {})", range.start),
        None => error.to_string(),
    };
    LayoutError::Parse { message }
}

/// Default `layouts.toml` path per OS (with XDG overrides, §3.1).
pub fn default_layouts_path() -> PathBuf {
    let env = |key: &str| std::env::var_os(key).filter(|value| !value.is_empty());
    if let Some(xdg) = env("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("terminal").join("layouts.toml");
    }
    if let Some(home) = env("HOME") {
        if cfg!(target_os = "macos") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("terminal")
                .join("layouts.toml");
        }
        return PathBuf::from(home)
            .join(".config")
            .join("terminal")
            .join("layouts.toml");
    }
    PathBuf::from("layouts.toml")
}

/// Pure helper for [`default_layouts_path`] with explicit env values.
pub fn default_layouts_path_under(xdg_config_home: Option<&str>, home: Option<&str>) -> PathBuf {
    if let Some(xdg) = xdg_config_home {
        return PathBuf::from(xdg).join("terminal").join("layouts.toml");
    }
    if let Some(home) = home {
        if cfg!(target_os = "macos") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("terminal")
                .join("layouts.toml");
        }
        return PathBuf::from(home)
            .join(".config")
            .join("terminal")
            .join("layouts.toml");
    }
    PathBuf::from("layouts.toml")
}

/// Default `terminal.toml` path (sibling of `layouts.toml`).
pub fn default_terminal_config_path() -> PathBuf {
    default_layouts_path()
        .parent()
        .map(|dir| dir.join("terminal.toml"))
        .unwrap_or_else(|| PathBuf::from("terminal.toml"))
}

/// Result of resolving a starting location, with a fallback warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedStart {
    pub path: PathBuf,
    /// Set when the requested location did not exist and a fallback was used.
    pub warning: Option<String>,
}

/// Resolve a `start_location` value to a concrete existing directory (LAY-1:
/// no shell invocation). Missing/unresolvable paths fall back to the
/// inherited cwd, then `$HOME`, then `.` with a warning (LAY-2).
pub fn resolve_start(
    raw: &str,
    context: &crate::ResolveContext,
) -> Result<ResolvedStart, LayoutError> {
    let location = crate::StartLocation::parse(raw)?;
    let resolved = crate::resolve(&location, context);
    match resolved {
        Some(path) if path.is_dir() => Ok(ResolvedStart {
            path,
            warning: None,
        }),
        other => {
            let fallback = context
                .inherit
                .clone()
                .filter(|path| path.is_dir())
                .or_else(|| context.home.clone().filter(|path| path.is_dir()))
                .unwrap_or_else(|| PathBuf::from("."));
            let requested = other
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| raw.to_string());
            let warning = format!(
                "starting location `{requested}` is unavailable; using {}",
                fallback.display()
            );
            Ok(ResolvedStart {
                path: fallback,
                warning: Some(warning),
            })
        }
    }
}

/// Load and validate `layouts.toml` from disk; missing file yields an empty
/// document with `version = 1`.
pub fn load_layouts(path: &Path, profiles: Option<&[String]>) -> Result<LayoutsFile, LayoutError> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_layouts(&text, profiles),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(LayoutsFile {
            version: crate::SCHEMA_VERSION,
            layouts: Vec::new(),
        }),
        Err(error) => Err(LayoutError::Io {
            path: path.to_path_buf(),
            message: error.to_string(),
        }),
    }
}
