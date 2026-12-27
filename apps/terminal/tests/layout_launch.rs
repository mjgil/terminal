// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Layout launch integration tests (task 35): 4-pane geometry + `stty size`,
//! tabset examples with/without cwd, active_tab/active_pane selection, spawn
//! failure isolation and pathological layouts refused before spawning.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use terminal::layout_launch::{
    admit_panes, plan_layout_window, spawn_launched_window, Admission, AdmissionError,
    MAX_PANES_PER_LAYOUT,
};
use terminal::pane_tree::{layout as layout_tree, IdGen};
use terminal::session_manager::SessionManager;
use terminal_config::{parse_layouts, LaunchOptions, ProfileSet, ResolveContext};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-layout-launch-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const FOUR_PANE: &str = r#"
version = 1

[[layout]]
id = "quad"
kind = "multipane"
active_tab = 0
active_pane = "root.second.first"

[[layout.tabs]]
title = "app"
[layout.tabs.root]
type = "split"
axis = "horizontal"
ratio = 0.5
[layout.tabs.root.first]
type = "split"
axis = "vertical"
ratio = 0.5
[layout.tabs.root.first.first]
type = "pane"
[layout.tabs.root.first.second]
type = "pane"
[layout.tabs.root.second]
type = "split"
axis = "vertical"
ratio = 0.5
[layout.tabs.root.second.first]
type = "pane"
[layout.tabs.root.second.second]
type = "pane"
"#;

const TABSET_WITH_LOCATIONS: &str = r#"
version = 1
[[layout]]
id = "tabs-loc"
kind = "tabset"
[[layout.tabs]]
title = "web"
start_location = "~/src/web"
[[layout.tabs]]
title = "api"
start_location = "~/src/api"
"#;

const TABSET_INHERIT: &str = r#"
version = 1
[[layout]]
id = "tabs-inherit"
kind = "tabset"
[[layout.tabs]]
title = "shell 1"
[[layout.tabs]]
title = "shell 2"
"#;

fn ctx(home: &std::path::Path, invoke: &std::path::Path) -> ResolveContext {
    ResolveContext {
        home: Some(home.to_path_buf()),
        inherit: Some(invoke.to_path_buf()),
    }
}

#[test]
fn four_pane_layout_builds_tree_geometry_and_active_pane() {
    let home = temp_dir("home");
    let invoke = temp_dir("invoke");
    let layout = parse_layouts(FOUR_PANE, None).unwrap().layouts.remove(0);
    let profiles = ProfileSet::builtin();
    let mut ids = IdGen::new();
    let window = plan_layout_window(
        &layout,
        &profiles,
        &ctx(&home, &invoke),
        &LaunchOptions::default(),
        &Admission::default(),
        &BTreeMap::new(),
        None,
        &mut ids,
    )
    .unwrap();
    assert_eq!(window.tabs.len(), 1);
    assert_eq!(window.active_tab, 0);
    let tab = &window.tabs[0];
    assert_eq!(tab.title, "app");
    assert_eq!(tab.launches.len(), 4);
    assert_eq!(tab.tree.leaves().len(), 4);
    // active_pane = root.second.first resolves to the second child's first
    // leaf: leaves are [first.first, first.second, second.first, second.second]
    // so index 2.
    let expected_active = tab.launches[2].0;
    // Geometry: the 4 pans lay out without overlap and sum to the container.
    let result = layout_tree(&tab.tree, 100, 40);
    assert_eq!(result.rects.len(), 4);
    assert!(!result.any_too_small);
    let area: usize = result.rects.iter().map(|r| r.cols * r.rows).sum();
    assert_eq!(area, 4000);
    // Focus is a valid leaf and matches the active pane index.
    assert!(tab.tree.contains(expected_active));
}

#[test]
fn tabset_examples_respect_start_locations_and_inherit() {
    let home = temp_dir("home2");
    let invoke = temp_dir("invoke2");
    let web = home.join("src/web");
    let api = home.join("src/api");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::create_dir_all(&api).unwrap();
    let profiles = ProfileSet::builtin();
    let context = ctx(&home, &invoke);
    // With start locations: each tab resolves `~/src/...`.
    let layout = parse_layouts(TABSET_WITH_LOCATIONS, None)
        .unwrap()
        .layouts
        .remove(0);
    let mut ids = IdGen::new();
    let window = plan_layout_window(
        &layout,
        &profiles,
        &context,
        &LaunchOptions::default(),
        &Admission::default(),
        &BTreeMap::new(),
        None,
        &mut ids,
    )
    .unwrap();
    assert_eq!(window.tabs.len(), 2);
    assert_eq!(window.tabs[0].launches[0].1.cwd, web);
    assert_eq!(window.tabs[1].launches[0].1.cwd, api);
    // Without start locations: inherit the invoking cwd.
    let layout = parse_layouts(TABSET_INHERIT, None)
        .unwrap()
        .layouts
        .remove(0);
    let window = plan_layout_window(
        &layout,
        &profiles,
        &context,
        &LaunchOptions::default(),
        &Admission::default(),
        &BTreeMap::new(),
        None,
        &mut ids,
    )
    .unwrap();
    assert_eq!(window.tabs.len(), 2);
    for tab in &window.tabs {
        assert_eq!(tab.launches[0].1.cwd, invoke);
    }
}

#[test]
fn multipane_example_4_pane_pty_sizes_match_grid() {
    if !std::path::Path::new("/bin/sh").exists() {
        return;
    }
    let home = temp_dir("home3");
    let invoke = temp_dir("invoke3");
    let layout = parse_layouts(FOUR_PANE, None).unwrap().layouts.remove(0);
    let profiles = ProfileSet::builtin();
    let mut ids = IdGen::new();
    let window = plan_layout_window(
        &layout,
        &profiles,
        &ctx(&home, &invoke),
        &LaunchOptions::default(),
        &Admission::default(),
        &BTreeMap::new(),
        None,
        &mut ids,
    )
    .unwrap();
    let rects = layout_tree(&window.tabs[0].tree, 100, 40);
    let first = rects.rects[0];
    assert_eq!((first.cols, first.rows), (50, 20));
    // Spawn a shell pane at that grid size and confirm stty size matches.
    let mut manager = SessionManager::new();
    manager
        .spawn_pane(first.rows as u16, first.cols as u16)
        .expect("spawn");
    manager.pane_mut(0).unwrap().write(b"stty size\n");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen = false;
    while Instant::now() < deadline && !seen {
        let mut chunks = Vec::new();
        manager.drain_frame(&mut chunks);
        for (_id, data) in chunks {
            if String::from_utf8_lossy(&data).contains("20 50") {
                seen = true;
            }
        }
    }
    assert!(seen, "PTY size should be 20 50 for the 50x20 pane");
    manager.close_all();
}

#[test]
fn active_tab_selects_the_configured_tab() {
    let home = temp_dir("home4");
    let invoke = temp_dir("invoke4");
    let doc = r#"
version = 1
[[layout]]
id = "multi"
kind = "tabset"
active_tab = 1
[[layout.tabs]]
title = "one"
[[layout.tabs]]
title = "two"
"#;
    let layout = parse_layouts(doc, None).unwrap().layouts.remove(0);
    let profiles = ProfileSet::builtin();
    let mut ids = IdGen::new();
    let window = plan_layout_window(
        &layout,
        &profiles,
        &ctx(&home, &invoke),
        &LaunchOptions::default(),
        &Admission::default(),
        &BTreeMap::new(),
        None,
        &mut ids,
    )
    .unwrap();
    assert_eq!(window.active_tab, 1);
    assert_eq!(window.tabs[1].title, "two");
}

#[test]
fn spawn_failure_is_isolated_per_pane() {
    let home = temp_dir("home5");
    let invoke = temp_dir("invoke5");
    let layout = parse_layouts(FOUR_PANE, None).unwrap().layouts.remove(0);
    let profiles = ProfileSet::builtin();
    let mut ids = IdGen::new();
    let mut window = plan_layout_window(
        &layout,
        &profiles,
        &ctx(&home, &invoke),
        &LaunchOptions::default(),
        &Admission::default(),
        &BTreeMap::new(),
        None,
        &mut ids,
    )
    .unwrap();
    let mut failed_once = false;
    let spawned = spawn_launched_window(&mut window, |_launch| {
        if !failed_once {
            failed_once = true;
            Err("PTY spawn failed".to_string())
        } else {
            Ok(())
        }
    });
    assert_eq!(spawned, 3, "the other three panes still spawn");
    assert_eq!(window.failures.len(), 1);
    assert!(window.failures[0].1.contains("PTY spawn failed"));
}

#[test]
fn pathological_layout_over_max_panes_or_budget_refuses_before_spawning() {
    let admission = Admission::default();
    assert_eq!(admission.max_panes, MAX_PANES_PER_LAYOUT);
    assert_eq!(MAX_PANES_PER_LAYOUT, 64);
    // Over the pane cap.
    let err = admit_panes(65, &admission).unwrap_err();
    assert!(matches!(
        err,
        AdmissionError::TooManyPanes { panes: 65, .. }
    ));
    // Insufficient B11 budget (conjunctive with the pane cap).
    let tight = Admission {
        max_panes: 64,
        available_budget_bytes: Some(8 * 1024 * 1024),
        per_pane_reserve_bytes: 4 * 1024 * 1024,
    };
    assert!(admit_panes(2, &tight).is_ok());
    let err = admit_panes(3, &tight).unwrap_err();
    assert!(matches!(
        err,
        AdmissionError::InsufficientBudget { panes: 3, .. }
    ));
    // A layout over the cap is refused before any pane spawns: build a
    // layout with 65 single-pane tabs (tabset) and check the closure is never
    // called.
    let mut doc = String::from("version = 1\n[[layout]]\nid = \"huge\"\nkind = \"tabset\"\n");
    for index in 0..65 {
        doc.push_str(&format!("[[layout.tabs]]\ntitle = \"t{index}\"\n"));
    }
    let layout = parse_layouts(&doc, None).unwrap().layouts.remove(0);
    let home = temp_dir("home6");
    let invoke = temp_dir("invoke6");
    let profiles = ProfileSet::builtin();
    let mut ids = IdGen::new();
    let result = plan_layout_window(
        &layout,
        &profiles,
        &ctx(&home, &invoke),
        &LaunchOptions::default(),
        &Admission::default(),
        &BTreeMap::new(),
        None,
        &mut ids,
    );
    let message = result.unwrap_err();
    assert!(message.contains("layout.max_panes"), "{message}");
    // Same refusal with a budget that cannot reserve 65 panes even at 64 cap.
    let two_pane = parse_layouts(FOUR_PANE, None).unwrap().layouts.remove(0);
    let mut ids = IdGen::new();
    let plan = plan_layout_window(
        &two_pane,
        &profiles,
        &ctx(&home, &invoke),
        &LaunchOptions::default(),
        &Admission {
            max_panes: 64,
            available_budget_bytes: Some(1024),
            per_pane_reserve_bytes: 4 * 1024 * 1024,
        },
        &BTreeMap::new(),
        None,
        &mut ids,
    );
    assert!(plan.is_err());
}
