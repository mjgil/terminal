// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Layout CLI verb tests (task 34): parsing all verbs, headless commands,
//! missing-id suggestions, overwrite/delete protection, conflicts rejected
//! before side effects, path-like --layout, --save-layout without
//! --from-layout rejected.

use terminal::layout_cli::{
    delete_layout_cmd, export_layout, import_layout, list_layouts, resolve_layout, save_layout_cmd,
    show_layout, LayoutSelection, EXIT_ERROR, EXIT_OK, EXIT_USAGE,
};
use terminal::layout_cli_args::{parse_layout_args, LayoutVerb, ParsedCli};
use terminal_config::SaveOptions;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-cli-layouts-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const DOC: &str = r#"
version = 1

[[layout]]
id = "dev"
kind = "multipane"
description = "dev workspace"
[[layout.tabs]]
title = "app"
[layout.tabs.root]
type = "split"
axis = "horizontal"
ratio = 0.5
[layout.tabs.root.first]
type = "pane"
start_location = "~/src/app"
command = ["nvim"]
[layout.tabs.root.second]
type = "pane"

[[layout]]
id = "basic-tabs"
kind = "tabset"
[[layout.tabs]]
title = "shell 1"
[[layout.tabs]]
title = "shell 2"
"#;

fn seed(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("layouts.toml");
    std::fs::write(&path, DOC).unwrap();
    path
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn all_verbs_parse_into_layout_modes() {
    let parse = |list: &[&str]| parse_layout_args(&args(list)).unwrap().unwrap();
    assert_eq!(
        parse(&["--layout", "dev"]).verb,
        LayoutVerb::Launch(LayoutSelection::Id("dev".to_string()))
    );
    assert_eq!(
        parse(&["--tabs", "basic-tabs"]).verb,
        LayoutVerb::Tabs(LayoutSelection::Id("basic-tabs".to_string()))
    );
    assert_eq!(
        parse(&["--multipane", "dev"]).verb,
        LayoutVerb::Multipane(LayoutSelection::Id("dev".to_string()))
    );
    let list = parse(&["--list-layouts", "--layouts-file", "/tmp/x.toml"]);
    assert_eq!(list.verb, LayoutVerb::List);
    assert_eq!(
        list.layouts_file,
        Some(std::path::PathBuf::from("/tmp/x.toml"))
    );
    assert_eq!(
        parse(&["--show-layout", "dev"]).verb,
        LayoutVerb::Show("dev".to_string())
    );
    assert_eq!(
        parse(&["--delete-layout", "dev", "--yes"]).verb,
        LayoutVerb::Delete {
            name: "dev".to_string(),
            yes: true
        }
    );
    assert_eq!(
        parse(&["--save-layout", "copy", "--from-layout", "dev"]).verb,
        LayoutVerb::Save {
            name: "copy".to_string(),
            from: Some(LayoutSelection::Id("dev".to_string())),
            options: SaveOptions::default(),
            force: false,
        }
    );
    assert_eq!(
        parse(&[
            "--save-layout",
            "copy",
            "--from-layout",
            "dev",
            "--with-start-locations",
            "--save-commands",
            "--force",
        ])
        .verb,
        LayoutVerb::Save {
            name: "copy".to_string(),
            from: Some(LayoutSelection::Id("dev".to_string())),
            options: SaveOptions {
                with_start_locations: true,
                save_commands: true,
            },
            force: true,
        }
    );
    assert_eq!(
        parse(&["--export-layout", "dev", "out.toml"]).verb,
        LayoutVerb::Export {
            name: "dev".to_string(),
            path: std::path::PathBuf::from("out.toml")
        }
    );
    assert_eq!(
        parse(&["--import-layout", "in.toml", "--rename", "new"]).verb,
        LayoutVerb::Import {
            path: std::path::PathBuf::from("in.toml"),
            rename: Some("new".to_string()),
            force: false,
        }
    );
    // No layout verb -> None (plain run).
    assert!(parse_layout_args(&args(&[])).unwrap().is_none());
}

#[test]
fn path_like_layout_arguments_are_accepted() {
    let path = LayoutSelection::parse("/tmp/dev.toml");
    assert_eq!(
        path,
        LayoutSelection::Path(std::path::PathBuf::from("/tmp/dev.toml"))
    );
    assert_eq!(
        LayoutSelection::parse("layouts/standalone.toml"),
        LayoutSelection::Path(std::path::PathBuf::from("layouts/standalone.toml"))
    );
    assert_eq!(
        LayoutSelection::parse("dev"),
        LayoutSelection::Id("dev".to_string())
    );
}

#[test]
fn conflicting_flags_are_rejected_before_side_effects() {
    for conflict in [
        vec!["--layout", "dev", "--list-layouts"],
        vec!["--show-layout", "dev", "--delete-layout", "dev"],
        vec!["--tabs", "x", "--multipane", "y"],
        vec!["--save-layout", "a", "--save-layout", "b"],
    ] {
        let err = parse_layout_args(&args(&conflict)).unwrap_err();
        assert!(err.contains("conflicting"), "{conflict:?}: {err}");
    }
    // --save-layout without --from-layout is rejected.
    let err = parse_layout_args(&args(&["--save-layout", "copy"])).unwrap_err();
    assert!(err.contains("--from-layout"), "{err}");
    // --from-layout without --save-layout is rejected.
    let err = parse_layout_args(&args(&["--from-layout", "dev"])).unwrap_err();
    assert!(err.contains("--save-layout"), "{err}");
    // Location options outside save are rejected.
    let err = parse_layout_args(&args(&["--with-start-locations"])).unwrap_err();
    assert!(err.contains("--save-layout"), "{err}");
    // --with and --no conflict.
    let err = parse_layout_args(&args(&[
        "--save-layout",
        "c",
        "--from-layout",
        "dev",
        "--with-start-locations",
        "--no-start-locations",
    ]))
    .unwrap_err();
    assert!(err.contains("conflict"), "{err}");
    // --rename outside import is rejected.
    let err = parse_layout_args(&args(&["--rename", "x"])).unwrap_err();
    assert!(err.contains("--import-layout"), "{err}");
    // Missing value.
    let err = parse_layout_args(&args(&["--show-layout"])).unwrap_err();
    assert!(err.contains("requires a value"), "{err}");
    // Unknown option.
    let err = parse_layout_args(&args(&["--nope"])).unwrap_err();
    assert!(err.contains("unknown option"), "{err}");
}

#[test]
fn list_and_show_are_headless_and_report_expected_output() {
    let dir = temp_dir("list");
    let file = seed(&dir);
    let listing = list_layouts(&file).unwrap();
    let lines: Vec<&str> = listing.lines().collect();
    assert_eq!(lines[0], "id\tkind\ttabs\tpanes\tdescription");
    assert!(
        lines[1].starts_with("dev\tmultipane\t1\t2\tdev workspace"),
        "{listing}"
    );
    assert!(
        lines[2].starts_with("basic-tabs\ttabset\t2\t2\t"),
        "{listing}"
    );
    let shown = show_layout(&file, "dev").unwrap();
    assert!(shown.contains("id = \"dev\""));
    assert!(shown.contains("type = \"split\""));
    // Missing id lists near matches/available.
    let err = show_layout(&file, "de").unwrap_err();
    assert!(err.contains("not found") && err.contains("dev"), "{err}");
    let err = show_layout(&file, "zzz").unwrap_err();
    assert!(err.contains("available: dev, basic-tabs"), "{err}");
}

#[test]
fn delete_requires_yes_and_removes_the_entry() {
    let dir = temp_dir("delete");
    let file = seed(&dir);
    let err = delete_layout_cmd(&file, "dev", false).unwrap_err();
    assert!(err.contains("--yes"), "{err}");
    // Nothing removed without --yes.
    assert!(list_layouts(&file).unwrap().contains("dev"));
    assert!(delete_layout_cmd(&file, "dev", true)
        .unwrap()
        .contains("deleted"));
    assert!(!list_layouts(&file).unwrap().contains("dev"));
    let err = delete_layout_cmd(&file, "dev", true).unwrap_err();
    assert!(err.contains("not found"), "{err}");
}

#[test]
fn save_layout_copies_with_options_and_protects_overwrite() {
    let dir = temp_dir("save");
    let file = seed(&dir);
    // Copy with defaults strips start locations and commands.
    save_layout_cmd(
        &file,
        "dev-copy",
        &LayoutSelection::Id("dev".to_string()),
        SaveOptions::default(),
        false,
    )
    .unwrap();
    let copy = resolve_layout(&file, &LayoutSelection::Id("dev-copy".to_string())).unwrap();
    assert_eq!(copy.id, "dev-copy");
    // Without --force, overwriting the existing id is refused.
    let err = save_layout_cmd(
        &file,
        "dev-copy",
        &LayoutSelection::Id("dev".to_string()),
        SaveOptions::default(),
        false,
    )
    .unwrap_err();
    assert!(err.contains("--force"), "{err}");
    // With --force and --with-start-locations/--save-commands the copy keeps
    // them.
    save_layout_cmd(
        &file,
        "dev-copy",
        &LayoutSelection::Id("dev".to_string()),
        SaveOptions {
            with_start_locations: true,
            save_commands: true,
        },
        true,
    )
    .unwrap();
    let shown = show_layout(&file, "dev-copy").unwrap();
    assert!(shown.contains("~/src/app"), "{shown}");
    assert!(shown.contains("nvim"), "{shown}");
    // The original layout is preserved.
    assert!(show_layout(&file, "dev").unwrap().contains("id = \"dev\""));
}

#[test]
fn export_and_import_round_trip_a_standalone_layout() {
    let dir = temp_dir("export");
    let file = seed(&dir);
    let exported = dir.join("dev-export.toml");
    export_layout(&file, "dev", &exported).unwrap();
    assert!(exported.exists());
    // Path-like --layout resolves the standalone file (LAY-6).
    let layout = resolve_layout(&file, &LayoutSelection::Path(exported.clone())).unwrap();
    assert_eq!(layout.id, "dev");
    // Import under a new name into a fresh layouts file.
    let target = dir.join("other").join("layouts.toml");
    import_layout(&target, &exported, Some("imported-dev"), false).unwrap();
    let listing = list_layouts(&target).unwrap();
    assert!(listing.contains("imported-dev\tmultipane"), "{listing}");
    // Importing again without --force is refused.
    let err = import_layout(&target, &exported, Some("imported-dev"), false).unwrap_err();
    assert!(err.contains("--force"), "{err}");
    // Exit codes constants are documented and distinct.
    assert_eq!((EXIT_OK, EXIT_ERROR, EXIT_USAGE), (0, 1, 2));
}

#[test]
fn parse_returns_layouts_file_override_for_headless_runs() {
    let parsed = parse_layout_args(&args(&[
        "--show-layout",
        "dev",
        "--layouts-file",
        "/tmp/alt-layouts.toml",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(
        parsed,
        ParsedCli {
            verb: LayoutVerb::Show("dev".to_string()),
            layouts_file: Some(std::path::PathBuf::from("/tmp/alt-layouts.toml")),
        }
    );
}
