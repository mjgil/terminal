// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! In-app "Save Layout…" capture tests (task 36): capture a 3-pane tab and a
//! tabset; with/without starting locations; command provenance preserves
//! layout commands and excludes live commands unless opted in; tabset with
//! splits refusal; overwrite prompt and atomic write; round-trip parse.

use std::collections::BTreeMap;
use std::path::PathBuf;

use terminal::pane_tree::{IdGen, Node, SplitAxis};
use terminal::save_layout_ui::{
    capture_layout, save_captured, window_has_splits, CaptureOptions, CapturedPane, CapturedTab,
    CapturedWindow, KindChoice, SaveOutcome,
};
use terminal_config::{load_layouts, LayoutKind, PaneNode};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-save-layout-ui-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Fixture {
    window: CapturedWindow,
}

fn three_pane_window() -> Fixture {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let c = ids.next_pane();
    // root split horizontal: first = leaf(a); second = split vertical (b, c)
    let root = Node::Split {
        axis: SplitAxis::Horizontal,
        ratio: 0.6,
        first: Box::new(Node::leaf(a)),
        second: Box::new(Node::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.5,
            first: Box::new(Node::leaf(b)),
            second: Box::new(Node::leaf(c)),
        }),
    };
    let mut panes = BTreeMap::new();
    panes.insert(
        a,
        CapturedPane {
            title: Some("editor".to_string()),
            profile: Some("dev".to_string()),
            start_location: Some(PathBuf::from("/home/u/src/app")),
            layout_command: Some(vec!["nvim".to_string()]),
            live_command: Some(vec!["cargo".to_string(), "test".to_string()]),
            env: BTreeMap::new(),
            hold: None,
        },
    );
    panes.insert(
        b,
        CapturedPane {
            title: Some("shell".to_string()),
            profile: Some("default".to_string()),
            start_location: Some(PathBuf::from("/home/u/src/app")),
            layout_command: None,
            live_command: Some(vec!["ls".to_string()]),
            env: BTreeMap::new(),
            hold: None,
        },
    );
    panes.insert(c, CapturedPane::default());
    let tab = CapturedTab {
        title: "app".to_string(),
        root,
        panes,
    };
    let _ = (a, c);
    Fixture {
        window: CapturedWindow {
            tabs: vec![tab],
            active_tab: 0,
            active_panes: vec![b],
        },
    }
}

fn tabset_window() -> CapturedWindow {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let mut panes_a = BTreeMap::new();
    panes_a.insert(
        a,
        CapturedPane {
            title: Some("web".to_string()),
            start_location: Some(PathBuf::from("/home/u/web")),
            ..CapturedPane::default()
        },
    );
    let mut panes_b = BTreeMap::new();
    panes_b.insert(b, CapturedPane::default());
    CapturedWindow {
        tabs: vec![
            CapturedTab {
                title: "web".to_string(),
                root: Node::leaf(a),
                panes: panes_a,
            },
            CapturedTab {
                title: "api".to_string(),
                root: Node::leaf(b),
                panes: panes_b,
            },
        ],
        active_tab: 1,
        active_panes: vec![a, b],
    }
}

#[test]
fn capture_three_pane_tab_tree_ratios_titles_profiles_and_active_pane() {
    let fx = three_pane_window();
    assert!(window_has_splits(&fx.window));
    let layout = capture_layout(
        "saved",
        &fx.window,
        KindChoice::Auto,
        CaptureOptions::default(),
    )
    .unwrap();
    assert_eq!(layout.id, "saved");
    assert_eq!(layout.kind, LayoutKind::Multipane);
    assert_eq!(layout.active_tab, Some(0));
    // Focused pane is b: root.second.first (leaf order a, b, c).
    assert_eq!(layout.active_pane.as_deref(), Some("root.second.first"));
    assert_eq!(layout.tabs.len(), 1);
    let root = layout.tabs[0].root.as_ref().unwrap();
    match root {
        PaneNode::Split {
            ratio,
            first,
            second,
            ..
        } => {
            assert!((ratio - 0.6).abs() < 0.001);
            assert!(matches!(**first, PaneNode::Pane(_)));
            assert!(matches!(**second, PaneNode::Split { .. }));
        }
        other => panic!("expected split root, got {other:?}"),
    }
    // Titles and profiles captured; start locations/commands omitted by default.
    let PaneNode::Split { first, .. } = root else {
        panic!()
    };
    let PaneNode::Pane(pane) = &**first else {
        panic!()
    };
    assert_eq!(pane.title.as_deref(), Some("editor"));
    assert_eq!(pane.profile.as_deref(), Some("dev"));
    assert!(pane.start_location.is_none());
    assert!(pane.command.is_none());
}

#[test]
fn starting_locations_are_included_only_when_opted_in() {
    let fx = three_pane_window();
    let layout = capture_layout(
        "saved",
        &fx.window,
        KindChoice::Auto,
        CaptureOptions {
            include_start_locations: true,
            include_commands: false,
        },
    )
    .unwrap();
    let PaneNode::Split { first, .. } = layout.tabs[0].root.as_ref().unwrap() else {
        panic!()
    };
    let PaneNode::Pane(pane) = &**first else {
        panic!()
    };
    assert_eq!(pane.start_location.as_deref(), Some("/home/u/src/app"));
}

#[test]
fn provenance_preserves_layout_commands_and_excludes_live_commands_unless_opted_in() {
    let fx = three_pane_window();
    // Default: no commands saved at all.
    let layout = capture_layout(
        "saved",
        &fx.window,
        KindChoice::Auto,
        CaptureOptions::default(),
    )
    .unwrap();
    let PaneNode::Split { first, .. } = layout.tabs[0].root.as_ref().unwrap() else {
        panic!()
    };
    let PaneNode::Pane(pane) = &**first else {
        panic!()
    };
    assert!(pane.command.is_none());
    // Opt-in: layout-origin command (`nvim`) is preserved; the live shell
    // command (`cargo test`) is not captured when a layout command exists...
    let layout = capture_layout(
        "saved",
        &fx.window,
        KindChoice::Auto,
        CaptureOptions {
            include_start_locations: false,
            include_commands: true,
        },
    )
    .unwrap();
    let PaneNode::Split { first, .. } = layout.tabs[0].root.as_ref().unwrap() else {
        panic!()
    };
    let PaneNode::Pane(pane) = &**first else {
        panic!()
    };
    assert_eq!(pane.command, Some(vec!["nvim".to_string()]));
    // ...and a pane with only a live command (no layout provenance) keeps it
    // out unless the live command was explicitly provided, which never
    // happens implicitly in `CapturedPane`.
    let mut clean = fx.window.clone();
    for pane in clean.tabs[0].panes.values_mut() {
        pane.live_command = None;
    }
    let layout = capture_layout(
        "saved-clean",
        &clean,
        KindChoice::Auto,
        CaptureOptions {
            include_start_locations: false,
            include_commands: true,
        },
    )
    .unwrap();
    let PaneNode::Split { first, second, .. } = layout.tabs[0].root.as_ref().unwrap() else {
        panic!()
    };
    let PaneNode::Pane(pane) = &**first else {
        panic!()
    };
    assert_eq!(pane.command, Some(vec!["nvim".to_string()]));
    let PaneNode::Split {
        first: live_leaf, ..
    } = &**second
    else {
        panic!()
    };
    let PaneNode::Pane(live_pane) = &**live_leaf else {
        panic!()
    };
    assert!(live_pane.command.is_none(), "no live command captured");
}

#[test]
fn tabset_capture_single_pane_tabs_and_splits_refusal() {
    let window = tabset_window();
    assert!(!window_has_splits(&window));
    let layout =
        capture_layout("tabs", &window, KindChoice::Auto, CaptureOptions::default()).unwrap();
    assert_eq!(layout.kind, LayoutKind::Tabset);
    assert_eq!(layout.tabs.len(), 2);
    assert_eq!(layout.active_tab, Some(1));
    assert!(layout.active_pane.is_none());
    assert_eq!(layout.tabs[0].title.as_deref(), Some("web"));
    // Start locations omitted by default, included when opted in.
    assert!(layout.tabs[0].start_location.is_none());
    let with_locations = capture_layout(
        "tabs",
        &window,
        KindChoice::Auto,
        CaptureOptions {
            include_start_locations: true,
            include_commands: false,
        },
    )
    .unwrap();
    assert_eq!(
        with_locations.tabs[0].start_location.as_deref(),
        Some("/home/u/web")
    );
    // Tabset with splits is refused and suggests multipane.
    let fx = three_pane_window();
    let err = capture_layout(
        "bad",
        &fx.window,
        KindChoice::Tabset,
        CaptureOptions::default(),
    )
    .unwrap_err();
    assert!(err.contains("tabset") && err.contains("multipane"), "{err}");
    // Auto chooses multipane when splits exist.
    let auto = capture_layout(
        "ok",
        &fx.window,
        KindChoice::Auto,
        CaptureOptions::default(),
    )
    .unwrap();
    assert_eq!(auto.kind, LayoutKind::Multipane);
}

#[test]
fn save_captured_prompts_for_overwrite_and_writes_atomically() {
    let dir = temp_dir("save");
    let path = dir.join("layouts.toml");
    let fx = three_pane_window();
    let layout = capture_layout(
        "saved",
        &fx.window,
        KindChoice::Auto,
        CaptureOptions::default(),
    )
    .unwrap();
    // First save writes atomically.
    let outcome = save_captured(&path, &layout, CaptureOptions::default(), false).unwrap();
    assert_eq!(outcome, SaveOutcome::Saved(path.clone()));
    // Second save without force prompts for overwrite and leaves the file
    // unchanged.
    let before = std::fs::read_to_string(&path).unwrap();
    let outcome = save_captured(&path, &layout, CaptureOptions::default(), false).unwrap();
    assert_eq!(outcome, SaveOutcome::OverwritePrompt { path: path.clone() });
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    // With force the layout is replaced.
    let outcome = save_captured(&path, &layout, CaptureOptions::default(), true).unwrap();
    assert_eq!(outcome, SaveOutcome::Saved(path.clone()));
    // Round-trip parse of the saved file matches the captured layout.
    let loaded = load_layouts(&path, None).unwrap();
    assert_eq!(loaded.layouts.len(), 1);
    assert_eq!(loaded.layouts[0].id, "saved");
    assert_eq!(loaded.layouts[0].kind, LayoutKind::Multipane);
    assert_eq!(
        loaded.layouts[0].active_pane.as_deref(),
        Some("root.second.first")
    );
}

#[test]
fn empty_window_cannot_be_captured() {
    let window = CapturedWindow {
        tabs: Vec::new(),
        active_tab: 0,
        active_panes: Vec::new(),
    };
    assert!(capture_layout("x", &window, KindChoice::Auto, CaptureOptions::default()).is_err());
}
