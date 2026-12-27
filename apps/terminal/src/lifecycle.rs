// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Pane/tab lifecycle (task 15, §3.1/§3.2/§8 of `docs/spec-multipane.md`):
//! spawn-failure state with retry, missing-cwd fallback with warning, shell
//! exit banner with restart/close actions, close confirmations when a pane has
//! a running child or foreground command, last-pane-closes-tab, and
//! starting-location inheritance (LAY-1..LAY-3 via `terminal-config`).

use std::path::{Path, PathBuf};

use terminal_config::{resolve, ResolveContext, StartLocation};

use crate::pane_tree::{PaneId, TabTree};

/// Shell exit info shown in the pane banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellExit {
    pub code: Option<i32>,
}

/// Lifecycle state of one pane's process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneState {
    /// PTY spawned and running.
    Running,
    /// Shell exited normally; keep the pane visible with a restart/close banner.
    Exited(ShellExit),
    /// Spawn failed (bad SHELL/cwd/PTY); show the message with a retry action.
    Failed { message: String },
}

/// One managed pane's lifecycle record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneRecord {
    pub pane: PaneId,
    pub state: PaneState,
    /// Working directory the pane was spawned in (or inherited).
    pub cwd: Option<PathBuf>,
    /// Whether the shell process is still alive (unknown counts as alive
    /// until an exit is reported).
    pub child_alive: bool,
    /// A foreground command is believed to be running (OSC 133 `C` without
    /// `D`), which counts as a running child for close confirmation.
    pub foreground_command: bool,
}

impl PaneRecord {
    /// Whether closing this pane needs a confirmation prompt (§3.2:
    /// confirmation when a pane has a running child or foreground command,
    /// unless `confirm_close = false`).
    pub fn needs_close_confirm(&self, confirm_close: bool) -> bool {
        if !confirm_close {
            return false;
        }
        self.child_alive || self.foreground_command
    }

    /// A pane in `Failed` should offer retry.
    pub fn can_retry(&self) -> bool {
        matches!(self.state, PaneState::Failed { .. })
    }
}

/// What the app should do after a close request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseDecision {
    /// Close immediately (no running child, or confirmations disabled).
    CloseNow,
    /// Ask the user first; the pane stays open until confirmed.
    Confirm,
}

/// Outcome of a duplicate-tab request (v1.1 feature per the spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicateTabOutcome {
    /// Duplicating tabs is a v1.1 feature; v1 reports it as unsupported.
    UnsupportedV1,
}

/// Request to spawn a pane's process (the app turns this into a PTY spawn).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnRequest {
    pub pane: PaneId,
    pub cwd: PathBuf,
    pub warning: Option<String>,
}

/// Result of resolving a starting location, with a fallback warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedStart {
    pub path: PathBuf,
    /// Set when the requested location did not exist and a fallback was used.
    pub warning: Option<String>,
}

/// Resolve a `start_location` value to a concrete existing directory (LAY-1:
/// no shell invocation). When the resolved path does not exist or cannot be
/// determined, fall back to the invoking/focused pane cwd, then `$HOME`, and
/// attach a warning (§3.1 "missing starting cwd falls back to the parent
/// pane’s cwd/$HOME with a warning").
pub fn resolve_start(
    raw: &str,
    context: &ResolveContext,
) -> Result<ResolvedStart, terminal_config::LayoutError> {
    let location = StartLocation::parse(raw)?;
    let resolved = resolve(&location, context);
    match resolved {
        Some(path) if path.is_dir() => Ok(ResolvedStart {
            path,
            warning: None,
        }),
        other => {
            let fallback = context
                .inherit
                .clone()
                .filter(|path| path.is_dir())
                .or_else(|| context.home.clone().filter(|path| path.is_dir()))
                .unwrap_or_else(|| PathBuf::from("."));
            let requested = other
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| raw.to_string());
            let warning = format!(
                "starting location `{requested}` is unavailable; using {}",
                fallback.display()
            );
            Ok(ResolvedStart {
                path: fallback,
                warning: Some(warning),
            })
        }
    }
}

/// Apply a missing-cwd fallback to a requested directory: returns the path to
/// use and an optional warning (parent pane cwd, then `$HOME`, then `.`).
pub fn fallback_cwd(
    requested: &Path,
    parent: Option<&Path>,
    home: Option<&Path>,
) -> (PathBuf, Option<String>) {
    if requested.is_dir() {
        return (requested.to_path_buf(), None);
    }
    if let Some(parent) = parent.filter(|path| path.is_dir()) {
        return (
            parent.to_path_buf(),
            Some(format!(
                "cwd `{}` does not exist; using parent pane cwd {}",
                requested.display(),
                parent.display()
            )),
        );
    }
    if let Some(home) = home.filter(|path| path.is_dir()) {
        return (
            home.to_path_buf(),
            Some(format!(
                "cwd `{}` does not exist; using $HOME {}",
                requested.display(),
                home.display()
            )),
        );
    }
    (
        PathBuf::from("."),
        Some(format!(
            "cwd `{}` does not exist; using current directory",
            requested.display()
        )),
    )
}

/// The pane lifecycle registry for the app.
#[derive(Debug, Default)]
pub struct Lifecycle {
    records: Vec<PaneRecord>,
}

impl Lifecycle {
    /// New empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a new pane in the `Running` state at `cwd`.
    pub fn add_running(&mut self, pane: PaneId, cwd: Option<PathBuf>) -> &mut PaneRecord {
        self.records.push(PaneRecord {
            pane,
            state: PaneState::Running,
            cwd,
            child_alive: true,
            foreground_command: false,
        });
        self.records.last_mut().expect("just pushed")
    }

    /// Record a spawn failure (bad SHELL/PTY): the pane becomes `Failed` with
    /// the message and a retry action; the tree is untouched.
    pub fn on_spawn_failed(&mut self, pane: PaneId, message: &str) {
        if let Some(record) = self.record_mut(pane) {
            record.state = PaneState::Failed {
                message: message.to_string(),
            };
            record.child_alive = false;
            record.foreground_command = false;
        }
    }

    /// Retry a failed pane: returns the spawn request to re-attempt in place,
    /// or `None` when the pane is not in `Failed` state.
    pub fn retry(&mut self, pane: PaneId) -> Option<SpawnRequest> {
        let record = self.record_mut(pane)?;
        let PaneState::Failed { .. } = &record.state else {
            return None;
        };
        let cwd = record.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
        record.state = PaneState::Running;
        record.child_alive = true;
        Some(SpawnRequest {
            pane,
            cwd,
            warning: None,
        })
    }

    /// Record that a shell exited: keep the pane visible with the exit banner.
    pub fn on_shell_exit(&mut self, pane: PaneId, code: Option<i32>) {
        if let Some(record) = self.record_mut(pane) {
            record.state = PaneState::Exited(ShellExit { code });
            record.child_alive = false;
            record.foreground_command = false;
        }
    }

    /// Restart the shell after an exit banner (returns the spawn request).
    pub fn restart(&mut self, pane: PaneId) -> Option<SpawnRequest> {
        let record = self.record_mut(pane)?;
        let PaneState::Exited(_) = record.state else {
            return None;
        };
        let cwd = record.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
        record.state = PaneState::Running;
        record.child_alive = true;
        Some(SpawnRequest {
            pane,
            cwd,
            warning: None,
        })
    }

    /// Record a shell's foreground command state (OSC 133 `C`/`D`).
    pub fn set_foreground_command(&mut self, pane: PaneId, active: bool) {
        if let Some(record) = self.record_mut(pane) {
            record.foreground_command = active;
        }
    }

    /// State of one pane.
    pub fn record(&self, pane: PaneId) -> Option<&PaneRecord> {
        self.records.iter().find(|record| record.pane == pane)
    }

    fn record_mut(&mut self, pane: PaneId) -> Option<&mut PaneRecord> {
        self.records.iter_mut().find(|record| record.pane == pane)
    }

    /// Decide whether closing `pane` needs confirmation.
    pub fn close_decision(&self, pane: PaneId, confirm_close: bool) -> CloseDecision {
        match self.record(pane) {
            Some(record) if record.needs_close_confirm(confirm_close) => CloseDecision::Confirm,
            _ => CloseDecision::CloseNow,
        }
    }

    /// Remove a pane's lifecycle record (pane closed).
    pub fn remove(&mut self, pane: PaneId) {
        self.records.retain(|record| record.pane != pane);
    }

    /// Apply a confirmed/decided close to the tab tree: closing the last pane
    /// closes the tab; closing the focused pane moves focus to the nearest
    /// sibling/ancestor leaf (MP-4).
    pub fn close_pane(&mut self, tree: &mut TabTree, pane: PaneId) -> ClosePaneOutcome {
        self.records.retain(|record| record.pane != pane);
        match tree.close(pane) {
            None => ClosePaneOutcome::TabClosed,
            Some((root, focused)) => {
                tree.root = root;
                tree.focused = focused;
                ClosePaneOutcome::StillOpen { focused }
            }
        }
    }
}

/// Result of closing a pane in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosePaneOutcome {
    /// The pane was the last leaf: its tab closes.
    TabClosed,
    /// The tab still has panes; `focused` is the valid focused leaf.
    StillOpen { focused: PaneId },
}

/// Duplicate-tab rule: v1.1 feature, reported as unsupported in v1.
pub fn duplicate_tab() -> DuplicateTabOutcome {
    DuplicateTabOutcome::UnsupportedV1
}

/// New-pane starting-location inheritance: split panes inherit the focused
/// pane's cwd unless an explicit location is given (§3.1).
pub fn split_start_cwd(
    explicit: Option<&str>,
    focused_cwd: Option<&Path>,
    home: Option<&Path>,
) -> ResolvedStart {
    if let Some(raw) = explicit {
        let context = ResolveContext {
            home: home.map(Path::to_path_buf),
            inherit: focused_cwd.map(Path::to_path_buf),
        };
        match resolve_start(raw, &context) {
            Ok(resolved) => resolved,
            Err(error) => ResolvedStart {
                path: focused_cwd
                    .filter(|path| path.is_dir())
                    .map(Path::to_path_buf)
                    .or_else(|| home.filter(|path| path.is_dir()).map(Path::to_path_buf))
                    .unwrap_or_else(|| PathBuf::from(".")),
                warning: Some(error.to_string()),
            },
        }
    } else {
        let (path, warning) = fallback_cwd(
            &focused_cwd
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(".")),
            focused_cwd,
            home,
        );
        ResolvedStart { path, warning }
    }
}
