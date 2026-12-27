// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Provenance-aware layout save/load and atomic file IO (task 32; LAY-5,
//! LAY-7, LAY-8 of `docs/spec-layouts-and-profiles.md`).
//!
//! Saving writes a temporary file in the same directory, fsyncs it and
//! renames it over the target, preserving the original on failure; the file
//! mode is `0600` and the directory `0700`. Other layouts in the file are
//! preserved (the whole document is serialized after an edit round-trip).
//! Command provenance: `layout_command` is preserved from a loaded layout and
//! live shell commands are never captured unless `save_commands` is set.

use std::path::Path;

use crate::error::LayoutError;
use crate::schema::{Layout, LayoutKind, LayoutsFile, PaneNode, TabSpec};
use crate::validate::validate_layouts;

/// Options for normalizing a layout before saving (LAY-7).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SaveOptions {
    /// Record concrete `start_location` values (otherwise stripped/omitted).
    pub with_start_locations: bool,
    /// Explicit opt-in to keep/save layout commands (provenance). Live shell
    /// commands are never captured implicitly.
    pub save_commands: bool,
}

/// Reflect the layout kind onto a `tabset` refusal when any tab has a split
/// root (LAY-7: refuse tabset with splits; suggest multipane).
pub fn check_saveable(layout: &Layout) -> Result<(), LayoutError> {
    if layout.kind == LayoutKind::Tabset {
        for tab in &layout.tabs {
            if matches!(tab.root, Some(PaneNode::Split { .. })) {
                return Err(LayoutError::Invalid {
                    layout: Some(layout.id.clone()),
                    message: "tabset layouts cannot contain splits; use kind = \"multipane\""
                        .to_string(),
                });
            }
        }
    }
    Ok(())
}

fn normalize_node(node: &PaneNode, options: SaveOptions) -> PaneNode {
    match node {
        PaneNode::Pane(pane) => {
            let mut pane = pane.clone();
            if !options.with_start_locations {
                pane.start_location = None;
            }
            // Command provenance: layout commands are kept only when opted in;
            // live shell commands are never captured here.
            if !options.save_commands {
                pane.command = None;
            }
            PaneNode::Pane(pane)
        }
        PaneNode::Split {
            axis,
            ratio,
            first,
            second,
        } => PaneNode::Split {
            axis: *axis,
            ratio: *ratio,
            first: Box::new(normalize_node(first, options)),
            second: Box::new(normalize_node(second, options)),
        },
    }
}

fn normalize_tab(tab: &TabSpec, kind: LayoutKind, options: SaveOptions) -> TabSpec {
    let mut tab = tab.clone();
    match kind {
        LayoutKind::Multipane => {
            if let Some(root) = &tab.root {
                tab.root = Some(normalize_node(root, options));
            }
        }
        LayoutKind::Tabset => {
            if !options.with_start_locations {
                tab.start_location = None;
            }
            if !options.save_commands {
                tab.command = None;
            }
        }
    }
    tab
}

/// Normalize a layout for saving: strips `start_location` unless
/// `with_start_locations`, keeps layout-origin commands only when
/// `save_commands` is set (never captures live shell commands), and refuses
/// a `tabset` containing splits.
pub fn normalize_for_save(layout: &Layout, options: SaveOptions) -> Result<Layout, LayoutError> {
    check_saveable(layout)?;
    let mut out = layout.clone();
    out.tabs = out
        .tabs
        .iter()
        .map(|tab| normalize_tab(tab, layout.kind, options))
        .collect();
    validate_layouts(&LayoutsFile {
        version: 1,
        layouts: vec![out.clone()],
    })?;
    Ok(out)
}

/// Serialize a `layouts.toml` document to TOML text.
pub fn render_layouts(file: &LayoutsFile) -> Result<String, LayoutError> {
    toml::to_string(file).map_err(|error| LayoutError::Parse {
        message: error.to_string(),
    })
}

/// Atomic write of `layouts.toml` to `path` (temp file in the same directory,
/// fsync, rename; mode 0600; directory 0700). The original file is untouched
/// on failure.
pub fn save_layouts(path: &Path, file: &LayoutsFile) -> Result<(), LayoutError> {
    validate_layouts(file)?;
    let text = render_layouts(file)?;
    atomic_write(path, text.as_bytes())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), LayoutError> {
    use std::io::Write;
    let io = |error: std::io::Error| LayoutError::Io {
        path: path.to_path_buf(),
        message: error.to_string(),
    };
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        std::fs::create_dir_all(parent).map_err(|error| LayoutError::Io {
            path: parent.to_path_buf(),
            message: error.to_string(),
        })?;
        set_dir_mode(parent);
    }
    let dir = parent.unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "layouts.toml".to_string());
    let tmp_name = format!(".{}.tmp-{}", file_name, std::process::id());
    let tmp_path = dir.join(tmp_name);
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(io(error));
    }
    set_file_mode(&tmp_path);
    if let Err(error) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(io(error));
    }
    set_file_mode(path);
    Ok(())
}

#[cfg(unix)]
fn set_file_mode(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn set_file_mode(_path: &Path) {}

#[cfg(unix)]
fn set_dir_mode(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn set_dir_mode(_path: &Path) {}

/// Load a `layouts.toml` file (missing → empty v1 document) for an edit
/// round-trip. Profile references are not checked here.
pub fn load_layouts_file(path: &Path) -> Result<LayoutsFile, LayoutError> {
    crate::layouts::load_layouts(path, None)
}

/// Save one layout into `path`, preserving every other layout already in the
/// file. Overwrites an existing layout with the same id only when `force` is
/// set (LAY-8), otherwise returns `WouldOverwrite`.
pub fn save_layout(path: &Path, layout: Layout, force: bool) -> Result<(), LayoutError> {
    let mut file = load_layouts_file(path)?;
    if let Some(existing) = file.layouts.iter().position(|item| item.id == layout.id) {
        if !force {
            return Err(LayoutError::WouldOverwrite {
                path: path.to_path_buf(),
            });
        }
        file.layouts[existing] = layout;
    } else {
        file.layouts.push(layout);
    }
    save_layouts(path, &file)
}

/// Remove a layout by id from the file atomically; returns true when found.
pub fn delete_layout(path: &Path, id: &str) -> Result<bool, LayoutError> {
    let mut file = load_layouts_file(path)?;
    let before = file.layouts.len();
    file.layouts.retain(|layout| layout.id != id);
    if file.layouts.len() == before {
        return Ok(false);
    }
    save_layouts(path, &file)?;
    Ok(true)
}

/// Copy/normalize an existing layout under `new_id` applying `options` (CLI
/// `--save-layout NAME --from-layout SRC` semantics): used to strip/keep
/// start locations and commands.
pub fn copy_layout(
    source: &Layout,
    new_id: &str,
    options: SaveOptions,
) -> Result<Layout, LayoutError> {
    let mut layout = normalize_for_save(source, options)?;
    layout.id = new_id.to_string();
    Ok(layout)
}
