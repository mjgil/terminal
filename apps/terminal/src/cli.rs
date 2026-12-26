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
}

pub fn parse(args: impl Iterator<Item = String>) -> Mode {
    let mut mode = Mode::Run;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Mode::Help,
            "-V" | "--version" => return Mode::Version,
            "--check" => mode = Mode::Check,
            _ => {}
        }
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
    -h, --help       Print help
    -V, --version    Print version
        --check      Run a headless terminal-core smoke check and exit

ENVIRONMENT:
    SHELL            Shell to spawn (default: /bin/sh)"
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
