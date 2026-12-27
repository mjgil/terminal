// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Provenance-aware layout save/load and atomic IO tests (task 32).

use terminal_config::{
    copy_layout, delete_layout, load_layouts, normalize_for_save, parse_layouts, save_layout,
    save_layouts, Layout, LayoutError, LayoutKind, LayoutsFile, PaneNode, PaneSpec, SaveOptions,
    SplitAxis, TabSpec, WindowGeometry,
};

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-config-save-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn multipane_layout(id: &str) -> Layout {
    Layout {
        id: id.to_string(),
        kind: LayoutKind::Multipane,
        name: Some("dev".to_string()),
        description: None,
        window: Some(WindowGeometry {
            width: 1200,
            height: 800,
        }),
        tabs: vec![TabSpec {
            title: Some("app".to_string()),
            root: Some(PaneNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.6,
                first: Box::new(PaneNode::Pane(PaneSpec {
                    title: None,
                    profile: Some("default".to_string()),
                    start_location: Some("~/src/app".to_string()),
                    command: Some(vec!["nvim".to_string()]),
                    env: Default::default(),
                    hold: None,
                })),
                second: Box::new(PaneNode::Pane(PaneSpec {
                    title: None,
                    profile: Some("default".to_string()),
                    start_location: Some("~/src/app".to_string()),
                    command: None,
                    env: Default::default(),
                    hold: None,
                })),
            }),
            ..TabSpec::default()
        }],
        active_tab: Some(0),
        active_pane: Some("root.first".to_string()),
    }
}

fn tabset_layout(id: &str) -> Layout {
    Layout {
        id: id.to_string(),
        kind: LayoutKind::Tabset,
        name: None,
        description: None,
        window: None,
        tabs: vec![TabSpec {
            title: Some("shell 1".to_string()),
            profile: Some("default".to_string()),
            start_location: Some("~/src/web".to_string()),
            command: None,
            ..TabSpec::default()
        }],
        active_tab: None,
        active_pane: None,
    }
}

#[test]
fn save_then_parse_round_trips_tree_tabs_and_active() {
    let dir = temp_dir("round-trip");
    let path = dir.join("layouts.toml");
    let layout = multipane_layout("dev");
    let file = LayoutsFile {
        version: 1,
        layouts: vec![layout.clone()],
    };
    save_layouts(&path, &file).unwrap();
    let loaded = load_layouts(&path, None).unwrap();
    assert_eq!(loaded, file);
    assert_eq!(loaded.layouts[0], layout);
}

#[test]
fn save_with_and_without_start_locations() {
    let layout = multipane_layout("dev");
    // Default omits start locations.
    let stripped = normalize_for_save(&layout, SaveOptions::default()).unwrap();
    let PaneNode::Split { first, .. } = stripped.tabs[0].root.as_ref().unwrap() else {
        panic!("expected split");
    };
    let PaneNode::Pane(pane) = first.as_ref() else {
        panic!("expected pane");
    };
    assert!(
        pane.start_location.is_none(),
        "start locations stripped by default"
    );
    // --with-start-locations keeps them.
    let kept = normalize_for_save(
        &layout,
        SaveOptions {
            with_start_locations: true,
            ..SaveOptions::default()
        },
    )
    .unwrap();
    let PaneNode::Split { first, .. } = kept.tabs[0].root.as_ref().unwrap() else {
        panic!("expected split");
    };
    let PaneNode::Pane(pane) = first.as_ref() else {
        panic!("expected pane");
    };
    assert_eq!(pane.start_location.as_deref(), Some("~/src/app"));
    // Tabset start locations follow the same option.
    let tabset = tabset_layout("tabs");
    let stripped = normalize_for_save(&tabset, SaveOptions::default()).unwrap();
    assert!(stripped.tabs[0].start_location.is_none());
    let kept = normalize_for_save(
        &tabset,
        SaveOptions {
            with_start_locations: true,
            ..SaveOptions::default()
        },
    )
    .unwrap();
    assert_eq!(kept.tabs[0].start_location.as_deref(), Some("~/src/web"));
}

#[test]
fn command_provenance_keeps_layout_commands_only_when_opted_in() {
    let layout = multipane_layout("dev");
    // Default: layout-origin commands are stripped from the saved copy.
    let stripped = normalize_for_save(&layout, SaveOptions::default()).unwrap();
    let PaneNode::Split { first, .. } = stripped.tabs[0].root.as_ref().unwrap() else {
        panic!();
    };
    let PaneNode::Pane(pane) = first.as_ref() else {
        panic!();
    };
    assert!(pane.command.is_none());
    // --save-commands opt-in keeps the layout's command (provenance).
    let saved = normalize_for_save(
        &layout,
        SaveOptions {
            save_commands: true,
            ..SaveOptions::default()
        },
    )
    .unwrap();
    let PaneNode::Split { first, .. } = saved.tabs[0].root.as_ref().unwrap() else {
        panic!();
    };
    let PaneNode::Pane(pane) = first.as_ref() else {
        panic!();
    };
    assert_eq!(pane.command, Some(vec!["nvim".to_string()]));
    // A live shell command can never be injected: there is no API parameter
    // for live commands, so normalize_for_save only ever preserves the
    // loaded layout's own command.
    let live = normalize_for_save(
        &layout,
        SaveOptions {
            with_start_locations: false,
            save_commands: false,
        },
    )
    .unwrap();
    let PaneNode::Split { second, .. } = live.tabs[0].root.as_ref().unwrap() else {
        panic!();
    };
    let PaneNode::Pane(pane) = second.as_ref() else {
        panic!();
    };
    assert!(pane.command.is_none());
}

#[test]
fn copy_layout_respects_strip_or_keep_start_locations() {
    let source = multipane_layout("dev");
    let stripped = copy_layout(&source, "dev-copy", SaveOptions::default()).unwrap();
    assert_eq!(stripped.id, "dev-copy");
    let PaneNode::Split { first, .. } = stripped.tabs[0].root.as_ref().unwrap() else {
        panic!();
    };
    let PaneNode::Pane(pane) = first.as_ref() else {
        panic!();
    };
    assert!(pane.start_location.is_none());
    let kept = copy_layout(
        &source,
        "dev-copy",
        SaveOptions {
            with_start_locations: true,
            save_commands: true,
        },
    )
    .unwrap();
    let PaneNode::Split { first, .. } = kept.tabs[0].root.as_ref().unwrap() else {
        panic!();
    };
    let PaneNode::Pane(pane) = first.as_ref() else {
        panic!();
    };
    assert_eq!(pane.start_location.as_deref(), Some("~/src/app"));
    assert_eq!(pane.command, Some(vec!["nvim".to_string()]));
}

#[test]
fn tabset_with_splits_is_refused_on_save() {
    let mut layout = tabset_layout("bad");
    layout.tabs[0].root = Some(PaneNode::Split {
        axis: SplitAxis::Vertical,
        ratio: 0.5,
        first: Box::new(PaneNode::Pane(PaneSpec::default())),
        second: Box::new(PaneNode::Pane(PaneSpec::default())),
    });
    let err = normalize_for_save(&layout, SaveOptions::default()).unwrap_err();
    let message = err.to_string();
    assert!(
        message.contains("tabset") && message.contains("multipane"),
        "{message}"
    );
}

#[test]
fn save_preserves_other_layouts_and_overwrite_needs_force() {
    let dir = temp_dir("preserve");
    let path = dir.join("layouts.toml");
    save_layout(&path, multipane_layout("dev"), false).unwrap();
    save_layout(&path, tabset_layout("tabs"), false).unwrap();
    let file = load_layouts(&path, None).unwrap();
    let ids: Vec<&str> = file.layouts.iter().map(|l| l.id.as_str()).collect();
    assert_eq!(ids, vec!["dev", "tabs"]);
    // Updating an existing layout without force is refused (LAY-8).
    let err = save_layout(&path, multipane_layout("dev"), false).unwrap_err();
    assert!(matches!(err, LayoutError::WouldOverwrite { .. }), "{err}");
    // With force the layout is replaced while the other stays.
    let mut updated = multipane_layout("dev");
    updated.name = Some("dev v2".to_string());
    save_layout(&path, updated.clone(), true).unwrap();
    let file = load_layouts(&path, None).unwrap();
    assert_eq!(file.layouts.len(), 2);
    assert_eq!(file.layouts[0].name.as_deref(), Some("dev v2"));
    assert_eq!(file.layouts[1].id, "tabs");
    // delete_layout removes one entry atomically.
    assert!(delete_layout(&path, "tabs").unwrap());
    assert!(!delete_layout(&path, "tabs").unwrap());
    let file = load_layouts(&path, None).unwrap();
    assert_eq!(file.layouts.len(), 1);
    assert_eq!(file.layouts[0].id, "dev");
}

#[test]
fn atomic_save_failure_leaves_the_original_unchanged() {
    let dir = temp_dir("atomic");
    let path = dir.join("layouts.toml");
    let original = LayoutsFile {
        version: 1,
        layouts: vec![multipane_layout("keep")],
    };
    save_layouts(&path, &original).unwrap();
    let before = std::fs::read_to_string(&path).unwrap();
    // Force a rename failure: the destination becomes a directory.
    let blocked = dir.join("blocked");
    std::fs::create_dir_all(blocked.join("layouts.toml")).unwrap();
    let other = LayoutsFile {
        version: 1,
        layouts: vec![tabset_layout("new")],
    };
    let result = save_layouts(&blocked.join("layouts.toml"), &other);
    assert!(result.is_err(), "rename onto a directory must fail");
    // No temp files are left behind and the original file is intact.
    let leftovers: Vec<String> = std::fs::read_dir(&blocked)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| name.contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
}

#[test]
fn saved_file_mode_is_0600_on_unix() {
    let dir = temp_dir("mode");
    let path = dir.join("layouts.toml");
    let file = LayoutsFile {
        version: 1,
        layouts: vec![multipane_layout("dev")],
    };
    save_layouts(&path, &file).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "layouts.toml must be 0600");
    }
}

#[test]
fn saved_document_parses_with_strict_profile_check() {
    let dir = temp_dir("strict");
    let path = dir.join("layouts.toml");
    let file = LayoutsFile {
        version: 1,
        layouts: vec![tabset_layout("tabs")],
    };
    save_layouts(&path, &file).unwrap();
    let loaded = parse_layouts(
        &std::fs::read_to_string(&path).unwrap(),
        Some(&["default".to_string()]),
    )
    .unwrap();
    assert_eq!(loaded, file);
}
