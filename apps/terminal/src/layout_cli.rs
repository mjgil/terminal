// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Headless layout CLI verbs (task 34; §6 of
//! `docs/spec-layouts-and-profiles.md`, `docs/cli-reference.md`):
//! `--list-layouts`, `--show-layout`, `--delete-layout`, `--save-layout`,
//! `--export-layout`, `--import-layout`, `--layouts-file` and path-like
//! `--layout <path>`. All verbs run without opening a window and print only
//! IDs/counts/normalized TOML.

use std::path::{Path, PathBuf};

use terminal_config::{
    copy_layout, delete_layout, load_layouts_file, normalize_for_save, parse_layouts,
    render_layouts, save_layout, save_layouts, Layout, LayoutKind, LayoutsFile, PaneNode,
    SaveOptions,
};

/// Exit codes documented in `docs/cli-reference.md`.
pub const EXIT_OK: i32 = 0;
pub const EXIT_ERROR: i32 = 1;
pub const EXIT_USAGE: i32 = 2;

/// A `--layout`/`--tabs`/`--multipane` selection: an id or a path to a
/// standalone layout TOML (LAY-6: contains `/` or ends in `.toml`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutSelection {
    Id(String),
    Path(PathBuf),
}

impl LayoutSelection {
    /// Interpret a raw argument as an id or a path (LAY-6).
    pub fn parse(raw: &str) -> Self {
        if raw.contains('/') || raw.ends_with(".toml") {
            LayoutSelection::Path(PathBuf::from(raw))
        } else {
            LayoutSelection::Id(raw.to_string())
        }
    }
}

/// Count leaves of a pane tree.
fn count_leaves(node: &PaneNode) -> usize {
    match node {
        PaneNode::Pane(_) => 1,
        PaneNode::Split { first, second, .. } => count_leaves(first) + count_leaves(second),
    }
}

/// Total panes in a layout.
pub fn pane_count(layout: &Layout) -> usize {
    match layout.kind {
        LayoutKind::Tabset => layout.tabs.len(),
        LayoutKind::Multipane => layout
            .tabs
            .iter()
            .map(|tab| tab.root.as_ref().map(count_leaves).unwrap_or(0))
            .sum(),
    }
}

fn io_error(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

fn load_or_empty(file: &Path) -> Result<LayoutsFile, String> {
    load_layouts_file(file).map_err(|error| error.to_string())
}

fn find<'a>(file: &'a LayoutsFile, id: &str) -> Result<&'a Layout, String> {
    file.layouts
        .iter()
        .find(|layout| layout.id == id)
        .ok_or_else(|| suggestions_error(file, id))
}

fn suggestions_error(file: &LayoutsFile, id: &str) -> String {
    let ids: Vec<&str> = file.layouts.iter().map(|l| l.id.as_str()).collect();
    // Simple prefix/substring near-matches.
    let mut suggestions: Vec<&str> = ids
        .iter()
        .copied()
        .filter(|candidate| {
            candidate.starts_with(id) || id.starts_with(*candidate) || candidate.contains(id)
        })
        .collect();
    suggestions.sort();
    let mut message = format!("layout `{id}` not found");
    if !suggestions.is_empty() {
        message.push_str(&format!(" (did you mean: {}?)", suggestions.join(", ")));
    } else if !ids.is_empty() {
        message.push_str(&format!(" (available: {})", ids.join(", ")));
    }
    message
}

/// `--list-layouts`: table of id, kind, tabs, panes, description.
pub fn list_layouts(file: &Path) -> Result<String, String> {
    let doc = load_or_empty(file)?;
    let mut out = String::new();
    out.push_str("id\tkind\ttabs\tpanes\tdescription\n");
    for layout in &doc.layouts {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            layout.id,
            match layout.kind {
                LayoutKind::Multipane => "multipane",
                LayoutKind::Tabset => "tabset",
            },
            layout.tabs.len(),
            pane_count(layout),
            layout.description.as_deref().unwrap_or("")
        ));
    }
    Ok(out)
}

/// `--show-layout NAME`: normalized TOML for one layout.
pub fn show_layout(file: &Path, name: &str) -> Result<String, String> {
    let doc = load_or_empty(file)?;
    let layout = find(&doc, name)?;
    let one = LayoutsFile {
        version: doc.version,
        layouts: vec![layout.clone()],
    };
    render_layouts(&one).map_err(|error| error.to_string())
}

/// Resolve `--layout NAME`: a path to a standalone layouts file or an id in
/// the layouts file.
pub fn resolve_layout(file: &Path, selection: &LayoutSelection) -> Result<Layout, String> {
    match selection {
        LayoutSelection::Path(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| io_error(path, e))?;
            let doc = parse_layouts(&text, None).map_err(|error| error.to_string())?;
            doc.layouts
                .into_iter()
                .next()
                .ok_or_else(|| format!("{}: no layout entry", path.display()))
        }
        LayoutSelection::Id(id) => {
            let doc = load_or_empty(file)?;
            find(&doc, id).cloned()
        }
    }
}

/// `--delete-layout NAME [--yes]`: removes one entry atomically. Without
/// `--yes` (non-interactive) it refuses with a usage error.
pub fn delete_layout_cmd(file: &Path, name: &str, yes: bool) -> Result<String, String> {
    if !yes {
        return Err(format!(
            "refusing to delete layout `{name}` without --yes (non-interactive)"
        ));
    }
    let removed = delete_layout(file, name).map_err(|error| error.to_string())?;
    if removed {
        Ok(format!("deleted layout `{name}`"))
    } else {
        Err(format!("layout `{name}` not found"))
    }
}

/// `--save-layout NAME --from-layout SRC [options] [--force]`.
pub fn save_layout_cmd(
    file: &Path,
    name: &str,
    from: &LayoutSelection,
    options: SaveOptions,
    force: bool,
) -> Result<String, String> {
    let source = resolve_layout(file, from)?;
    let copy = copy_layout(&source, name, options).map_err(|error| error.to_string())?;
    save_layout(file, copy, force).map_err(|error| error.to_string())?;
    Ok(format!("saved layout `{name}`"))
}

/// `--export-layout NAME PATH`: writes one normalized layout TOML.
pub fn export_layout(file: &Path, name: &str, path: &Path) -> Result<String, String> {
    let doc = load_or_empty(file)?;
    let layout = find(&doc, name)?;
    let normalized = normalize_for_save(
        layout,
        SaveOptions {
            with_start_locations: true,
            save_commands: true,
        },
    )
    .map_err(|error| error.to_string())?;
    let one = LayoutsFile {
        version: doc.version,
        layouts: vec![normalized],
    };
    save_layouts(path, &one).map_err(|error| error.to_string())?;
    Ok(format!("exported layout `{name}` to {}", path.display()))
}

/// `--import-layout PATH [--rename NEW_ID]`: adds a layout from a standalone
/// layouts TOML (or a layouts file with one layout).
pub fn import_layout(
    file: &Path,
    path: &Path,
    rename: Option<&str>,
    force: bool,
) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| io_error(path, e))?;
    let doc = parse_layouts(&text, None).map_err(|error| error.to_string())?;
    let mut layout = doc
        .layouts
        .into_iter()
        .next()
        .ok_or_else(|| format!("{}: no layout entry", path.display()))?;
    if let Some(new_id) = rename {
        layout.id = new_id.to_string();
    }
    let id = layout.id.clone();
    save_layout(file, layout, force).map_err(|error| error.to_string())?;
    Ok(format!("imported layout `{id}`"))
}

/// `--save-layout` requires `--from-layout`: validated by the caller.
pub fn require_from_layout(
    name: &str,
    from: Option<&LayoutSelection>,
) -> Result<LayoutSelection, String> {
    from.cloned()
        .ok_or_else(|| format!("--save-layout {name} requires --from-layout SRC"))
}
