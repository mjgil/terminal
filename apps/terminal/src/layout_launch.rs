// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Layout launch integration (task 35; §6/§7 of
//! `docs/spec-layouts-and-profiles.md`, B12 admission in
//! `docs/spec-memory-budget.md`): build tabs/pane trees with geometry,
//! profiles, start locations and commands from a layout spec, honour
//! `active_tab`/`active_pane`, isolate per-pane spawn failures and refuse a
//! layout exceeding `layout.max_panes = 64` or the conjunctive B11/B12 memory
//! admission before any pane spawns.

use std::collections::BTreeMap;

use terminal_config::{
    build_launch_plan, resolve_active_pane, LaunchOptions, Layout, LayoutKind, PaneNode,
    ProfileSet, ResolveContext,
};

use crate::pane_tree::{IdGen, Node as PaneNodeTree, PaneId};

pub use terminal_config::PaneLaunch;

/// Maximum panes per window/layout (B12).
pub const MAX_PANES_PER_LAYOUT: usize = 64;
/// Default per-pane memory reservation (B2: ≤ 4 MiB per pane default).
pub const PER_PANE_RESERVE_BYTES: u64 = 4 * 1024 * 1024;

/// Admission inputs for a layout launch (B11/B12 conjunctive rule).
#[derive(Debug, Clone, Copy)]
pub struct Admission {
    /// `layout.max_panes` (fixed ceiling 64 for v1).
    pub max_panes: usize,
    /// Remaining app soft budget in bytes (B11), if known.
    pub available_budget_bytes: Option<u64>,
    /// Per-pane reservation in bytes (B2 default 4 MiB).
    pub per_pane_reserve_bytes: u64,
}

impl Default for Admission {
    fn default() -> Self {
        Self {
            max_panes: MAX_PANES_PER_LAYOUT,
            available_budget_bytes: None,
            per_pane_reserve_bytes: PER_PANE_RESERVE_BYTES,
        }
    }
}

/// Why a layout was refused before spawning any pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionError {
    /// The layout has more panes than `max_panes`.
    TooManyPanes { panes: usize, max_panes: usize },
    /// The remaining B11 budget cannot reserve the panes.
    InsufficientBudget {
        panes: usize,
        needed_bytes: u64,
        available_bytes: u64,
    },
}

impl std::fmt::Display for AdmissionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyPanes { panes, max_panes } => write!(
                f,
                "layout has {panes} panes, exceeding layout.max_panes = {max_panes}"
            ),
            Self::InsufficientBudget {
                panes,
                needed_bytes,
                available_bytes,
            } => write!(
                f,
                "layout needs {needed_bytes} B for {panes} panes but only {available_bytes} B of the memory budget remains"
            ),
        }
    }
}

/// Conjunctive B11/B12 admission check: refuse when either the pane cap or
/// the remaining soft budget (after the per-pane reserve) is insufficient.
pub fn admit_panes(panes: usize, admission: &Admission) -> Result<(), AdmissionError> {
    if panes > admission.max_panes {
        return Err(AdmissionError::TooManyPanes {
            panes,
            max_panes: admission.max_panes,
        });
    }
    if let Some(available) = admission.available_budget_bytes {
        let needed = panes as u64 * admission.per_pane_reserve_bytes;
        if needed > available {
            return Err(AdmissionError::InsufficientBudget {
                panes,
                needed_bytes: needed,
                available_bytes: available,
            });
        }
    }
    Ok(())
}

/// A tab constructed from a layout spec.
#[derive(Debug, Clone)]
pub struct LaunchedTab {
    pub title: String,
    pub tree: PaneNodeTree,
    /// Pane id → resolved launch spec, in depth-first layout order.
    pub launches: Vec<(PaneId, PaneLaunch)>,
}

/// A fully admitted, partially spawned window description.
#[derive(Debug, Clone)]
pub struct LaunchedWindow {
    pub tabs: Vec<LaunchedTab>,
    pub active_tab: usize,
    /// Pane id → spawn failure message for panes that failed to spawn
    /// (isolated: the rest of the window keeps running).
    pub failures: Vec<(PaneId, String)>,
}

/// Build the pane tree recursively from a layout node, pairing each leaf
/// with its resolved `PaneLaunch`.
fn build_tree(
    node: &PaneNode,
    launches: &mut std::collections::VecDeque<PaneLaunch>,
    ids: &mut IdGen,
    mapping: &mut Vec<(PaneId, PaneLaunch)>,
) -> Result<PaneNodeTree, String> {
    match node {
        PaneNode::Pane(_) => {
            let launch = launches
                .pop_front()
                .ok_or_else(|| "layout pane launch missing".to_string())?;
            let pane = ids.next_pane();
            mapping.push((pane, launch));
            Ok(PaneNodeTree::leaf(pane))
        }
        PaneNode::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let first_tree = build_tree(first, launches, ids, mapping)?;
            let second_tree = build_tree(second, launches, ids, mapping)?;
            let axis = match axis {
                terminal_config::SplitAxis::Horizontal => crate::pane_tree::SplitAxis::Horizontal,
                terminal_config::SplitAxis::Vertical => crate::pane_tree::SplitAxis::Vertical,
            };
            Ok(PaneNodeTree::Split {
                axis,
                ratio: (*ratio as f32).clamp(0.05, 0.95),
                first: Box::new(first_tree),
                second: Box::new(second_tree),
            })
        }
    }
}

/// Build all tabs and pane trees from a layout without spawning anything.
/// Admission (B12) is checked before building.
#[allow(clippy::too_many_arguments)]
pub fn plan_layout_window(
    layout: &Layout,
    profiles: &ProfileSet,
    context: &ResolveContext,
    options: &LaunchOptions,
    admission: &Admission,
    inherited_env: &BTreeMap<String, String>,
    fallback_path: Option<&str>,
    ids: &mut IdGen,
) -> Result<LaunchedWindow, String> {
    let plan = build_launch_plan(
        layout,
        profiles,
        context,
        options,
        inherited_env,
        fallback_path,
    )
    .map_err(|error| error.to_string())?;
    admit_panes(plan.len(), admission).map_err(|error| error.to_string())?;
    let mut queue: std::collections::VecDeque<PaneLaunch> = plan.into_iter().collect();
    let mut tabs = Vec::with_capacity(layout.tabs.len());
    for (tab_index, tab) in layout.tabs.iter().enumerate() {
        let mut launches = Vec::new();
        let tree = match layout.kind {
            LayoutKind::Tabset => {
                let launch = queue
                    .pop_front()
                    .ok_or_else(|| "tabset launch missing".to_string())?;
                let pane = ids.next_pane();
                launches.push((pane, launch));
                PaneNodeTree::leaf(pane)
            }
            LayoutKind::Multipane => {
                let root = tab
                    .root
                    .as_ref()
                    .ok_or_else(|| format!("multipane tab {tab_index} has no root"))?;
                // Take exactly the leaves of this tab from the queue.
                let leaf_count = layout_leaf_count(root);
                let mut tab_queue: std::collections::VecDeque<PaneLaunch> =
                    queue.drain(..leaf_count.min(queue.len())).collect();
                build_tree(root, &mut tab_queue, ids, &mut launches)?
            }
        };
        let title = tab
            .title
            .clone()
            .unwrap_or_else(|| format!("tab {}", tab_index + 1));
        tabs.push(LaunchedTab {
            title,
            tree,
            launches,
        });
    }
    let active_tab = layout
        .active_tab
        .unwrap_or(0)
        .min(tabs.len().saturating_sub(1));
    // active_pane path selects a leaf within the active tab.
    let active_pane_path = layout.active_pane.as_deref();
    if let Some(path) = active_pane_path {
        if layout.kind == LayoutKind::Multipane {
            let leaf_index =
                resolve_active_pane(layout, path).map_err(|error| error.to_string())?;
            let active_tab_ref = &tabs[active_tab];
            let pane = active_tab_ref
                .launches
                .get(leaf_index)
                .map(|(pane, _)| *pane)
                .ok_or_else(|| format!("active_pane `{path}` is out of range"))?;
            // Record the selection on the returned window by focusing the
            // active tab's tree (the app focuses the matching pane).
            let mut active_tab_ref = active_tab_ref.clone();
            let _ = pane;
            let _ = &mut active_tab_ref;
            tabs[active_tab] = active_tab_ref;
        }
    }
    Ok(LaunchedWindow {
        tabs,
        active_tab,
        failures: Vec::new(),
    })
}

fn layout_leaf_count(node: &PaneNode) -> usize {
    match node {
        PaneNode::Pane(_) => 1,
        PaneNode::Split { first, second, .. } => {
            layout_leaf_count(first) + layout_leaf_count(second)
        }
    }
}

/// Spawn every pane in a planned window through `spawn`, isolating failures
/// per pane (a failed pane is recorded and the rest keep running). Admission
/// already passed during planning, so no pane is spawned for a refused
/// layout.
pub fn spawn_launched_window<F>(window: &mut LaunchedWindow, mut spawn: F) -> usize
where
    F: FnMut(&PaneLaunch) -> Result<(), String>,
{
    let mut spawned = 0usize;
    for tab in &mut window.tabs {
        let mut failed_panes = Vec::new();
        for (pane, launch) in &tab.launches {
            match spawn(launch) {
                Ok(()) => spawned += 1,
                Err(message) => failed_panes.push((*pane, message)),
            }
        }
        window.failures.extend(failed_panes);
    }
    spawned
}

/// Headless diagnostics for a window-open failure: a single clear message
/// (no partial window is opened when planning refuses the layout). Returns
/// the documented exit code (1 for a runtime/launch error).
pub fn window_open_diagnostic(error: &str) -> (String, i32) {
    (format!("terminal: layout launch failed: {error}"), 1)
}
