// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Minimal CLI dispatch for the terminal binary.

use terminal_core::Terminal;

pub enum Mode {
    Run {
        /// `--strict-start-locations`: abort the whole layout launch when a
        /// starting location is missing (LAY-3).
        strict_start_locations: bool,
    },
    Help,
    Version,
    Check,
    /// Layout CLI verb (task 34): dispatched headlessly by `main.rs`.
    Layout {
        verb: crate::layout_cli_args::LayoutVerb,
        layouts_file: Option<std::path::PathBuf>,
        usage_error: Option<String>,
    },
    /// `--memory-report [--json]`: print memory counters/RSS/pressure level.
    MemoryReport {
        json: bool,
    },
    /// `--memory-max SIZE`: launch under the optional hard cap (task 40).
    /// `Err` carries a usage error (invalid size).
    MemoryMax {
        size: Result<u64, String>,
    },
    /// `--clear-history`: remove the history database and its WAL/SHM
    /// sidecars, then exit (task 27). Confirmation is required unless the
    /// `--yes` flag is also passed on a TTY.
    ClearHistory {
        confirmed: bool,
    },
    /// `--automation-run`: drive the automation script named by
    /// `TERMINAL_AUTOMATION_SCRIPT` headlessly (no window) and exit.
    AutomationRun,
}

pub fn parse(args: impl Iterator<Item = String>) -> Mode {
    let list: Vec<String> = args.collect();
    for arg in &list {
        match arg.as_str() {
            "-h" | "--help" => return Mode::Help,
            "-V" | "--version" => return Mode::Version,
            _ => {}
        }
    }
    // Layout verbs are parsed first so conflicts are reported before any
    // side effect (exit code 2 in `run_layout_cli`).
    match crate::layout_cli_args::parse_layout_args(&list) {
        Ok(Some(parsed)) => {
            return Mode::Layout {
                verb: parsed.verb,
                layouts_file: parsed.layouts_file,
                usage_error: None,
            };
        }
        Ok(None) => {}
        Err(message) => {
            // Usage error: reported before any side effect (exit code 2).
            return Mode::Layout {
                verb: crate::layout_cli_args::LayoutVerb::List,
                layouts_file: None,
                usage_error: Some(message),
            };
        }
    }
    let mut strict_start_locations = false;
    for arg in &list {
        if arg == "--strict-start-locations" {
            strict_start_locations = true;
        }
    }
    let mut mode = Mode::Run {
        strict_start_locations,
    };
    let mut clear = false;
    let mut confirmed = false;
    let mut automation_run = false;
    let mut memory_report = false;
    let mut json = false;
    let mut memory_max: Option<String> = None;
    let mut index = 0;
    while index < list.len() {
        match list[index].as_str() {
            "--check" => {
                mode = Mode::Check;
            }
            "--automation-run" => automation_run = true,
            "--clear-history" => clear = true,
            "--yes" => confirmed = true,
            "--memory-report" => memory_report = true,
            "--json" => json = true,
            "--memory-max" => {
                index += 1;
                memory_max = Some(list.get(index).cloned().unwrap_or_default());
            }
            _ => {}
        }
        index += 1;
    }
    if let Some(raw) = memory_max {
        return Mode::MemoryMax {
            size: crate::memory_max::parse_memory_size(&raw),
        };
    }
    if memory_report {
        return Mode::MemoryReport { json };
    }
    if automation_run {
        return Mode::AutomationRun;
    }
    if clear {
        mode = Mode::ClearHistory { confirmed };
    }
    mode
}

pub fn print_help() {
    let version = env!("CARGO_PKG_VERSION");
    println!(
        "terminal {version}

A 0BSD cross-platform terminal emulator.

USAGE:
    terminal [OPTIONS]

OPTIONS:
    -h, --help          Print help
    -V, --version       Print version
        --check         Run a headless terminal-core smoke check and exit
        --clear-history Remove the local history database and WAL (asks for
                        confirmation unless --yes is given)
        --yes           Skip the --clear-history confirmation prompt

LAYOUTS:
        --layout NAME              Launch a saved layout (id or path)
        --tabs NAME                Launch a tabset layout by id
        --multipane NAME           Launch a multipane layout by id
        --list-layouts             Print the layouts table (headless)
        --show-layout NAME         Print one normalized layout TOML (headless)
        --delete-layout NAME       Delete one layout (requires --yes)
        --save-layout NAME --from-layout SRC [--with-start-locations |
            --no-start-locations] [--save-commands] [--force]
        --export-layout NAME PATH  Write one normalized layout TOML
        --import-layout PATH [--rename ID] [--force]
        --layouts-file PATH        Alternate layouts.toml location
        --automation-run           Drive TERMINAL_AUTOMATION_SCRIPT headlessly
                                   (no window) and exit; snapshots go to
                                   TERMINAL_AUTOMATION_OUT
        --memory-report            Print process memory metrics and component
                                   counters (add --json for JSON output)
        --memory-max SIZE          Launch inside a systemd user scope with
                                   MemoryMax=SIZE (Linux; requires a systemd
                                   user manager + cgroup v2 memory delegation
                                   + session bus; refused otherwise)
        --strict-start-locations   Abort a layout launch if any start_location
                                   is missing (LAY-3)

ENVIRONMENT:
    SHELL            Shell to spawn (default: /bin/sh)
    XDG_DATA_HOME    Overrides the history database location"
    );
}

pub fn run_check() -> i32 {
    let mut terminal = Terminal::new(2, 10);
    terminal.feed("ok\r\n");
    if terminal.line_text(0) == "ok" && terminal.cursor() == (1, 0) {
        println!("terminal-core ok");
        0
    } else {
        eprintln!("terminal-core check failed: {:?}", terminal.screen_text());
        1
    }
}

/// Run `--clear-history`: removes the history database and its WAL/SHM
/// sidecars (terminal-history `clear_history`). Returns the process exit
/// code. Reads no history text and prints only counts/paths.
pub fn run_clear_history(confirmed: bool) -> i32 {
    if !confirmed {
        eprintln!("refusing to clear history without confirmation; pass --yes");
        return 2;
    }
    let path = terminal_history::default_db_path();
    match terminal_history::clear_history(&path) {
        Ok(removed) => {
            if removed {
                println!("history cleared: {}", path.display());
            } else {
                println!("history already empty: {}", path.display());
            }
            0
        }
        Err(error) => {
            eprintln!("history clear failed: {error}");
            1
        }
    }
}

/// Run a layout CLI verb headlessly (task 34). Returns the documented exit
/// code: 0 success, 1 runtime error, 2 usage/conflict error.
pub fn run_layout_cli(
    verb: crate::layout_cli_args::LayoutVerb,
    layouts_file: Option<std::path::PathBuf>,
    usage_error: Option<String>,
) -> i32 {
    use crate::layout_cli::*;
    if let Some(message) = usage_error {
        eprintln!("terminal: {message}");
        return EXIT_USAGE;
    }
    let file = layouts_file.unwrap_or_else(terminal_config::default_layouts_path);
    let result: Result<String, String> = match verb {
        crate::layout_cli_args::LayoutVerb::List => list_layouts(&file),
        crate::layout_cli_args::LayoutVerb::Show(name) => show_layout(&file, &name),
        crate::layout_cli_args::LayoutVerb::Delete { name, yes } => {
            delete_layout_cmd(&file, &name, yes)
        }
        crate::layout_cli_args::LayoutVerb::Save {
            name,
            from,
            options,
            force,
        } => match require_from_layout(&name, from.as_ref()) {
            Ok(from) => save_layout_cmd(&file, &name, &from, options, force),
            Err(message) => {
                eprintln!("terminal: {message}");
                return EXIT_USAGE;
            }
        },
        crate::layout_cli_args::LayoutVerb::Export { name, path } => {
            export_layout(&file, &name, &path)
        }
        crate::layout_cli_args::LayoutVerb::Import {
            path,
            rename,
            force,
        } => import_layout(&file, &path, rename.as_deref(), force),
        crate::layout_cli_args::LayoutVerb::Launch(selection)
        | crate::layout_cli_args::LayoutVerb::Tabs(selection)
        | crate::layout_cli_args::LayoutVerb::Multipane(selection) => {
            // Launch verbs resolve the layout before opening a window; the
            // headless path validates and reports it.
            match resolve_layout(&file, &selection) {
                Ok(layout) => Ok(format!(
                    "layout `{}` resolved: {} tabs, {} panes",
                    layout.id,
                    layout.tabs.len(),
                    pane_count(&layout)
                )),
                Err(message) => Err(message),
            }
        }
    };
    match result {
        Ok(message) => {
            print!("{message}");
            if !message.ends_with('\n') {
                println!();
            }
            EXIT_OK
        }
        Err(message) => {
            eprintln!("terminal: {message}");
            EXIT_ERROR
        }
    }
}
