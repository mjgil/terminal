// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Minimal CLI dispatch for the terminal binary.

use terminal_core::Terminal;

pub enum Mode {
    Run,
    Help,
    Version,
    Check,
    /// `--clear-history`: remove the history database and its WAL/SHM
    /// sidecars, then exit (task 27). Confirmation is required unless the
    /// `--yes` flag is also passed on a TTY.
    ClearHistory {
        confirmed: bool,
    },
}

pub fn parse(args: impl Iterator<Item = String>) -> Mode {
    let mut mode = Mode::Run;
    let mut clear = false;
    let mut confirmed = false;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Mode::Help,
            "-V" | "--version" => return Mode::Version,
            "--check" => mode = Mode::Check,
            "--clear-history" => clear = true,
            "--yes" => confirmed = true,
            _ => {}
        }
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
