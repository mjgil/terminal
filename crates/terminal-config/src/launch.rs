// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Starting-location resolution and profile launch semantics (task 33; §4/§5
//! of `docs/spec-layouts-and-profiles.md`, LAY-1..LAY-5): explicit pane >
//! profile > inherit resolution with literal `~`/home/absolute/relative
//! expansion (never a shell), missing-directory warning + fallback or a
//! strict all-or-nothing abort, `ssh://` rejection, direct argv command
//! resolution via the profile PATH and `hold` exit behavior.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::error::{ConfigError, LayoutError};
use crate::resolution::{resolve, ResolveContext, StartLocation};
use crate::schema::{Layout, LayoutKind, PaneNode, TabSpec};
use crate::terminal_toml::ProfileSet;
use crate::Profile;

/// Launch-time options shared by all panes.
#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    /// `--strict-start-locations`: any missing/unresolvable start location
    /// aborts the whole launch before spawning any pane (LAY-3).
    pub strict_start_locations: bool,
}

/// What happens when a `command` pane exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitBehavior {
    /// `hold = true` (default): keep the pane visible with the exit banner.
    HoldBanner,
    /// `hold = false`: close the pane/tab following the close rules.
    ClosePane,
}

/// Exit behavior derived from the `hold` flag (default `true`).
pub fn exit_behavior(hold: Option<bool>) -> ExitBehavior {
    if hold.unwrap_or(true) {
        ExitBehavior::HoldBanner
    } else {
        ExitBehavior::ClosePane
    }
}

/// A fully resolved pane spawn description.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneLaunch {
    pub tab_index: usize,
    pub pane_index: usize,
    pub title: Option<String>,
    pub profile_name: String,
    pub profile: Profile,
    /// Resolved working directory.
    pub cwd: PathBuf,
    /// Warning when a missing directory fell back (non-strict mode).
    pub warning: Option<String>,
    /// Direct argv command (`None` = interactive shell).
    pub command: Option<Vec<String>>,
    /// Resolved program path for `command[0]` (None when missing).
    pub program: Option<PathBuf>,
    /// Effective environment: inherited env overlaid with profile env and
    /// pane env.
    pub env: BTreeMap<String, String>,
    /// Exit behavior for a `command` pane.
    pub exit: ExitBehavior,
    /// Profile start-location source used for the final resolution.
    pub source: LocationSource,
}

/// Which input supplied the starting location.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationSource {
    ExplicitPane,
    Profile,
    Inherit,
}

/// Resolve one pane's starting directory with the precedence explicit pane >
/// profile > inherit (§4). Literal expansion only; never invokes a shell.
pub fn resolve_location(
    explicit: Option<&str>,
    profile: &Profile,
    context: &ResolveContext,
    strict: bool,
) -> Result<(PathBuf, Option<String>, LocationSource), LayoutError> {
    let (raw, source) = match (explicit, profile.start_location.as_deref()) {
        (Some(value), _) => (value, LocationSource::ExplicitPane),
        (None, Some(value)) => (value, LocationSource::Profile),
        (None, None) => ("inherit", LocationSource::Inherit),
    };
    let location = StartLocation::parse(raw)?;
    // Relative locations resolve against the invoking cwd (context.inherit).
    let context_for_relative = context.clone();
    let resolved = match &location {
        StartLocation::Relative(path) => context
            .inherit
            .as_ref()
            .map(|base| base.join(path))
            .or_else(|| {
                resolve(
                    &StartLocation::Absolute(path.clone()),
                    &context_for_relative,
                )
            })
            .unwrap_or_else(|| path.clone()),
        _ => resolve(&location, &context_for_relative).unwrap_or_else(|| PathBuf::from(".")),
    };
    if resolved.is_dir() {
        return Ok((resolved, None, source));
    }
    let requested = raw.to_string();
    if strict {
        return Err(LayoutError::StartLocation {
            value: requested,
            message: format!(
                "starting location does not exist: {} (strict mode aborts)",
                resolved.display()
            ),
        });
    }
    let fallback = context
        .inherit
        .clone()
        .filter(|path| path.is_dir())
        .or_else(|| context.home.clone().filter(|path| path.is_dir()))
        .unwrap_or_else(|| PathBuf::from("."));
    Ok((
        fallback.clone(),
        Some(format!(
            "starting location `{requested}` is unavailable; using {}",
            fallback.display()
        )),
        source,
    ))
}

/// Merge environments: inherited base, then profile env, then pane env
/// (later wins; all values literal, no shell expansion).
pub fn merged_env(
    inherited: &BTreeMap<String, String>,
    profile_env: &BTreeMap<String, String>,
    pane_env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut out = inherited.clone();
    for (key, value) in profile_env {
        out.insert(key.clone(), value.clone());
    }
    for (key, value) in pane_env {
        out.insert(key.clone(), value.clone());
    }
    out
}

/// Resolve `argv[0]` as a program path: an absolute/relative path containing
/// `/` is used as-is (must exist and be a file); a bare name is searched in
/// `PATH` from `env` (then the inherited PATH passed in `fallback_path`).
/// Returns `None` when the program is missing (the app shows a failed pane).
pub fn resolve_program(
    argv0: &str,
    env: &BTreeMap<String, String>,
    fallback_path: Option<&str>,
) -> Option<PathBuf> {
    if argv0.is_empty() {
        return None;
    }
    if argv0.contains('/') {
        let path = PathBuf::from(argv0);
        return path.is_file().then_some(path);
    }
    let path_var = env
        .get("PATH")
        .map(String::as_str)
        .or(fallback_path)
        .unwrap_or("");
    for dir in path_var.split(':').filter(|dir| !dir.is_empty()) {
        let candidate = Path::new(dir).join(argv0);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Build the full launch plan for a layout (all panes, no spawning).
/// `inherited_env` and `fallback_path`/`invoking_cwd` model the launching
/// process environment; `context.home` is `$HOME`.
#[allow(clippy::too_many_arguments)]
pub fn build_launch_plan(
    layout: &Layout,
    profiles: &ProfileSet,
    context: &ResolveContext,
    options: &LaunchOptions,
    inherited_env: &BTreeMap<String, String>,
    fallback_path: Option<&str>,
) -> Result<Vec<PaneLaunch>, ConfigError> {
    let mut plan = Vec::new();
    let mut pane_index = 0usize;
    for (tab_index, tab) in layout.tabs.iter().enumerate() {
        match layout.kind {
            LayoutKind::Tabset => {
                plan.push(pane_launch(
                    tab_index,
                    pane_index,
                    tab_proto(tab),
                    profiles,
                    context,
                    options,
                    inherited_env,
                    fallback_path,
                )?);
                pane_index += 1;
            }
            LayoutKind::Multipane => {
                if let Some(root) = &tab.root {
                    collect_panes(
                        root,
                        tab_index,
                        &mut pane_index,
                        profiles,
                        context,
                        options,
                        inherited_env,
                        fallback_path,
                        &mut plan,
                    )?;
                }
            }
        }
    }
    Ok(plan)
}

fn tab_proto(tab: &TabSpec) -> PaneSpecProto {
    PaneSpecProto {
        title: tab.title.clone(),
        profile: tab.profile.clone(),
        start_location: tab.start_location.clone(),
        command: tab.command.clone(),
        env: tab.env.clone(),
        hold: tab.hold,
    }
}

struct PaneSpecProto {
    title: Option<String>,
    profile: Option<String>,
    start_location: Option<String>,
    command: Option<Vec<String>>,
    env: BTreeMap<String, String>,
    hold: Option<bool>,
}

#[allow(clippy::too_many_arguments)]
fn collect_panes(
    node: &PaneNode,
    tab_index: usize,
    pane_index: &mut usize,
    profiles: &ProfileSet,
    context: &ResolveContext,
    options: &LaunchOptions,
    inherited_env: &BTreeMap<String, String>,
    fallback_path: Option<&str>,
    plan: &mut Vec<PaneLaunch>,
) -> Result<(), ConfigError> {
    match node {
        PaneNode::Pane(pane) => {
            let proto = PaneSpecProto {
                title: pane.title.clone(),
                profile: pane.profile.clone(),
                start_location: pane.start_location.clone(),
                command: pane.command.clone(),
                env: pane.env.clone(),
                hold: pane.hold,
            };
            plan.push(pane_launch(
                tab_index,
                *pane_index,
                proto,
                profiles,
                context,
                options,
                inherited_env,
                fallback_path,
            )?);
            *pane_index += 1;
            Ok(())
        }
        PaneNode::Split { first, second, .. } => {
            collect_panes(
                first,
                tab_index,
                pane_index,
                profiles,
                context,
                options,
                inherited_env,
                fallback_path,
                plan,
            )?;
            collect_panes(
                second,
                tab_index,
                pane_index,
                profiles,
                context,
                options,
                inherited_env,
                fallback_path,
                plan,
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn pane_launch(
    tab_index: usize,
    pane_index: usize,
    proto: PaneSpecProto,
    profiles: &ProfileSet,
    context: &ResolveContext,
    options: &LaunchOptions,
    inherited_env: &BTreeMap<String, String>,
    fallback_path: Option<&str>,
) -> Result<PaneLaunch, ConfigError> {
    let profile_name = proto.profile.unwrap_or_else(|| "default".to_string());
    let profile = profiles.get(&profile_name)?.clone();
    let (cwd, warning, source) = resolve_location(
        proto.start_location.as_deref(),
        &profile,
        context,
        options.strict_start_locations,
    )
    .map_err(|error| ConfigError::Schema {
        path: "start_location".to_string(),
        message: error.to_string(),
    })?;
    let env = merged_env(inherited_env, &profile.env, &proto.env);
    let program = proto
        .command
        .as_ref()
        .and_then(|argv| argv.first())
        .and_then(|argv0| resolve_program(argv0, &env, fallback_path));
    Ok(PaneLaunch {
        tab_index,
        pane_index,
        title: proto.title.or_else(|| profile.start_location.clone()),
        profile_name,
        profile,
        cwd,
        warning,
        command: proto.command,
        program,
        env,
        exit: exit_behavior(proto.hold),
        source,
    })
}
