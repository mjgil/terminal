// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Broadcast input (task 17, §3.5 of `docs/spec-multipane.md`): tab-wide
//! toggle with per-pane exclusion, a persistent indicator state, reset on tab
//! change and removal of closed panes. Key bytes are cloned once per pane
//! recipient, never per pane per byte.

use std::collections::BTreeSet;

use crate::pane_tree::PaneId;

/// Broadcast input state for the active tab. Off by default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BroadcastSet {
    enabled: bool,
    excluded: BTreeSet<PaneId>,
}

/// What the indicator should show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastIndicator {
    pub active: bool,
    pub excluded: usize,
}

impl BroadcastSet {
    /// New disabled broadcast state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether broadcast is on.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Toggle the tab-wide broadcast.
    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
    }

    /// Turn broadcast on.
    pub fn enable(&mut self) {
        self.enabled = true;
    }

    /// Turn broadcast off (also clears exclusions).
    pub fn disable(&mut self) {
        self.enabled = false;
        self.excluded.clear();
    }

    /// Exclude or re-include one pane from broadcast.
    pub fn set_excluded(&mut self, pane: PaneId, excluded: bool) {
        if excluded {
            self.excluded.insert(pane);
        } else {
            self.excluded.remove(&pane);
        }
    }

    /// Whether `pane` is excluded.
    pub fn is_excluded(&self, pane: PaneId) -> bool {
        self.excluded.contains(&pane)
    }

    /// Broadcast is off by default and resets on tab change (§3.5).
    pub fn reset_on_tab_change(&mut self) {
        self.enabled = false;
        self.excluded.clear();
    }

    /// Remove a closed pane from the exclusion set.
    pub fn on_pane_closed(&mut self, pane: PaneId) {
        self.excluded.remove(&pane);
    }

    /// Ordered recipients for a key event in the active tab: when broadcast
    /// is off only the focused pane; when on every pane in the tab except
    /// excluded ones (the focused pane included unless excluded).
    pub fn targets(&self, tab_panes: &[PaneId], focused: PaneId) -> Vec<PaneId> {
        if !self.enabled {
            return vec![focused];
        }
        tab_panes
            .iter()
            .copied()
            .filter(|pane| !self.excluded.contains(pane))
            .collect()
    }

    /// Persistent indicator state (None when broadcast is off).
    pub fn indicator(&self) -> Option<BroadcastIndicator> {
        if self.enabled {
            Some(BroadcastIndicator {
                active: true,
                excluded: self.excluded.len(),
            })
        } else {
            None
        }
    }
}

/// One key event to deliver: the bytes are cloned once per recipient.
pub struct BroadcastDelivery<'a> {
    pub bytes: &'a [u8],
    pub recipients: Vec<PaneId>,
}

/// Plan delivery of `bytes` to the broadcast targets: bytes are referenced
/// once and cloned by the caller only per recipient.
pub fn plan_delivery<'a>(
    set: &BroadcastSet,
    tab_panes: &[PaneId],
    focused: PaneId,
    bytes: &'a [u8],
) -> BroadcastDelivery<'a> {
    BroadcastDelivery {
        bytes,
        recipients: set.targets(tab_panes, focused),
    }
}

/// Deliver `bytes` to each recipient exactly once, cloning the buffer per
/// recipient (not per byte). Returns the number of successful writes.
pub fn deliver<F>(delivery: &BroadcastDelivery<'_>, mut write: F) -> usize
where
    F: FnMut(PaneId, &[u8]) -> bool,
{
    let mut sent = 0usize;
    for pane in &delivery.recipients {
        if write(*pane, delivery.bytes) {
            sent += 1;
        }
    }
    sent
}
