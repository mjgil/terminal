// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Headless end-to-end automation tests (task 45): drive the real
//! `TerminalApp` through the `TERMINAL_AUTOMATION_SCRIPT` step language with a
//! bare egui context — no window, no desktop input. Every step goes through
//! the same `handle_events` / `dispatch_action` path keyboard and menu input
//! use, and every assertion reads a real snapshot of the app state.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use terminal::app::TerminalApp;
use terminal::automation::AutomationScript;

/// Unique scratch directory for one test's automation output.
fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-automation-test-{}-{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create automation out dir");
    dir
}

/// Drive `app` headlessly until its automation job finishes (or `timeout`).
/// Returns the pool of rendered `RawInput` screen rects applied along the way.
fn drive(app: &mut TerminalApp, ctx: &egui::Context, timeout: Duration) {
    let mut size = [960.0f32, 640.0];
    let start = Instant::now();
    loop {
        if let Some(requested) = app.take_pending_screen_rect() {
            size = requested;
        }
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(size[0], size[1]),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.update_ui(ctx));
        let finished = app.automation().map(|job| job.finished).unwrap_or(true);
        if finished {
            break;
        }
        if start.elapsed() > timeout {
            panic!("automation did not finish within {timeout:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Run one TOML automation script to completion and return the app plus the
/// snapshot that the script's `quit` step wrote.
fn run_script(name: &str, script: &str) -> (TerminalApp, PathBuf, String) {
    let dir = out_dir(name);
    let ctx = egui::Context::default();
    let mut app = TerminalApp::from_context(&ctx);
    let parsed = AutomationScript::parse(script).expect("parse automation script");
    app.attach_automation(parsed, dir.clone())
        .expect("attach automation");
    drive(&mut app, &ctx, Duration::from_secs(30));
    let job_error = app.automation().and_then(|job| job.error.clone());
    assert!(job_error.is_none(), "automation failed: {job_error:?}");
    let final_json = app.snapshot_json("final");
    (app, dir, final_json)
}

/// Read a snapshot JSON written by the script's `snapshot` step.
fn snapshot(dir: &std::path::Path, name: &str) -> String {
    let path = dir.join(format!("{name}.json"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Pull one scalar field out of the flat snapshot JSON by key (string or
/// number or bool), e.g. `field(&json, "scroll_offset")`.
fn field<'a>(json: &'a str, key: &str) -> &'a str {
    let needle = format!("\"{key}\":");
    let start = json
        .find(&needle)
        .unwrap_or_else(|| panic!("no {key} in {json}"));
    let rest = &json[start + needle.len()..];
    let end = rest
        .find(',')
        .or_else(|| rest.find('}'))
        .unwrap_or(rest.len());
    rest[..end].trim()
}

#[test]
fn start_dir_home_echo_roundtrip_and_quit() {
    // The shell starts in $HOME and text typed through the automation path
    // reaches the PTY, echoes back, and shows up in the snapshot screen.
    let (app, dir, _) = run_script(
        "echo",
        r#"
[[step]]
op = "text"
text = "echo AUTOMATION_MARKER_$((6*7)); echo HOME_PATH_$HOME\n"

[[step]]
op = "wait_screen"
text = "HOME_PATH_/"
timeout_ms = 20000

[[step]]
op = "snapshot"
name = "after_echo"

[[step]]
op = "quit"
name = "bye"
"#,
    );
    let after = snapshot(&dir, "after_echo");
    assert!(
        after.contains("AUTOMATION_MARKER_42"),
        "typed text roundtripped through the PTY into the screen: {after}"
    );
    assert_eq!(field(&after, "active_tab"), "0");
    assert_eq!(field(&after, "tabs"), "1");
    if let Ok(home) = std::env::var("HOME") {
        assert!(
            after.contains(&home),
            "the shell starts in $HOME ({home}): {after}"
        );
    }
    assert!(app.frame() > 0, "frames were actually rendered");
}

#[test]
fn the_full_pane_height_is_used_after_the_initial_resize() {
    // The app starts a pane at 24 rows and resizes it to the real window height
    // on the first frame. A stale scroll region used to stop scrolling at row
    // 24, so older lines vanished while the bottom rows stayed blank.
    let (_, dir, _) = run_script(
        "full_height",
        r#"
[[step]]
op = "wait_ms"
ms = 800

[[step]]
op = "text"
text = "for i in $(seq 1 90); do echo GRIDROW_$i; done\n"

[[step]]
op = "wait_screen"
text = "GRIDROW_90"
timeout_ms = 20000

[[step]]
op = "wait_ms"
ms = 300

[[step]]
op = "snapshot"
name = "full"

[[step]]
op = "quit"
name = "bye"
"#,
    );
    let full = snapshot(&dir, "full");
    let rows: usize = field(&full, "rows")
        .trim_matches('"')
        .parse()
        .expect("rows is a number");
    assert!(
        rows > 24,
        "the test window should be taller than the 24-row start: {rows}"
    );
    let grid_rows = full.matches("GRIDROW_").count();
    assert!(
        grid_rows >= rows - 4,
        "all {rows} rows should hold recent output (prompt takes the last lines), saw {grid_rows}: {full}"
    );
}

#[test]
fn splits_focus_and_equalize() {
    let (_, dir, _) = run_script(
        "splits",
        r#"
[[step]]
op = "action"
action = "right"

[[step]]
op = "action"
action = "down"

[[step]]
op = "snapshot"
name = "three_panes"

[[step]]
op = "action"
action = "focus-left"

[[step]]
op = "snapshot"
name = "focus_left"

[[step]]
op = "action"
action = "focus-next"

[[step]]
op = "snapshot"
name = "focus_next"

[[step]]
op = "action"
action = "zoom"

[[step]]
op = "snapshot"
name = "zoomed"

[[step]]
op = "action"
action = "zoom"

[[step]]
op = "action"
action = "equalize"

[[step]]
op = "quit"
name = "done"
"#,
    );
    let three = snapshot(&dir, "three_panes");
    assert_eq!(
        count_occurrences(&three, "\"focused\":true"),
        1,
        "exactly one focused pane"
    );
    assert_eq!(
        count_occurrences(&three, "\"id\":"),
        3,
        "three panes after right+down: {three}"
    );
    assert_eq!(focused_pane(&three), "2", "the newest split holds focus");
    let left = snapshot(&dir, "focus_left");
    assert_eq!(focused_pane(&left), "0", "focus-left moved focus to pane 0");
    let next = snapshot(&dir, "focus_next");
    assert_eq!(focused_pane(&next), "1", "focus-next moved focus to pane 1");
    // While zoomed, every pane paints over the full container rect; the focused
    // pane is the only one that gets the full grid size.
    let zoomed = snapshot(&dir, "zoomed");
    let focused_cols = pane_cols(&zoomed, "1");
    assert_eq!(
        focused_cols, "111",
        "zoomed pane re-grids to the full width"
    );
    assert!(
        zoomed.contains("\"cols\":55"),
        "unfocused panes keep their layout grid while another pane is zoomed: {zoomed}"
    );
}

#[test]
fn tabs_close_confirmation_and_tab_moves() {
    let (_, dir, _) = run_script(
        "tabs",
        r#"
[[step]]
op = "action"
action = "tab"

[[step]]
op = "snapshot"
name = "two_tabs"

[[step]]
op = "action"
action = "next-tab"

[[step]]
op = "snapshot"
name = "next_tab"

[[step]]
op = "action"
action = "tab-left"

[[step]]
op = "action"
action = "close"

[[step]]
op = "snapshot"
name = "confirm_dialog"

[[step]]
op = "quit"
name = "done"
"#,
    );
    let two = snapshot(&dir, "two_tabs");
    assert_eq!(field(&two, "tabs"), "2", "tab action added a tab");
    assert_eq!(field(&two, "active_tab"), "1", "the new tab becomes active");
    let next = snapshot(&dir, "next_tab");
    assert_eq!(
        field(&next, "active_tab"),
        "0",
        "next-tab wraps to the first tab"
    );
    let confirm = snapshot(&dir, "confirm_dialog");
    assert_eq!(
        field(&confirm, "confirm_close"),
        "true",
        "closing a live pane asks to confirm"
    );
}

#[test]
fn broadcast_history_and_exclude_pane() {
    let (_, dir, _) = run_script(
        "broadcast",
        r#"
[[step]]
op = "action"
action = "right"

[[step]]
op = "action"
action = "broadcast"

[[step]]
op = "snapshot"
name = "broadcast_on"

[[step]]
op = "action"
action = "exclude-pane"

[[step]]
op = "snapshot"
name = "excluded"

[[step]]
op = "action"
action = "history"

[[step]]
op = "snapshot"
name = "history_open"

[[step]]
op = "action"
action = "history"

[[step]]
op = "snapshot"
name = "history_closed"

[[step]]
op = "quit"
name = "done"
"#,
    );
    assert_eq!(field(&snapshot(&dir, "broadcast_on"), "broadcast"), "true");
    assert_eq!(field(&snapshot(&dir, "excluded"), "broadcast"), "true");
    assert_eq!(
        field(&snapshot(&dir, "history_open"), "history_open"),
        "true"
    );
    assert_eq!(
        field(&snapshot(&dir, "history_closed"), "history_open"),
        "false"
    );
}

#[test]
fn scrollback_page_up_reaches_history() {
    let (_, dir, _) = run_script(
        "scrollback",
        r#"
[[step]]
op = "text"
text = "for i in $(seq 1 120); do echo LINE_$i; done\n"

[[step]]
op = "wait_screen"
text = "LINE_120"
timeout_ms = 20000

[[step]]
op = "action"
action = "page-up"

[[step]]
op = "snapshot"
name = "scrolled_up"

[[step]]
op = "action"
action = "scroll-end"

[[step]]
op = "snapshot"
name = "back_to_end"

[[step]]
op = "quit"
name = "done"
"#,
    );
    let up = snapshot(&dir, "scrolled_up");
    let offset: f64 = field(&up, "scroll_offset")
        .parse()
        .expect("scroll_offset number");
    assert!(offset > 0.0, "page-up scrolled into scrollback: {up}");
    let end = snapshot(&dir, "back_to_end");
    let end_offset: f64 = field(&end, "scroll_offset")
        .parse()
        .expect("scroll_offset number");
    assert_eq!(end_offset, 0.0, "scroll-end returned to the live screen");
}

#[test]
fn resize_step_changes_pane_grid_size() {
    let (_, dir, _) = run_script(
        "resize",
        r#"
[[step]]
op = "snapshot"
name = "before"

[[step]]
op = "resize"
width = 480.0
height = 320.0

[[step]]
op = "wait_ms"
ms = 200

[[step]]
op = "snapshot"
name = "after"

[[step]]
op = "quit"
name = "done"
"#,
    );
    let before = snapshot(&dir, "before");
    let after = snapshot(&dir, "after");
    assert!(
        before != after,
        "resize changed the pane grid geometry\nbefore={before}\nafter={after}"
    );
}

/// A scratch working directory for the shell-command test: a short `/tmp`
/// path so `pwd` output fits on one 111-column screen row, pre-populated with
/// `alpha.txt`, `beta.txt` and an empty `subdir/`.
fn command_scratch_dir(name: &str) -> PathBuf {
    // Deliberately under `/tmp` (not `$TMPDIR`, which is a long
    // `/var/folders/...` path on macOS) so the path stays short enough that
    // `pwd` output never wraps past the 111-column screen row.
    let dir = PathBuf::from("/tmp").join(format!("terminal-cmd-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("subdir")).expect("create scratch dir");
    std::fs::write(dir.join("alpha.txt"), "alpha\n").expect("write alpha.txt");
    std::fs::write(dir.join("beta.txt"), "beta\n").expect("write beta.txt");
    assert!(dir.is_dir(), "scratch dir exists: {}", dir.display());
    dir
}

#[test]
fn basic_shell_commands_cd_ls_pwd_roundtrip() {
    // Regression coverage for the everyday commands a user types first:
    // `cd` into a directory, `pwd`, `ls`, `mkdir`, and file redirection with
    // `cat`. Every wait targets text that only the command's *output* can
    // produce (never text that also appears in the echoed command line), so
    // the test fails if a command is dropped, mangled or run in the wrong cwd.
    let scratch = command_scratch_dir("basic");
    let scratch_path = scratch.to_string_lossy().to_string();
    let dirname = scratch
        .file_name()
        .expect("scratch dir name")
        .to_string_lossy()
        .to_string();
    let script = format!(
        r#"
[[step]]
op = "text"
text = "cd {scratch_path}\n"

[[step]]
op = "text"
text = "printf 'CWD_%s\n' \"$(pwd)\"\n"

[[step]]
op = "wait_screen"
text = "CWD_/tmp/{dirname}"
timeout_ms = 20000

[[step]]
op = "snapshot"
name = "after_cd_pwd"

[[step]]
op = "text"
text = "ls\n"

[[step]]
op = "wait_screen"
text = "alpha.txt"
timeout_ms = 20000

[[step]]
op = "wait_ms"
ms = 300

[[step]]
op = "snapshot"
name = "after_ls"

[[step]]
op = "text"
text = "mkdir -p subdir/inner\n"

[[step]]
op = "text"
text = "ls subdir\n"

[[step]]
op = "wait_screen"
text = "inner"
timeout_ms = 20000

[[step]]
op = "snapshot"
name = "after_mkdir"

[[step]]
op = "text"
text = "echo FILEBODY > out.txt\n"

[[step]]
op = "text"
text = "tr A-Z a-z < out.txt\n"

[[step]]
op = "wait_screen"
text = "filebody"
timeout_ms = 20000

[[step]]
op = "snapshot"
name = "after_redirect"

[[step]]
op = "quit"
name = "bye"
"#
    );
    let (_app, dir, _) = run_script("basic_commands", &script);
    let after_cd = snapshot(&dir, "after_cd_pwd");
    assert!(
        after_cd.contains(&format!("CWD_/tmp/{dirname}")),
        "pwd after cd reports the scratch directory ({scratch_path}): {after_cd}"
    );
    let after_ls = snapshot(&dir, "after_ls");
    for entry in ["alpha.txt", "beta.txt", "subdir"] {
        assert!(
            after_ls.contains(entry),
            "ls lists {entry} from the directory cd moved into: {after_ls}"
        );
    }
    let after_mkdir = snapshot(&dir, "after_mkdir");
    assert!(
        after_mkdir.contains("inner"),
        "mkdir + ls subdir show the new directory: {after_mkdir}"
    );
    let after_redirect = snapshot(&dir, "after_redirect");
    assert!(
        after_redirect.contains("filebody"),
        "echo > out.txt followed by tr reads the written file back: {after_redirect}"
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

fn count_occurrences(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

/// The `focused_pane` field of the snapshot.
fn focused_pane(json: &str) -> &str {
    field(json, "focused_pane")
}

/// The `cols` of the pane with id `id` in the snapshot's `panes` array.
fn pane_cols(json: &str, id: &str) -> String {
    let start = json.find(&format!("\"id\":{id},")).expect("pane id");
    let rest = &json[start..];
    let at = rest.find("\"cols\":").expect("pane cols");
    let value = rest[at + 7..].trim_start();
    let end = value.find(',').unwrap_or(value.len());
    value[..end].trim().to_string()
}
