// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Native macOS clipboard regression tests: egui-winit turns Cmd+C into
//! `Event::Copy` and Cmd+V into `Event::Paste`, so the app must handle those
//! events even though no key event for C/V is delivered.

use std::time::Duration;

use eframe::egui;
use terminal::app::TerminalApp;

fn frame(
    ctx: &egui::Context,
    app: &mut TerminalApp,
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
    time: f64,
) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(960.0, 640.0),
        )),
        modifiers,
        time: Some(time),
        events,
        ..Default::default()
    };
    ctx.run(input, |ctx| app.update_ui(ctx))
}

fn pump(ctx: &egui::Context, app: &mut TerminalApp, start: f64, frames: usize) -> f64 {
    let mut time = start;
    for _ in 0..frames {
        frame(ctx, app, Vec::new(), egui::Modifiers::default(), time);
        time += 0.016;
    }
    time
}

fn wait_for_screen(app: &mut TerminalApp, needle: &str, ctx: &egui::Context, mut time: f64) {
    for _ in 0..300 {
        let json = app.snapshot_json("probe");
        if json.contains(needle) {
            return;
        }
        frame(ctx, app, Vec::new(), egui::Modifiers::default(), time);
        time += 0.016;
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!(
        "screen never contained {needle:?}: {}",
        app.snapshot_json("probe")
    );
}

fn copy_event_modifiers() -> egui::Modifiers {
    if cfg!(target_os = "macos") {
        egui::Modifiers {
            mac_cmd: true,
            command: true,
            ..Default::default()
        }
    } else {
        egui::Modifiers {
            ctrl: true,
            shift: true,
            command: true,
            ..Default::default()
        }
    }
}

#[test]
fn native_copy_event_writes_selection_to_system_clipboard() {
    let ctx = egui::Context::default();
    let mut app = TerminalApp::from_context(&ctx);
    let mut time = pump(&ctx, &mut app, 0.0, 2);
    frame(
        &ctx,
        &mut app,
        vec![egui::Event::Text(
            "printf 'NATIVE_COPY_MARKER\\n'\r".to_string(),
        )],
        egui::Modifiers::default(),
        time,
    );
    time += 0.016;
    wait_for_screen(&mut app, "NATIVE_COPY_MARKER", &ctx, time);

    app.dispatch_action("select-all", &ctx);
    assert!(
        app.current_selection().is_some(),
        "select-all must create a selection before copy"
    );

    let output = frame(
        &ctx,
        &mut app,
        vec![egui::Event::Copy],
        copy_event_modifiers(),
        time,
    );
    assert!(
        output
            .platform_output
            .copied_text
            .contains("NATIVE_COPY_MARKER"),
        "native Copy event must put the selected text on the clipboard: {:?}",
        output.platform_output.copied_text
    );
}

#[test]
fn native_paste_event_reaches_the_focused_pty() {
    let ctx = egui::Context::default();
    let mut app = TerminalApp::from_context(&ctx);
    let mut time = pump(&ctx, &mut app, 0.0, 2);
    frame(
        &ctx,
        &mut app,
        vec![egui::Event::Paste(
            "echo NATIVE_PASTE_MARKER_$((40+2))".to_string(),
        )],
        egui::Modifiers {
            mac_cmd: true,
            command: true,
            ..Default::default()
        },
        time,
    );
    time += 0.016;
    frame(
        &ctx,
        &mut app,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }],
        egui::Modifiers::default(),
        time,
    );
    wait_for_screen(&mut app, "NATIVE_PASTE_MARKER_42", &ctx, time);
}

#[test]
fn mac_select_all_shortcut_selects_the_focused_pane() {
    let ctx = egui::Context::default();
    let mut app = TerminalApp::from_context(&ctx);
    let _ = pump(&ctx, &mut app, 0.0, 2);
    let modifiers = egui::Modifiers {
        mac_cmd: true,
        command: true,
        ..Default::default()
    };
    frame(
        &ctx,
        &mut app,
        vec![egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }],
        modifiers,
        0.032,
    );
    assert!(
        app.current_selection().is_some(),
        "Cmd+A must select the focused pane"
    );
}
