// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! terminal: a 0BSD cross-platform terminal emulator for macOS and Linux.

mod app;
use terminal::cli;

use eframe::egui;

fn main() -> eframe::Result<()> {
    match cli::parse(std::env::args().skip(1)) {
        cli::Mode::Help => {
            cli::print_help();
            return Ok(());
        }
        cli::Mode::Version => {
            println!("terminal {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        cli::Mode::Check => {
            std::process::exit(cli::run_check());
        }
        cli::Mode::MemoryReport { json } => {
            let (text, code) = terminal::memory::run_memory_report(json);
            println!("{text}");
            std::process::exit(code);
        }
        cli::Mode::ClearHistory { confirmed } => {
            std::process::exit(cli::run_clear_history(confirmed));
        }
        cli::Mode::Layout {
            verb,
            layouts_file,
            usage_error,
        } => {
            std::process::exit(cli::run_layout_cli(verb, layouts_file, usage_error));
        }
        cli::Mode::Run => {}
    }

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Terminal")
            .with_inner_size([960.0, 640.0])
            .with_min_inner_size([480.0, 320.0]),
        ..Default::default()
    };

    eframe::run_native(
        "terminal",
        native_options,
        Box::new(|cc| Ok(Box::new(app::TerminalApp::new(cc)))),
    )
}
