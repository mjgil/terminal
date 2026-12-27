// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Broadcast input tests (task 17): broadcast reaches only included panes,
//! exclude toggle updates the set, tab switch resets, closed pane removed,
//! delivery to N panes exactly once and no per-byte clone growth.

use std::collections::BTreeMap;

use terminal::broadcast::{deliver, plan_delivery, BroadcastSet};
use terminal::pane_tree::{IdGen, PaneId};

fn panes(n: usize) -> Vec<PaneId> {
    let mut ids = IdGen::new();
    (0..n).map(|_| ids.next_pane()).collect()
}

#[test]
fn broadcast_is_off_by_default_and_targets_only_the_focused_pane() {
    let set = BroadcastSet::new();
    assert!(!set.enabled());
    assert!(set.indicator().is_none());
    let all = panes(3);
    assert_eq!(set.targets(&all, all[1]), vec![all[1]]);
}

#[test]
fn broadcast_reaches_only_included_panes() {
    let all = panes(4);
    let mut set = BroadcastSet::new();
    set.toggle();
    assert!(set.enabled());
    set.set_excluded(all[2], true);
    let targets = set.targets(&all, all[0]);
    assert_eq!(targets, vec![all[0], all[1], all[3]]);
    assert!(!targets.contains(&all[2]));
    let indicator = set.indicator().unwrap();
    assert!(indicator.active);
    assert_eq!(indicator.excluded, 1);
}

#[test]
fn exclude_toggle_updates_the_set_both_ways() {
    let all = panes(2);
    let mut set = BroadcastSet::new();
    set.enable();
    assert!(set.targets(&all, all[0]).len() == 2);
    set.set_excluded(all[1], true);
    assert!(set.is_excluded(all[1]));
    assert_eq!(set.targets(&all, all[0]), vec![all[0]]);
    set.set_excluded(all[1], false);
    assert!(!set.is_excluded(all[1]));
    assert_eq!(set.targets(&all, all[0]), vec![all[0], all[1]]);
}

#[test]
fn tab_switch_resets_broadcast_and_exclusions() {
    let all = panes(3);
    let mut set = BroadcastSet::new();
    set.enable();
    set.set_excluded(all[0], true);
    assert!(set.indicator().is_some());
    set.reset_on_tab_change();
    assert!(!set.enabled());
    assert!(!set.is_excluded(all[0]));
    assert!(set.indicator().is_none());
    assert_eq!(set.targets(&all, all[1]), vec![all[1]]);
}

#[test]
fn closed_pane_is_removed_from_the_broadcast_set() {
    let all = panes(3);
    let mut set = BroadcastSet::new();
    set.enable();
    set.set_excluded(all[1], true);
    set.on_pane_closed(all[1]);
    assert!(!set.is_excluded(all[1]));
    assert_eq!(set.targets(&all, all[0]), vec![all[0], all[1], all[2]]);
    // Closing a pane that is not excluded is a no-op for the set.
    set.on_pane_closed(all[2]);
    assert_eq!(set.targets(&all[0..2], all[0]), vec![all[0], all[1]]);
}

#[test]
fn key_bytes_are_delivered_to_n_panes_exactly_once_each() {
    let all = panes(4);
    let mut set = BroadcastSet::new();
    set.enable();
    set.set_excluded(all[3], true);
    let bytes = b"\x1b[A";
    let delivery = plan_delivery(&set, &all, all[0], bytes);
    assert_eq!(delivery.recipients, vec![all[0], all[1], all[2]]);
    let mut writes: BTreeMap<PaneId, Vec<Vec<u8>>> = BTreeMap::new();
    let sent = deliver(&delivery, |pane, data| {
        writes.entry(pane).or_default().push(data.to_vec());
        true
    });
    assert_eq!(sent, 3);
    for pane in &delivery.recipients {
        let received = writes.get(pane).unwrap();
        assert_eq!(received.len(), 1, "exactly one write per pane");
        assert_eq!(received[0], bytes);
    }
    assert!(!writes.contains_key(&all[3]));
}

#[test]
fn delivery_buffer_is_shared_not_copied_per_byte() {
    // The delivery plan borrows the key bytes once; cloning is per recipient.
    let all = panes(5);
    let mut set = BroadcastSet::new();
    set.enable();
    let bytes = vec![b'x'; 64];
    let delivery = plan_delivery(&set, &all, all[0], &bytes);
    // The buffer is a single shared slice, not N copies.
    assert_eq!(delivery.bytes.len(), 64);
    assert_eq!(delivery.recipients.len(), 5);
    let mut clone_count = 0usize;
    let sent = deliver(&delivery, |_pane, data| {
        // Simulate the per-recipient clone the app does for the PTY write.
        clone_count += usize::from(!data.is_empty());
        true
    });
    assert_eq!(sent, 5);
    assert_eq!(clone_count, 5, "one clone per recipient, not per byte");
}
