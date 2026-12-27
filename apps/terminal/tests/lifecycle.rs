// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Pane/tab lifecycle tests (task 15): spawn failure + retry without
//! corrupting the tree, close-focused moves focus, last pane closes tab,
//! confirmation states, exit banner actions, duplicate rules and
//! starting-location inheritance / missing-cwd fallback warnings.

use std::path::PathBuf;

use terminal::lifecycle::{
    duplicate_tab, fallback_cwd, resolve_start, split_start_cwd, CloseDecision, ClosePaneOutcome,
    DuplicateTabOutcome, Lifecycle, PaneState,
};
use terminal::pane_tree::{IdGen, SplitAxis, TabTree};
use terminal_config::ResolveContext;

fn temp_dir(name: &str) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("terminal-lifecycle-{}-{name}", std::process::id()));
    let _ = std::fs::create_dir_all(&path);
    path
}

#[test]
fn bad_shell_shows_failed_pane_and_retry_without_corrupting_tree() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let mut tree = TabTree::new(a);
    tree.split_focused(SplitAxis::Horizontal, b);
    let mut lifecycle = Lifecycle::new();
    lifecycle.add_running(a, None);
    lifecycle.add_running(b, None);
    // b fails to spawn (bad SHELL).
    lifecycle.on_spawn_failed(b, "spawn failed: SHELL=/nonexistent");
    let record = lifecycle.record(b).unwrap();
    let PaneState::Failed { message } = &record.state else {
        panic!("expected failed state");
    };
    assert!(message.contains("SHELL=/nonexistent"));
    assert!(record.can_retry());
    // Tree is unchanged by the failure.
    assert_eq!(tree.panes(), vec![a, b]);
    assert!(tree.validate().is_ok());
    // Retry returns a spawn request and returns the pane to Running.
    let request = lifecycle.retry(b).expect("retry request");
    assert_eq!(request.pane, b);
    assert_eq!(lifecycle.record(b).unwrap().state, PaneState::Running);
    // A running pane cannot be retried.
    assert!(lifecycle.retry(b).is_none());
    // Retrying a closed/unknown pane does nothing.
    assert!(lifecycle.retry(ids.next_pane()).is_none());
}

#[test]
fn closing_the_focused_pane_moves_focus() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let b = ids.next_pane();
    let c = ids.next_pane();
    let mut tree = TabTree::new(a);
    tree.split_focused(SplitAxis::Horizontal, b);
    tree.split_focused(SplitAxis::Vertical, c);
    let mut lifecycle = Lifecycle::new();
    for pane in [a, b, c] {
        lifecycle.add_running(pane, None);
    }
    assert_eq!(tree.focused, c);
    let decision = lifecycle.close_decision(c, false);
    assert_eq!(decision, CloseDecision::CloseNow);
    let outcome = lifecycle.close_pane(&mut tree, c);
    let ClosePaneOutcome::StillOpen { focused } = outcome else {
        panic!("expected still open");
    };
    assert_ne!(focused, c);
    assert!(tree.panes().contains(&focused));
    assert_eq!(tree.focused, focused);
    assert!(tree.validate().is_ok());
    assert!(lifecycle.record(c).is_none());
}

#[test]
fn closing_the_last_pane_closes_the_tab() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let mut tree = TabTree::new(a);
    let mut lifecycle = Lifecycle::new();
    lifecycle.add_running(a, None);
    let outcome = lifecycle.close_pane(&mut tree, a);
    assert_eq!(outcome, ClosePaneOutcome::TabClosed);
    // The caller closes the tab; the lifecycle registry no longer tracks it.
    assert!(lifecycle.record(a).is_none());
}

#[test]
fn close_confirmation_matches_child_and_foreground_state() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let mut lifecycle = Lifecycle::new();
    lifecycle.add_running(a, None);
    // Running child -> confirm when confirm_close is true.
    assert_eq!(lifecycle.close_decision(a, true), CloseDecision::Confirm);
    // confirm_close = false disables the prompt.
    assert_eq!(lifecycle.close_decision(a, false), CloseDecision::CloseNow);
    // Exited shell (no child) closes without confirmation.
    lifecycle.on_shell_exit(a, Some(0));
    assert_eq!(lifecycle.close_decision(a, true), CloseDecision::CloseNow);
    // Failed pane has no running child either.
    lifecycle.on_spawn_failed(a, "boom");
    assert_eq!(lifecycle.close_decision(a, true), CloseDecision::CloseNow);
}

#[test]
fn failed_pane_has_no_running_child_and_foreground_command_prompts() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let mut lifecycle = Lifecycle::new();
    lifecycle.add_running(a, None);
    lifecycle.on_shell_exit(a, Some(3));
    // A foreground command in the pane (OSC 133 C without D) still prompts.
    lifecycle.set_foreground_command(a, true);
    assert_eq!(lifecycle.close_decision(a, true), CloseDecision::Confirm);
    lifecycle.set_foreground_command(a, false);
    assert_eq!(lifecycle.close_decision(a, true), CloseDecision::CloseNow);
}

#[test]
fn exit_banner_offers_restart_and_close_actions() {
    let mut ids = IdGen::new();
    let a = ids.next_pane();
    let mut lifecycle = Lifecycle::new();
    lifecycle.add_running(a, Some(temp_dir("exit")));
    lifecycle.on_shell_exit(a, Some(130));
    let record = lifecycle.record(a).unwrap();
    let PaneState::Exited(exit) = record.state else {
        panic!("expected exited state");
    };
    assert_eq!(exit.code, Some(130));
    assert!(!record.child_alive);
    // Restart action re-spawns in the recorded cwd.
    let request = lifecycle.restart(a).expect("restart request");
    assert_eq!(request.pane, a);
    assert_eq!(lifecycle.record(a).unwrap().state, PaneState::Running);
    // Close action: with no running child the pane closes without a prompt.
    lifecycle.on_shell_exit(a, Some(0));
    assert_eq!(lifecycle.close_decision(a, true), CloseDecision::CloseNow);
}

#[test]
fn duplicate_tab_rule_is_reported_unsupported_in_v1() {
    assert_eq!(duplicate_tab(), DuplicateTabOutcome::UnsupportedV1);
}

#[test]
fn missing_cwd_falls_back_to_parent_then_home_then_dot_with_warning() {
    let parent = temp_dir("parent");
    let home = temp_dir("home");
    let missing = parent.join("does-not-exist");
    let (path, warning) = fallback_cwd(&missing, Some(&parent), Some(&home));
    assert_eq!(path, parent);
    assert!(warning.unwrap().contains("does not exist"));

    let (path, warning) = fallback_cwd(&missing, None, Some(&home));
    assert_eq!(path, home);
    assert!(warning.unwrap().contains("$HOME"));

    let (path, warning) = fallback_cwd(&missing, None, None);
    assert_eq!(path, PathBuf::from("."));
    assert!(warning.is_some());

    // Existing directory used as-is with no warning.
    let (path, warning) = fallback_cwd(&parent, Some(&home), Some(&home));
    assert_eq!(path, parent);
    assert!(warning.is_none());
}

#[test]
fn starting_location_inherits_and_falls_back_with_warning() {
    let parent = temp_dir("inherit");
    let home = temp_dir("home2");
    let context = ResolveContext {
        home: Some(home.clone()),
        inherit: Some(parent.clone()),
    };
    // `inherit` uses the focused/invoking cwd.
    let resolved = resolve_start("inherit", &context).unwrap();
    assert_eq!(resolved.path, parent);
    assert!(resolved.warning.is_none());
    // `home` resolves $HOME.
    let resolved = resolve_start("home", &context).unwrap();
    assert_eq!(resolved.path, home);
    // Nonexistent absolute path falls back to the inherit context with warning.
    let missing = parent.join("nope");
    let resolved = resolve_start(&missing.display().to_string(), &context).unwrap();
    assert_eq!(resolved.path, parent);
    assert!(resolved.warning.unwrap().contains("unavailable"));
    // Remote locations are rejected (LAY-4).
    assert!(resolve_start("ssh://host/path", &context).is_err());
}

#[test]
fn split_pane_inherits_focused_cwd_unless_explicit_location() {
    let focused = temp_dir("focused");
    let home = temp_dir("home3");
    // No explicit location: inherit the focused pane cwd.
    let start = split_start_cwd(None, Some(&focused), Some(&home));
    assert_eq!(start.path, focused);
    assert!(start.warning.is_none());
    // Explicit `home` overrides inheritance.
    let start = split_start_cwd(Some("home"), Some(&focused), Some(&home));
    assert_eq!(start.path, home);
    // Explicit unsupported location falls back to the focused cwd with warning.
    let start = split_start_cwd(Some("ssh://remote/x"), Some(&focused), Some(&home));
    assert_eq!(start.path, focused);
    assert!(start.warning.is_some());
}
