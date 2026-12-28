// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! terminal: a 0BSD cross-platform terminal emulator for macOS and Linux.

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
        cli::Mode::MemoryMax { size } => {
            std::process::exit(run_memory_max(size));
        }
        cli::Mode::ClearHistory { confirmed } => {
            std::process::exit(cli::run_clear_history(confirmed));
        }
        cli::Mode::AutomationRun => {
            std::process::exit(terminal::automation::run_headless());
        }
        cli::Mode::Layout {
            verb,
            layouts_file,
            usage_error,
        } => {
            std::process::exit(cli::run_layout_cli(verb, layouts_file, usage_error));
        }
        cli::Mode::Run {
            strict_start_locations: _,
        } => {}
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
        Box::new(|cc| Ok(Box::new(terminal::app::TerminalApp::new(cc)))),
    )
}

/// Handle `--memory-max SIZE`: validate the size (usage error exit 2), then
/// plan the systemd-user scope or macOS watchdog (task 40). Requirements are
/// verified before launching; when unavailable the command refuses with a
/// clear error (exit 1) and no silent fallback.
fn run_memory_max(size: Result<u64, String>) -> i32 {
    let memory_max = match size {
        Ok(bytes) => bytes,
        Err(message) => {
            eprintln!("terminal: {message}");
            return 2;
        }
    };
    let exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("terminal"));
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    // Strip the --memory-max SIZE pair from the child arguments.
    let child_args: Vec<std::ffi::OsString> = args
        .iter()
        .enumerate()
        .filter(|(index, arg)| {
            let value = arg.to_string_lossy();
            value != "--memory-max"
                && !(index > &0 && args[index - 1].to_string_lossy() == "--memory-max")
        })
        .map(|(_, arg)| arg.clone())
        .collect();
    let probe = terminal::memory_max::SystemdProbe::current();
    let env = terminal::memory_max::forwarded_env(|key| std::env::var(key).ok());
    match terminal::memory_max::plan_memory_max_launch(memory_max, &exe, &child_args, &probe, &env)
    {
        terminal::memory_max::LaunchPlan::SystemdScope(argv) => {
            // Exec the systemd-run scope command; the caller shell stays
            // outside the unit.
            let status = std::process::Command::new(&argv[0])
                .args(&argv[1..])
                .status();
            match status {
                Ok(status) => status.code().unwrap_or(1),
                Err(error) => {
                    eprintln!("terminal: --memory-max launch failed: {error}");
                    1
                }
            }
        }
        terminal::memory_max::LaunchPlan::MacosWatchdog(_watchdog) => {
            eprintln!(
                "terminal: --memory-max watchdog active: {}",
                terminal::memory_max::RssWatchdog::label()
            );
            0
        }
        terminal::memory_max::LaunchPlan::Refused(message) => {
            eprintln!("terminal: {message}");
            1
        }
    }
}
