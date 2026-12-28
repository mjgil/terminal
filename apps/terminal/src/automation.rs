// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Scripted automation of the live app (task 45): a TOML job file
//! (`[[step]] op = ...`) drives the real egui front-end through synthetic
//! events — menu actions, splits, tabs, zoom, broadcast, scrollback, history,
//! resizes — and writes a JSON snapshot per requested step so Auto UI / skydrive
//! suites can assert on the state of the app.
//!
//! The runner is opt-in: `TerminalApp::attach_automation` is only called when
//! `TERMINAL_AUTOMATION_SCRIPT` is set, so normal interactive runs are
//! unaffected.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use serde::Deserialize;

/// Default timeout for `wait_screen` steps.
pub const DEFAULT_WAIT_MS: u64 = 5000;

/// A parsed automation job: an ordered list of steps.
#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
pub struct AutomationScript {
    #[serde(default)]
    pub step: Vec<Step>,
}

/// One automation step. `#[serde(tag = "op")]` selects the variant.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Step {
    /// Type literal text into the focused pane (or broadcast targets).
    Text { text: String },
    /// Send one egui key with optional modifiers (`ctrl`, `shift`, `alt`).
    Key {
        key: String,
        #[serde(default)]
        modifiers: Vec<String>,
    },
    /// Dispatch a named app action (`right`, `tab`, `zoom`, ...).
    Action { action: String },
    /// Idle for `ms` milliseconds before the next step.
    WaitMs { ms: u64 },
    /// Wait until the focused pane's visible screen contains `text`.
    WaitScreen {
        text: String,
        #[serde(default = "default_wait_ms")]
        timeout_ms: u64,
    },
    /// Write `<out>/<name>.json` with the current app state.
    Snapshot { name: String },
    /// Resize the window (egui screen rect) to `width` x `height`.
    Resize { width: f32, height: f32 },
    /// Capture a final snapshot and close the window.
    Quit {
        #[serde(default)]
        name: Option<String>,
    },
}

fn default_wait_ms() -> u64 {
    DEFAULT_WAIT_MS
}

impl AutomationScript {
    /// Parse a TOML job file's contents.
    pub fn parse(source: &str) -> Result<Self, String> {
        toml::from_str(source).map_err(|error| format!("invalid automation script: {error}"))
    }

    /// Read and parse a TOML job file.
    pub fn from_path(path: &Path) -> Result<Self, String> {
        let source = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        Self::parse(&source)
    }
}

/// Parsed modifier flags for a `key` step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModKeys {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl ModKeys {
    /// Convert the TOML `modifiers = [...]` list; unknown names are errors.
    pub fn parse(names: &[String]) -> Result<Self, String> {
        let mut keys = Self::default();
        for name in names {
            match name.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => keys.ctrl = true,
                "shift" => keys.shift = true,
                "alt" | "option" => keys.alt = true,
                "cmd" | "command" | "super" | "meta" => {}
                other => return Err(format!("unknown modifier `{other}`")),
            }
        }
        Ok(keys)
    }

    /// Convert to egui modifiers.
    pub fn to_egui(self) -> egui::Modifiers {
        egui::Modifiers {
            ctrl: self.ctrl,
            shift: self.shift,
            alt: self.alt,
            ..Default::default()
        }
    }
}

/// Resolve a key name (`Enter`, `a`, `ArrowLeft`, ...) to an egui key.
pub fn parse_key(name: &str) -> Result<egui::Key, String> {
    use egui::Key;
    let named = match name {
        "Enter" | "enter" | "Return" => Some(Key::Enter),
        "Escape" | "escape" | "Esc" => Some(Key::Escape),
        "Backspace" | "backspace" => Some(Key::Backspace),
        "Tab" | "tab" => Some(Key::Tab),
        "Space" | "space" => Some(Key::Space),
        "Delete" | "delete" => Some(Key::Delete),
        "Home" => Some(Key::Home),
        "End" => Some(Key::End),
        "PageUp" => Some(Key::PageUp),
        "PageDown" => Some(Key::PageDown),
        "ArrowUp" | "Up" => Some(Key::ArrowUp),
        "ArrowDown" | "Down" => Some(Key::ArrowDown),
        "ArrowLeft" | "Left" => Some(Key::ArrowLeft),
        "ArrowRight" | "Right" => Some(Key::ArrowRight),
        "Comma" | "," => Some(Key::Comma),
        "Period" | "." => Some(Key::Period),
        "Plus" | "+" => Some(Key::Plus),
        "Minus" | "-" => Some(Key::Minus),
        "Equals" | "=" => Some(Key::Equals),
        _ => None,
    };
    if let Some(key) = named {
        return Ok(key);
    }
    let bytes = name.as_bytes();
    if bytes.len() == 1 {
        let ch = bytes[0].to_ascii_uppercase();
        let letter = match ch {
            b'A' => Some(Key::A),
            b'B' => Some(Key::B),
            b'C' => Some(Key::C),
            b'D' => Some(Key::D),
            b'E' => Some(Key::E),
            b'F' => Some(Key::F),
            b'G' => Some(Key::G),
            b'H' => Some(Key::H),
            b'I' => Some(Key::I),
            b'J' => Some(Key::J),
            b'K' => Some(Key::K),
            b'L' => Some(Key::L),
            b'M' => Some(Key::M),
            b'N' => Some(Key::N),
            b'O' => Some(Key::O),
            b'P' => Some(Key::P),
            b'Q' => Some(Key::Q),
            b'R' => Some(Key::R),
            b'S' => Some(Key::S),
            b'T' => Some(Key::T),
            b'U' => Some(Key::U),
            b'V' => Some(Key::V),
            b'W' => Some(Key::W),
            b'X' => Some(Key::X),
            b'Y' => Some(Key::Y),
            b'Z' => Some(Key::Z),
            _ => None,
        };
        if let Some(letter) = letter {
            return Ok(letter);
        }
        let digit = match ch {
            b'0' => Some(Key::Num0),
            b'1' => Some(Key::Num1),
            b'2' => Some(Key::Num2),
            b'3' => Some(Key::Num3),
            b'4' => Some(Key::Num4),
            b'5' => Some(Key::Num5),
            b'6' => Some(Key::Num6),
            b'7' => Some(Key::Num7),
            b'8' => Some(Key::Num8),
            b'9' => Some(Key::Num9),
            _ => None,
        };
        if let Some(digit) = digit {
            return Ok(digit);
        }
    }
    Err(format!("unknown key `{name}`"))
}

/// Escape a string for embedding in JSON.
pub fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out
}

/// A JSON string literal (quoted and escaped).
pub fn json_string(value: &str) -> String {
    format!("\"{}\"", json_escape(value))
}

/// Runtime state of an attached automation job.
#[derive(Debug)]
pub struct Automation {
    pub steps: Vec<Step>,
    pub index: usize,
    pub out_dir: PathBuf,
    pub frame: u64,
    pub finished: bool,
    /// Deadline for a pending `wait_ms` / `wait_screen` step.
    pub deadline: Option<Instant>,
    /// A `resize` step waiting for the next frame to apply its screen rect.
    pub pending_resize: Option<[f32; 2]>,
    /// Snapshots written so far, by name.
    pub written: Vec<String>,
    /// Human-readable failure, if a step could not be satisfied.
    pub error: Option<String>,
}

impl Automation {
    /// Attach a runnable job; snapshots are written under `out_dir`.
    pub fn new(script: AutomationScript, out_dir: PathBuf) -> Self {
        Self {
            steps: script.step,
            index: 0,
            out_dir,
            frame: 0,
            finished: false,
            deadline: None,
            pending_resize: None,
            written: Vec::new(),
            error: None,
        }
    }

    /// Next step without consuming it.
    pub fn peek(&self) -> Option<&Step> {
        self.steps.get(self.index)
    }

    /// Absolute path of a snapshot file.
    pub fn snapshot_path(&self, name: &str) -> PathBuf {
        self.out_dir.join(format!("{name}.json"))
    }

    /// Time left on the current wait deadline.
    pub fn remaining(&self) -> Duration {
        self.deadline
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_default()
    }
}

/// Environment variable naming the automation TOML job file.
pub const ENV_SCRIPT: &str = "TERMINAL_AUTOMATION_SCRIPT";
/// Environment variable naming the directory snapshots are written to.
pub const ENV_OUT: &str = "TERMINAL_AUTOMATION_OUT";

/// Locate the automation job from the environment: `(script path, output dir)`.
pub fn from_env() -> Option<(PathBuf, PathBuf)> {
    let script = std::env::var_os(ENV_SCRIPT)?;
    if script.is_empty() {
        return None;
    }
    let out = std::env::var_os(ENV_OUT)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("terminal-automation"));
    Some((PathBuf::from(script), out))
}

/// Drive a script headlessly (no window, no desktop input): renders
/// `TerminalApp` frames against a bare egui context the same way the live app
/// does, applying each automation step after paint. Returns the process exit
/// code: `0` when the script finished without error, `1` otherwise.
///
/// This is what `terminal --automation-run` and the Auto UI `terminal` target
/// use, so a full scripted run needs no display at all.
pub fn run_headless() -> i32 {
    let Some((script_path, out_dir)) = from_env() else {
        eprintln!("terminal: {ENV_SCRIPT} is not set");
        return 2;
    };
    let script = match AutomationScript::from_path(&script_path) {
        Ok(script) => script,
        Err(error) => {
            eprintln!("terminal: {error}");
            return 1;
        }
    };
    let ctx = egui::Context::default();
    let mut app = crate::app::TerminalApp::from_context(&ctx);
    if let Err(error) = app.attach_automation(script, out_dir) {
        eprintln!("terminal: {error}");
        return 1;
    }
    let mut size = [960.0f32, 640.0];
    let deadline = Instant::now() + Duration::from_secs(120);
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
        let (finished, error) = app
            .automation()
            .map(|job| (job.finished, job.error.clone()))
            .unwrap_or((true, None));
        if finished {
            if let Some(error) = error {
                eprintln!("terminal: automation failed: {error}");
                return 1;
            }
            return 0;
        }
        if Instant::now() >= deadline {
            eprintln!("terminal: automation timed out after 120s");
            return 1;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_step_kind_from_toml() {
        let script = AutomationScript::parse(
            r#"
            [[step]]
            op = "text"
            text = "echo hi"

            [[step]]
            op = "key"
            key = "Enter"

            [[step]]
            op = "key"
            key = "t"
            modifiers = ["ctrl", "shift"]

            [[step]]
            op = "action"
            action = "right"

            [[step]]
            op = "wait_ms"
            ms = 10

            [[step]]
            op = "wait_screen"
            text = "hi"

            [[step]]
            op = "snapshot"
            name = "one"

            [[step]]
            op = "resize"
            width = 800.0
            height = 500.0

            [[step]]
            op = "quit"
            "#,
        )
        .expect("script parses");
        assert_eq!(script.step.len(), 9);
        assert!(matches!(&script.step[0], Step::Text { text } if text == "echo hi"));
        assert!(matches!(&script.step[1], Step::Key { key, .. } if key == "Enter"));
        assert!(matches!(&script.step[2], Step::Key { modifiers, .. } if modifiers.len() == 2));
        assert!(matches!(&script.step[4], Step::WaitMs { ms: 10 }));
        match &script.step[5] {
            Step::WaitScreen { timeout_ms, .. } => assert_eq!(*timeout_ms, DEFAULT_WAIT_MS),
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(&script.step[8], Step::Quit { name: None }));
    }

    #[test]
    fn rejects_unknown_operation() {
        assert!(AutomationScript::parse("[[step]]\nop = \"bogus\"\n").is_err());
    }

    #[test]
    fn parses_keys_and_modifiers() {
        assert_eq!(parse_key("Enter").unwrap(), egui::Key::Enter);
        assert_eq!(parse_key("d").unwrap(), egui::Key::D);
        assert_eq!(parse_key("ArrowLeft").unwrap(), egui::Key::ArrowLeft);
        assert!(parse_key("NoSuchKey").is_err());
        let mods = ModKeys::parse(&["ctrl".into(), "shift".into()]).unwrap();
        assert!(mods.ctrl && mods.shift && !mods.alt);
        assert!(ModKeys::parse(&["hyper".into()]).is_err());
    }

    #[test]
    fn escapes_json_strings() {
        assert_eq!(json_string("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
        assert_eq!(json_escape("\t"), "\\t");
        assert_eq!(json_string("\u{1}"), "\"\\u0001\"");
    }
}
