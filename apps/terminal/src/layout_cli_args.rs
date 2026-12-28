// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Argument parsing for the layout CLI verbs (task 34), separate from the
//! crate-level `cli.rs` dispatch so conflicts/usage errors are detected
//! before any side effect.

use std::path::PathBuf;

use terminal_config::SaveOptions;

/// Borrowed from `crate::layout_cli`: re-exported for convenience.
pub use crate::layout_cli::LayoutSelection;

/// A parsed layout CLI verb.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutVerb {
    Launch(LayoutSelection),
    Tabs(LayoutSelection),
    Multipane(LayoutSelection),
    List,
    Show(String),
    Delete {
        name: String,
        yes: bool,
    },
    Save {
        name: String,
        from: Option<LayoutSelection>,
        options: SaveOptions,
        force: bool,
    },
    Export {
        name: String,
        path: PathBuf,
    },
    Import {
        path: PathBuf,
        rename: Option<String>,
        force: bool,
    },
}

/// Fully parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCli {
    pub verb: LayoutVerb,
    pub layouts_file: Option<PathBuf>,
}

/// Parse layout-related arguments. Returns `Err(message)` for conflicts or
/// missing values (exit code 2) before any side effect.
pub fn parse_layout_args(args: &[String]) -> Result<Option<ParsedCli>, String> {
    let mut layouts_file: Option<PathBuf> = None;
    let mut layout: Option<String> = None;
    let mut tabs: Option<String> = None;
    let mut multipane: Option<String> = None;
    let mut list = false;
    let mut show: Option<String> = None;
    let mut delete: Option<String> = None;
    let mut save: Option<String> = None;
    let mut from: Option<String> = None;
    let mut export: Option<String> = None;
    let mut export_path: Option<String> = None;
    let mut import: Option<String> = None;
    let mut rename: Option<String> = None;
    let mut with_start_locations = false;
    let mut no_start_locations = false;
    let mut save_commands = false;
    let mut force = false;
    let mut yes = false;

    let mut index = 0;
    let take_value = |flag: &str, index: &mut usize| -> Result<String, String> {
        *index += 1;
        args.get(*index)
            .cloned()
            .ok_or_else(|| format!("{flag} requires a value"))
    };
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--layout" => layout = Some(take_value(arg, &mut index)?),
            "--tabs" => tabs = Some(take_value(arg, &mut index)?),
            "--multipane" => multipane = Some(take_value(arg, &mut index)?),
            "--list-layouts" => list = true,
            "--show-layout" => show = Some(take_value(arg, &mut index)?),
            "--delete-layout" => delete = Some(take_value(arg, &mut index)?),
            "--save-layout" => {
                if save.is_some() {
                    return Err(
                        "conflicting options: --save-layout given more than once".to_string()
                    );
                }
                save = Some(take_value(arg, &mut index)?);
            }
            "--from-layout" => from = Some(take_value(arg, &mut index)?),
            "--export-layout" => {
                export = Some(take_value(arg, &mut index)?);
                export_path = Some(take_value(arg, &mut index)?);
            }
            "--import-layout" => import = Some(take_value(arg, &mut index)?),
            "--rename" => rename = Some(take_value(arg, &mut index)?),
            "--with-start-locations" => with_start_locations = true,
            "--no-start-locations" => no_start_locations = true,
            "--save-commands" => save_commands = true,
            "--force" => force = true,
            "--yes" => yes = true,
            "--layouts-file" => layouts_file = Some(PathBuf::from(take_value(arg, &mut index)?)),
            other => {
                if other.starts_with("--")
                    && !matches!(
                        other,
                        "--clear-history"
                            | "--automation-run"
                            | "--check"
                            | "--help"
                            | "--version"
                            | "--memory-report"
                            | "--memory-max"
                            | "--strict-start-locations"
                            | "--json"
                    )
                {
                    return Err(format!("unknown option `{other}`"));
                }
            }
        }
        index += 1;
    }

    // `--clear-history` is handled by the crate-level `cli` dispatch; layout
    // parsing only sees it when there is no layout verb, so treat it (and the
    // bare `--yes`) as unknown-to-layout and return None.
    if args
        .iter()
        .any(|arg| arg == "--clear-history" || arg == "--memory-report" || arg == "--memory-max")
    {
        return Ok(None);
    }

    // Collect the verbs in use and reject conflicts.
    let mut verbs: Vec<&str> = Vec::new();
    if layout.is_some() {
        verbs.push("--layout");
    }
    if tabs.is_some() {
        verbs.push("--tabs");
    }
    if multipane.is_some() {
        verbs.push("--multipane");
    }
    if list {
        verbs.push("--list-layouts");
    }
    if show.is_some() {
        verbs.push("--show-layout");
    }
    if delete.is_some() {
        verbs.push("--delete-layout");
    }
    if save.is_some() {
        verbs.push("--save-layout");
    }
    if export.is_some() {
        verbs.push("--export-layout");
    }
    if import.is_some() {
        verbs.push("--import-layout");
    }
    if verbs.len() > 1 {
        return Err(format!(
            "conflicting options: {} (choose exactly one layout verb)",
            verbs.join(", ")
        ));
    }
    if with_start_locations && no_start_locations {
        return Err("--with-start-locations and --no-start-locations conflict".to_string());
    }
    if from.is_some() && save.is_none() {
        return Err("--from-layout requires --save-layout NAME".to_string());
    }
    if save.is_some() && from.is_none() {
        return Err("--save-layout requires --from-layout SRC".to_string());
    }
    if (with_start_locations || no_start_locations || save_commands) && save.is_none() {
        return Err(
            "location/command options require --save-layout NAME --from-layout SRC".to_string(),
        );
    }
    if rename.is_some() && import.is_none() {
        return Err("--rename requires --import-layout PATH".to_string());
    }

    let options = SaveOptions {
        with_start_locations: with_start_locations && !no_start_locations,
        save_commands,
    };
    let verb = if let Some(value) = layout {
        LayoutVerb::Launch(LayoutSelection::parse(&value))
    } else if let Some(value) = tabs {
        LayoutVerb::Tabs(LayoutSelection::parse(&value))
    } else if let Some(value) = multipane {
        LayoutVerb::Multipane(LayoutSelection::parse(&value))
    } else if list {
        LayoutVerb::List
    } else if let Some(name) = show {
        LayoutVerb::Show(name)
    } else if let Some(name) = delete {
        LayoutVerb::Delete { name, yes }
    } else if let Some(name) = save {
        LayoutVerb::Save {
            name,
            from: from.map(|value| LayoutSelection::parse(&value)),
            options,
            force,
        }
    } else if let Some(name) = export {
        LayoutVerb::Export {
            name,
            path: PathBuf::from(export_path.unwrap_or_default()),
        }
    } else if let Some(path) = import {
        LayoutVerb::Import {
            path: PathBuf::from(path),
            rename,
            force,
        }
    } else {
        return Ok(None);
    };
    Ok(Some(ParsedCli { verb, layouts_file }))
}
