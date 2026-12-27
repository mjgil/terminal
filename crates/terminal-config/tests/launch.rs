// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Starting-location resolution and profile launch semantics tests
//! (task 33).

use std::collections::BTreeMap;

use terminal_config::{
    build_launch_plan, exit_behavior, merged_env, parse_layouts, parse_terminal_config,
    resolve_location, resolve_program, ConfigError, ExitBehavior, LaunchOptions, LayoutKind,
    LocationSource, PaneNode, Profile, ProfileSet, ResolveContext,
};

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-config-launch-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn context(home: &std::path::Path, inherit: &std::path::Path) -> ResolveContext {
    ResolveContext {
        home: Some(home.to_path_buf()),
        inherit: Some(inherit.to_path_buf()),
    }
}

#[test]
fn resolution_precedence_explicit_then_profile_then_inherit() {
    let home = temp_dir("home");
    let invoke = temp_dir("invoke");
    let explicit_dir = temp_dir("explicit");
    let profile_dir = temp_dir("profile");
    let ctx = context(&home, &invoke);
    let profile = Profile {
        start_location: Some(profile_dir.display().to_string()),
        ..Profile::default()
    };
    // Explicit pane beats profile.
    let (path, warning, source) = resolve_location(
        Some(&explicit_dir.display().to_string()),
        &profile,
        &ctx,
        false,
    )
    .unwrap();
    assert_eq!(path, explicit_dir);
    assert!(warning.is_none());
    assert_eq!(source, LocationSource::ExplicitPane);
    // Profile beats inherit.
    let (path, _, source) = resolve_location(None, &profile, &ctx, false).unwrap();
    assert_eq!(path, profile_dir);
    assert_eq!(source, LocationSource::Profile);
    // Inherit uses the invoking/focused cwd.
    let bare = Profile::default();
    let (path, _, source) = resolve_location(None, &bare, &ctx, false).unwrap();
    assert_eq!(path, invoke);
    assert_eq!(source, LocationSource::Inherit);
}

#[test]
fn literal_expansion_supports_tilde_home_absolute_relative_without_shell() {
    let home = temp_dir("home2");
    let invoke = temp_dir("invoke2");
    let sub = home.join("src");
    std::fs::create_dir_all(&sub).unwrap();
    let ctx = context(&home, &invoke);
    let bare = Profile::default();
    // `~` expands to $HOME.
    let (path, _, _) = resolve_location(Some("~"), &bare, &ctx, false).unwrap();
    assert_eq!(path, home);
    // `~/src` expands to $HOME/src.
    let (path, _, _) = resolve_location(Some("~/src"), &bare, &ctx, false).unwrap();
    assert_eq!(path, sub);
    // `home` literal resolves $HOME.
    let (path, _, _) = resolve_location(Some("home"), &bare, &ctx, false).unwrap();
    assert_eq!(path, home);
    // Absolute path used as-is.
    let (path, _, _) =
        resolve_location(Some(&sub.display().to_string()), &bare, &ctx, false).unwrap();
    assert_eq!(path, sub);
    // Relative path resolves against the invoking cwd.
    let rel_dir = invoke.join("rel");
    std::fs::create_dir_all(&rel_dir).unwrap();
    let (path, _, _) = resolve_location(Some("rel"), &bare, &ctx, false).unwrap();
    assert_eq!(path, rel_dir);
    // `$HOME` is NOT shell-expanded (literal, so the literal path does not
    // exist and falls back with a warning).
    let (path, warning, _) = resolve_location(Some("$HOME/x"), &bare, &ctx, false).unwrap();
    assert_ne!(path, home.join("x"));
    assert!(warning.is_some(), "literal $HOME is not expanded");
}

#[test]
fn deleted_directory_warns_and_falls_back_or_strict_aborts() {
    let home = temp_dir("home3");
    let invoke = temp_dir("invoke3");
    let ctx = context(&home, &invoke);
    let gone = invoke.join("deleted-dir");
    let value = gone.display().to_string();
    let bare = Profile::default();
    // Non-strict: fallback to invoking cwd with warning.
    let (path, warning, _) = resolve_location(Some(&value), &bare, &ctx, false).unwrap();
    assert_eq!(path, invoke);
    assert!(warning.unwrap().contains("unavailable"));
    // Strict: abort (LAY-3).
    let err = resolve_location(Some(&value), &bare, &ctx, true).unwrap_err();
    assert!(err.to_string().contains("strict"), "{err}");
}

#[test]
fn remote_ssh_locations_are_rejected_with_a_clear_error() {
    let home = temp_dir("home4");
    let invoke = temp_dir("invoke4");
    let ctx = context(&home, &invoke);
    let bare = Profile::default();
    let err = resolve_location(Some("ssh://host/path"), &bare, &ctx, false).unwrap_err();
    assert!(err.to_string().contains("remote"), "{err}");
}

#[test]
fn direct_command_program_is_resolved_via_env_path_and_missing_is_none() {
    let dir = temp_dir("bin");
    let program = dir.join("mytool");
    std::fs::write(&program, b"#!/bin/sh\n").unwrap();
    let mut env = BTreeMap::new();
    env.insert("PATH".to_string(), dir.display().to_string());
    assert_eq!(resolve_program("mytool", &env, None), Some(program.clone()));
    // Missing program yields None (failed pane state at launch).
    assert_eq!(resolve_program("does-not-exist-zzz", &env, None), None);
    // A path containing `/` is used directly.
    assert_eq!(
        resolve_program(&program.display().to_string(), &env, None),
        Some(program)
    );
    assert_eq!(resolve_program("", &env, None), None);
}

#[test]
fn env_merging_prefers_profile_then_pane_values() {
    let mut inherited = BTreeMap::new();
    inherited.insert("PATH".to_string(), "/usr/bin".to_string());
    inherited.insert("A".to_string(), "inherit".to_string());
    let mut profile_env = BTreeMap::new();
    profile_env.insert("A".to_string(), "profile".to_string());
    profile_env.insert("B".to_string(), "profile".to_string());
    let mut pane_env = BTreeMap::new();
    pane_env.insert("B".to_string(), "pane".to_string());
    let merged = merged_env(&inherited, &profile_env, &pane_env);
    assert_eq!(merged.get("PATH").map(String::as_str), Some("/usr/bin"));
    assert_eq!(merged.get("A").map(String::as_str), Some("profile"));
    assert_eq!(merged.get("B").map(String::as_str), Some("pane"));
}

#[test]
fn hold_flag_defaults_true_and_false_closes() {
    assert_eq!(exit_behavior(None), ExitBehavior::HoldBanner);
    assert_eq!(exit_behavior(Some(true)), ExitBehavior::HoldBanner);
    assert_eq!(exit_behavior(Some(false)), ExitBehavior::ClosePane);
}

const LAUNCH_LAYOUT: &str = r#"
version = 1

[[layout]]
id = "dev"
kind = "multipane"
name = "Dev"

[[layout.tabs]]
title = "app"

[layout.tabs.root]
type = "split"
axis = "horizontal"
ratio = 0.5

[layout.tabs.root.first]
type = "pane"
profile = "dev"
command = ["mytool", "-x"]
hold = false

[layout.tabs.root.second]
type = "pane"
start_location = "home"
"#;

#[test]
fn launch_plan_resolves_profile_env_command_cwd_and_exit_behavior() {
    let home = temp_dir("home5");
    let invoke = temp_dir("invoke5");
    let bin = temp_dir("bin5");
    let tool = bin.join("mytool");
    std::fs::write(&tool, b"#!/bin/sh\n").unwrap();
    let layout = parse_layouts(
        LAUNCH_LAYOUT,
        Some(&["default".to_string(), "dev".to_string()]),
    )
    .unwrap()
    .layouts
    .remove(0);
    let profile_doc = format!(
        "version = 1\n[profiles.dev]\nshell = \"/bin/sh\"\nstart_location = \"{invoke}\"\nenv = {{ FROM = \"profile\" }}\n",
        invoke = invoke.display()
    );
    let profiles = ProfileSet::from_file(parse_terminal_config(&profile_doc).unwrap(), None);
    let mut inherited = BTreeMap::new();
    inherited.insert("PATH".to_string(), bin.display().to_string());
    let ctx = context(&home, &invoke);
    let plan = build_launch_plan(
        &layout,
        &profiles,
        &ctx,
        &LaunchOptions::default(),
        &inherited,
        None,
    )
    .unwrap();
    assert_eq!(plan.len(), 2);
    // Pane 0: explicit profile `dev`, command `mytool -x`, hold=false, cwd
    // inherited from the profile start_location.
    let pane0 = &plan[0];
    assert_eq!(pane0.profile_name, "dev");
    assert_eq!(pane0.cwd, invoke);
    assert_eq!(
        pane0.command,
        Some(vec!["mytool".to_string(), "-x".to_string()])
    );
    assert_eq!(pane0.program, Some(tool));
    assert_eq!(pane0.env.get("FROM").map(String::as_str), Some("profile"));
    assert_eq!(pane0.exit, ExitBehavior::ClosePane);
    assert_eq!(pane0.source, LocationSource::Profile);
    // Pane 1: explicit start_location `home`, default profile, interactive
    // shell (no command), hold default true.
    let pane1 = &plan[1];
    assert_eq!(pane1.profile_name, "default");
    assert_eq!(pane1.cwd, home);
    assert_eq!(pane1.command, None);
    assert_eq!(pane1.program, None);
    assert_eq!(pane1.exit, ExitBehavior::HoldBanner);
    assert_eq!(pane1.source, LocationSource::ExplicitPane);
}

#[test]
fn strict_launch_aborts_the_whole_plan_before_any_pane_spawns() {
    let home = temp_dir("home6");
    let invoke = temp_dir("invoke6");
    let missing = invoke.join("gone").display().to_string();
    let doc = format!(
        r#"
version = 1
[[layout]]
id = "dev"
kind = "multipane"
[[layout.tabs]]
[layout.tabs.root]
type = "split"
axis = "horizontal"
ratio = 0.5
[layout.tabs.root.first]
type = "pane"
[layout.tabs.root.second]
type = "pane"
start_location = "{missing}"
"#
    );
    let layout = parse_layouts(&doc, None).unwrap().layouts.remove(0);
    let profiles = ProfileSet::builtin();
    let ctx = context(&home, &invoke);
    // Non-strict: plan has two panes, second with a fallback warning.
    let plan = build_launch_plan(
        &layout,
        &profiles,
        &ctx,
        &LaunchOptions::default(),
        &BTreeMap::new(),
        None,
    )
    .unwrap();
    assert_eq!(plan.len(), 2);
    assert!(plan[1].warning.is_some());
    // Strict: error and no plan returned.
    let strict = LaunchOptions {
        strict_start_locations: true,
    };
    let err =
        build_launch_plan(&layout, &profiles, &ctx, &strict, &BTreeMap::new(), None).unwrap_err();
    assert!(matches!(err, ConfigError::Schema { .. }), "{err}");
}

#[test]
fn unknown_profile_in_plan_lists_available_profiles() {
    let home = temp_dir("home7");
    let invoke = temp_dir("invoke7");
    let doc = r#"
version = 1
[[layout]]
id = "tabs"
kind = "tabset"
[[layout.tabs]]
title = "a"
profile = "missing-profile"
"#;
    let layout = parse_layouts(doc, None).unwrap().layouts.remove(0);
    assert_eq!(layout.kind, LayoutKind::Tabset);
    let mut package = layout;
    package.active_pane = None;
    let profiles = ProfileSet::builtin();
    let ctx = context(&home, &invoke);
    let err = build_launch_plan(
        &package,
        &profiles,
        &ctx,
        &LaunchOptions::default(),
        &BTreeMap::new(),
        None,
    )
    .unwrap_err();
    assert!(err.to_string().contains("unknown profile"), "{err}");
    assert!(
        err.to_string().contains("default"),
        "lists available names: {err}"
    );
}

#[test]
fn tabset_plan_has_one_pane_per_tab() {
    let home = temp_dir("home8");
    let invoke = temp_dir("invoke8");
    let doc = r#"
version = 1
[[layout]]
id = "basic-tabs"
kind = "tabset"
[[layout.tabs]]
title = "shell 1"
[[layout.tabs]]
title = "shell 2"
"#;
    let layout = parse_layouts(doc, None).unwrap().layouts.remove(0);
    let profiles = ProfileSet::builtin();
    let ctx = context(&home, &invoke);
    let plan = build_launch_plan(
        &layout,
        &profiles,
        &ctx,
        &LaunchOptions::default(),
        &BTreeMap::new(),
        None,
    )
    .unwrap();
    assert_eq!(plan.len(), 2);
    assert_eq!(plan[0].tab_index, 0);
    assert_eq!(plan[1].tab_index, 1);
    assert!(plan.iter().all(|pane| pane.cwd == invoke));
    let _ = PaneNode::Pane(terminal_config::PaneSpec::default());
}
