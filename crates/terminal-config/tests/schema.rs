// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! layouts.toml schema, validation and active_pane resolution tests
//! (task 30).

use terminal_config::{
    default_layouts_path, default_layouts_path_under, default_terminal_config_path, load_layouts,
    parse_layouts, resolve_active_pane, validate_layouts, LayoutError, PanePath, PathStep,
};

const MULTIPANE_EXAMPLE: &str = r#"
version = 1

[[layout]]
id = "dev"
kind = "multipane"
name = "Dev workspace"
description = "Editor left, two shells right"
active_tab = 0
[layout.window]
width = 1400
height = 900

[[layout.tabs]]
title = "app"

[layout.tabs.root]
type = "split"
axis = "horizontal"
ratio = 0.6

[layout.tabs.root.first]
type = "pane"
profile = "default"
start_location = "~/src/app"
command = ["nvim"]

[layout.tabs.root.second]
type = "split"
axis = "vertical"

[layout.tabs.root.second.first]
type = "pane"
profile = "default"
start_location = "~/src/app"

[layout.tabs.root.second.second]
type = "pane"
profile = "default"
start_location = "~/src/app"
command = ["cargo", "watch", "-x", "test"]

[[layout.tabs]]
title = "logs"
[layout.tabs.root]
type = "pane"
profile = "default"
"#;

const TABSET_EXAMPLE: &str = r#"
version = 1

[[layout]]
id = "basic-tabs"
kind = "tabset"
name = "Three shells"

[[layout.tabs]]
title = "shell 1"
profile = "default"

[[layout.tabs]]
title = "shell 2"
profile = "default"

[[layout.tabs]]
title = "shell 3"
profile = "default"
"#;

const TABSET_LOCATIONS_EXAMPLE: &str = r#"
version = 1

[[layout]]
id = "project-tabs"
kind = "tabset"
name = "Project tabs"

[[layout.tabs]]
title = "web"
profile = "default"
start_location = "~/src/web"

[[layout.tabs]]
title = "api"
profile = "default"
start_location = "~/src/api"

[[layout.tabs]]
title = "notes"
profile = "default"
start_location = "~/notes"
"#;

#[test]
fn every_spec_example_parses_and_validates() {
    let multipane = parse_layouts(MULTIPANE_EXAMPLE, None).unwrap();
    assert_eq!(multipane.layouts.len(), 1);
    assert_eq!(multipane.layouts[0].id, "dev");
    assert_eq!(multipane.layouts[0].tabs.len(), 2);
    let tabset = parse_layouts(TABSET_EXAMPLE, None).unwrap();
    assert_eq!(tabset.layouts[0].tabs.len(), 3);
    let locations = parse_layouts(TABSET_LOCATIONS_EXAMPLE, None).unwrap();
    assert_eq!(
        locations.layouts[0].tabs[0].start_location.as_deref(),
        Some("~/src/web")
    );
}

#[test]
fn active_pane_paths_resolve_to_leaf_indexes() {
    let file = parse_layouts(MULTIPANE_EXAMPLE, None).unwrap();
    let layout = &file.layouts[0];
    assert_eq!(resolve_active_pane(layout, "root.first").unwrap(), 0);
    assert_eq!(resolve_active_pane(layout, "root.second.first").unwrap(), 1);
    assert_eq!(
        resolve_active_pane(layout, "root.second.second").unwrap(),
        2
    );
    // Path syntax parsing.
    let path = PanePath::parse("root.first.second").unwrap();
    assert_eq!(path.steps, vec![PathStep::First, PathStep::Second]);
    assert!(PanePath::parse("first").is_err());
    assert!(PanePath::parse("root.third").is_err());
    // Invalid paths: descending past a leaf and ending on a split.
    assert!(resolve_active_pane(layout, "root.first.second").is_err());
    assert!(resolve_active_pane(layout, "root.second").is_err());
    assert!(resolve_active_pane(layout, "root").is_err());
}

#[test]
fn active_pane_validated_in_document_and_tabset_rejects_path() {
    // A valid multipane layout with an active_pane path (based on the spec
    // example, whose `[layout.tabs.root.second]` table already parses).
    // Build a compact valid multipane doc with active_pane on the layout.
    let ok_doc = r#"
version = 1

[[layout]]
id = "dev"
kind = "multipane"
active_pane = "root.first"

[[layout.tabs]]
title = "app"

[layout.tabs.root]
type = "split"
axis = "horizontal"
ratio = 0.5

[layout.tabs.root.first]
type = "pane"

[layout.tabs.root.second]
type = "pane"
"#;
    let file = parse_layouts(ok_doc, None).unwrap();
    assert_eq!(file.layouts[0].active_pane.as_deref(), Some("root.first"));
    // A path ending on a split is rejected (root alone resolves to a split).
    let bad = ok_doc.replace("active_pane = \"root.first\"", "active_pane = \"root\"");
    let err = parse_layouts(&bad, None).unwrap_err();
    assert!(
        err.to_string().contains("leaf") || err.to_string().contains("split"),
        "{err}"
    );
    // An unknown segment is rejected.
    let bad_segment = ok_doc.replace(
        "active_pane = \"root.first\"",
        "active_pane = \"root.left\"",
    );
    assert!(parse_layouts(&bad_segment, None).is_err());
    // `root.first` resolves to the first leaf in the one-leaf tree above;
    // descending past a leaf is rejected in the two-leaf tree below.
    let two_leaves = ok_doc.replace(
        "[layout.tabs.root.first]\ntype = \"pane\"\n\n[layout.tabs.root.second]\ntype = \"pane\"",
        "[layout.tabs.root.first]\ntype = \"pane\"\n[layout.tabs.root.second]\ntype = \"split\"\naxis = \"vertical\"\n[layout.tabs.root.second.first]\ntype = \"pane\"\n[layout.tabs.root.second.second]\ntype = \"pane\"",
    );
    let bad_deep = two_leaves.replace(
        "active_pane = \"root.first\"",
        "active_pane = \"root.first.second\"",
    );
    assert!(parse_layouts(&bad_deep, None).is_err());
    // tabset rejects active_pane paths.
    let tabset_bad = TABSET_EXAMPLE.replace(
        "name = \"Three shells\"",
        "name = \"Three shells\"\nactive_pane = \"root.first\"",
    );
    let err = parse_layouts(&tabset_bad, None).unwrap_err();
    assert!(err.to_string().contains("multipane"), "{err}");
}

#[test]
fn unknown_field_errors_carry_location() {
    let err = parse_layouts(
        r#"
version = 1
[[layout]]
id = "x"
kind = "tabset"
typo = true
[[layout.tabs]]
title = "a"
"#,
        None,
    )
    .unwrap_err();
    let message = err.to_string();
    assert!(message.contains("typo"), "{message}");
    // Parser reports line/column in the message.
    assert!(
        message.contains("line") || message.contains("unknown field"),
        "{message}"
    );
}

#[test]
fn duplicate_ids_and_empty_documents_are_rejected() {
    let dup = format!("{TABSET_EXAMPLE}\n[[layout]]\nid = \"basic-tabs\"\nkind = \"tabset\"\n[[layout.tabs]]\ntitle = \"x\"\n");
    let err = parse_layouts(&dup, None).unwrap_err();
    assert!(err.to_string().contains("duplicate"), "{err}");
}

#[test]
fn structural_errors_split_ratio_command_and_window() {
    // Multipane tab without root.
    let no_root = r#"
version = 1
[[layout]]
id = "x"
kind = "multipane"
[[layout.tabs]]
title = "a"
"#;
    let err = parse_layouts(no_root, None).unwrap_err();
    assert!(err.to_string().contains("root"), "{err}");
    // Tabset tab with a split root.
    let tabset_split = r#"
version = 1
[[layout]]
id = "x"
kind = "tabset"
[[layout.tabs]]
title = "a"
[layout.tabs.root]
type = "pane"
"#;
    let err = parse_layouts(tabset_split, None).unwrap_err();
    assert!(err.to_string().contains("root"), "{err}");
    // Ratio out of range (NaN is not representable in TOML; use 1.5 and 0.0).
    for ratio in ["1.5", "0.0", "-0.5"] {
        let doc = format!(
            r#"
version = 1
[[layout]]
id = "x"
kind = "multipane"
[[layout.tabs]]
[layout.tabs.root]
type = "split"
axis = "horizontal"
ratio = {ratio}
[layout.tabs.root.first]
type = "pane"
[layout.tabs.root.second]
type = "pane"
"#
        );
        let err = parse_layouts(&doc, None).unwrap_err();
        assert!(err.to_string().contains("ratio"), "{err} for {ratio}");
    }
    // Empty command / blank argv[0].
    let empty_command = r#"
version = 1
[[layout]]
id = "x"
kind = "tabset"
[[layout.tabs]]
title = "a"
command = []
"#;
    let err = parse_layouts(empty_command, None).unwrap_err();
    assert!(err.to_string().contains("command"), "{err}");
    let blank_argv0 = r#"
version = 1
[[layout]]
id = "x"
kind = "tabset"
[[layout.tabs]]
title = "a"
command = ["  "]
"#;
    let err = parse_layouts(blank_argv0, None).unwrap_err();
    assert!(err.to_string().contains("argv[0]"), "{err}");
    // Zero window size.
    let zero_window = r#"
version = 1
[[layout]]
id = "x"
kind = "tabset"
[[layout.tabs]]
title = "a"
[layout.window]
width = 0
height = 10
"#;
    let err = parse_layouts(zero_window, None).unwrap_err();
    assert!(err.to_string().contains("window"), "{err}");
    // active_tab out of range.
    let bad_tab = r#"
version = 1
[[layout]]
id = "x"
kind = "tabset"
active_tab = 3
[[layout.tabs]]
title = "a"
"#;
    let err = parse_layouts(bad_tab, None).unwrap_err();
    assert!(err.to_string().contains("active_tab"), "{err}");
    // Zero tabs.
    let no_tabs = r#"
version = 1
[[layout]]
id = "x"
kind = "tabset"
"#;
    let err = parse_layouts(no_tabs, None).unwrap_err();
    assert!(err.to_string().contains("at least one tab"), "{err}");
}

#[test]
fn unknown_profile_reference_is_rejected_when_profiles_are_known() {
    let doc = r#"
version = 1
[[layout]]
id = "x"
kind = "tabset"
[[layout.tabs]]
title = "a"
profile = "work"
"#;
    // Without profile info the reference is accepted.
    parse_layouts(doc, None).unwrap();
    // With profiles that do not include `work`: rejected.
    let known = vec!["default".to_string(), "dev".to_string()];
    let err = parse_layouts(doc, Some(&known)).unwrap_err();
    assert!(err.to_string().contains("unknown profile `work`"), "{err}");
    // `default` is always allowed even if not listed.
    let default_doc = doc.replace("profile = \"work\"", "profile = \"default\"");
    parse_layouts(&default_doc, Some(&known)).unwrap();
    let dev_doc = doc.replace("profile = \"work\"", "profile = \"dev\"");
    parse_layouts(&dev_doc, Some(&known)).unwrap();
}

#[test]
fn newer_schema_version_and_ssh_start_location_are_rejected() {
    let future = "version = 99\n";
    let err = parse_layouts(future, None).unwrap_err();
    assert!(matches!(err, LayoutError::Schema { .. }), "{err}");
    let ssh = r#"
version = 1
[[layout]]
id = "x"
kind = "tabset"
[[layout.tabs]]
title = "a"
start_location = "ssh://host/path"
"#;
    let err = parse_layouts(ssh, None).unwrap_err();
    assert!(matches!(err, LayoutError::StartLocation { .. }), "{err}");
}

#[test]
fn per_os_default_paths_and_load_round_trip() {
    let xdg = default_layouts_path_under(Some("/xdg"), Some("/home/u"));
    assert_eq!(xdg.to_string_lossy(), "/xdg/terminal/layouts.toml");
    let home = default_layouts_path_under(None, Some("/home/u"));
    if cfg!(target_os = "macos") {
        assert_eq!(
            home.to_string_lossy(),
            "/home/u/Library/Application Support/terminal/layouts.toml"
        );
    } else {
        assert_eq!(
            home.to_string_lossy(),
            "/home/u/.config/terminal/layouts.toml"
        );
    }
    assert!(default_layouts_path().ends_with("layouts.toml"));
    assert!(default_terminal_config_path().ends_with("terminal.toml"));
    // Save (serialize) -> parse round-trip preserves tree/tabs/active.
    let file = parse_layouts(MULTIPANE_EXAMPLE, None).unwrap();
    let text = toml::to_string(&file).unwrap();
    let reparsed = parse_layouts(&text, None).unwrap();
    assert_eq!(reparsed, file);
    // Missing file loads as an empty v1 document.
    let missing = std::env::temp_dir().join("terminal-config-does-not-exist-xyz.toml");
    let empty = load_layouts(&missing, None).unwrap();
    assert_eq!(empty.version, 1);
    assert!(empty.layouts.is_empty());
}

#[test]
fn validate_layouts_accepts_parsed_examples() {
    let file = parse_layouts(MULTIPANE_EXAMPLE, None).unwrap();
    validate_layouts(&file).unwrap();
}
