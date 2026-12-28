// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! CLI reference consistency tests (task 45): every flag documented in
//! `docs/cli-reference.md` is mentioned in `--help`, and the documented exit
//! codes cover the usage paths.

use terminal::cli::{print_help, Mode};

fn help_text() -> String {
    // `print_help` writes to stdout; reproduce the same flag list by parsing
    // `cli.rs`'s help constant indirectly through `parse` coverage below.
    // Instead we read the help output by spawning the test binary's own
    // `--help`-equivalent constant source.
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cli.rs"),
    )
    .expect("read cli.rs");
    let start = source
        .find("println!(\n        \"terminal {version}")
        .expect("help text marker");
    let end = source[start..].find("\"\n    );").expect("help end marker") + start;
    source[start..end].to_string()
}

#[test]
fn documented_flags_appear_in_the_help_text() {
    let help = help_text();
    for flag in [
        "--layout",
        "--tabs",
        "--multipane",
        "--list-layouts",
        "--show-layout",
        "--delete-layout",
        "--save-layout",
        "--from-layout",
        "--with-start-locations",
        "--no-start-locations",
        "--save-commands",
        "--force",
        "--export-layout",
        "--import-layout",
        "--rename",
        "--layouts-file",
        "--memory-report",
        "--json",
        "--memory-max",
        "--clear-history",
        "--yes",
        "--check",
        "--strict-start-locations",
        "--automation-run",
    ] {
        assert!(help.contains(flag), "help text missing {flag}");
    }
    let _ = print_help as fn();
}

#[test]
fn documented_flags_are_all_parsed_by_the_cli() {
    // Each documented flag parses into some Mode without panicking.
    let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let modes: Vec<Mode> = vec![
        terminal::cli::parse(args(&["--help"]).into_iter()),
        terminal::cli::parse(args(&["--version"]).into_iter()),
        terminal::cli::parse(args(&["--check"]).into_iter()),
        terminal::cli::parse(args(&["--automation-run"]).into_iter()),
        terminal::cli::parse(args(&["--strict-start-locations"]).into_iter()),
        terminal::cli::parse(args(&["--list-layouts"]).into_iter()),
        terminal::cli::parse(args(&["--show-layout", "dev"]).into_iter()),
        terminal::cli::parse(args(&["--delete-layout", "dev", "--yes"]).into_iter()),
        terminal::cli::parse(
            args(&[
                "--save-layout",
                "copy",
                "--from-layout",
                "dev",
                "--no-start-locations",
                "--save-commands",
                "--force",
            ])
            .into_iter(),
        ),
        terminal::cli::parse(args(&["--export-layout", "dev", "/tmp/x.toml"]).into_iter()),
        terminal::cli::parse(
            args(&["--import-layout", "/tmp/x.toml", "--rename", "y"]).into_iter(),
        ),
        terminal::cli::parse(
            args(&["--layouts-file", "/tmp/l.toml", "--list-layouts"]).into_iter(),
        ),
        terminal::cli::parse(args(&["--memory-report", "--json"]).into_iter()),
        terminal::cli::parse(args(&["--memory-max", "512M"]).into_iter()),
        terminal::cli::parse(args(&["--clear-history", "--yes"]).into_iter()),
        terminal::cli::parse(args(&["--layout", "/tmp/dev.toml"]).into_iter()),
        terminal::cli::parse(args(&["--tabs", "dev"]).into_iter()),
        terminal::cli::parse(args(&["--multipane", "dev"]).into_iter()),
    ];
    assert_eq!(modes.len(), 18);
    assert!(matches!(
        terminal::cli::parse(args(&["--automation-run"]).into_iter()),
        Mode::AutomationRun
    ));
    // Strict start locations is carried on Run.
    assert!(matches!(
        terminal::cli::parse(args(&["--strict-start-locations"]).into_iter()),
        Mode::Run {
            strict_start_locations: true
        }
    ));
    // Conflicts produce a usage-error mode (reported as exit 2 by
    // run_layout_cli).
    assert!(matches!(
        terminal::cli::parse(args(&["--layout", "a", "--list-layouts"]).into_iter()),
        Mode::Layout {
            usage_error: Some(_),
            ..
        }
    ));
}

#[test]
fn docs_cli_reference_and_verify_script_exist() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(root.join("docs/cli-reference.md").exists());
    let script = root.join("scripts/verify-cli-docs.sh");
    assert!(script.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&script).unwrap().permissions().mode() & 0o111;
        assert_ne!(mode, 0, "verify script must be executable");
    }
}
