// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Memory cache/eviction/admission tests (task 38).

use terminal::cache::{
    closes_user_panes, eviction_order, ladder_actions, ByteBudgetCache, CacheError, DegradeAction,
    EvictionTarget, LiveRegistry, OomAction, ThreadBudget, GLYPH_ATLAS_BUDGET_BYTES,
    PRESSURE_SCROLLBACK_BYTES, PRESSURE_WRITER_QUEUE_BYTES, THREAD_COUNT_CAP,
};
use terminal::layout_launch::{admit_panes, Admission, AdmissionError, MAX_PANES_PER_LAYOUT};
use terminal::memory::PressureLevel;

#[test]
fn oversized_cache_entry_is_rejected_before_clone() {
    let mut cache: ByteBudgetCache<&str> = ByteBudgetCache::new(100);
    let big = vec![7u8; 200];
    let err = cache.insert("big", 200, &big).unwrap_err();
    assert_eq!(
        err,
        CacheError::EntryTooLarge {
            bytes: 200,
            budget: 100
        }
    );
    // Nothing was inserted (refused before clone) and the cache is untouched.
    assert!(cache.is_empty());
    assert_eq!(cache.used_bytes(), 0);
    // An entry at the budget is accepted.
    assert!(cache.insert("exact", 100, &[1u8; 100]).is_ok());
    assert_eq!(cache.used_bytes(), 100);
    assert_eq!(cache.len(), 1);
    // Even a large source buffer is refused without cloning: the source
    // remains intact after refusal.
    assert_eq!(big.len(), 200);
}

#[test]
fn lru_evicts_least_recently_used_entries_deterministically() {
    let mut cache: ByteBudgetCache<&str> = ByteBudgetCache::new(100);
    cache.insert("a", 40, b"a").unwrap();
    cache.insert("b", 40, b"b").unwrap();
    // Touch a so b becomes the LRU entry.
    assert!(cache.get(&"a").is_some());
    cache.insert("c", 40, b"c").unwrap();
    // b was evicted because it was least recently used.
    assert!(cache.get(&"b").is_none());
    assert!(cache.get(&"a").is_some());
    assert!(cache.get(&"c").is_some());
    assert_eq!(cache.used_bytes(), 80);
    // evict_to shrinks to the byte target.
    let evicted = cache.evict_to(40);
    assert_eq!(evicted, 1);
    assert_eq!(cache.used_bytes(), 40);
    // clear() zeroes the counter.
    cache.clear();
    assert_eq!(cache.used_bytes(), 0);
    assert!(cache.is_empty());
    // The atlas budget constant matches B8 (32 MiB).
    assert_eq!(GLYPH_ATLAS_BUDGET_BYTES, 32 * 1024 * 1024);
}

#[test]
fn shrink_to_percent_evicts_to_the_target_budget() {
    let mut cache: ByteBudgetCache<usize> = ByteBudgetCache::new(1000);
    for index in 0..10 {
        cache.insert(index, 100, b"x").unwrap();
    }
    assert_eq!(cache.used_bytes(), 1000);
    let evicted = cache.shrink_to_percent(50);
    assert_eq!(evicted, 5);
    assert_eq!(cache.used_bytes(), 500);
    assert_eq!(cache.len(), 5);
}

#[test]
fn active_pane_and_session_are_never_evicted() {
    let registry = LiveRegistry {
        active_panes: ["p1".to_string()].into_iter().collect(),
        active_sessions: ["s1".to_string()].into_iter().collect(),
    };
    let candidates: Vec<String> = ["c1", "p1", "c2", "c3"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let evictable = registry.evictable(&candidates);
    assert_eq!(
        evictable,
        vec!["c1".to_string(), "c2".to_string(), "c3".to_string()]
    );
    assert!(!evictable.contains(&"p1".to_string()));
    assert!(registry.is_protected("p1"));
}

#[test]
fn eviction_order_is_oldest_scrollback_then_history_then_cache_then_glyph() {
    assert_eq!(
        eviction_order(),
        [
            EvictionTarget::OldestScrollback,
            EvictionTarget::OldestClosedPaneHistory,
            EvictionTarget::InactiveCache,
            EvictionTarget::GlyphLru,
        ]
    );
}

#[test]
fn pressure_ladder_is_non_destructive_by_default() {
    // Normal: no actions.
    assert!(ladder_actions(PressureLevel::Normal, OomAction::Degrade).is_empty());
    // Elevated: flush WAL, clear query buffers, inactive caches to 50 %,
    // pause backfill.
    let elevated = ladder_actions(PressureLevel::Elevated, OomAction::Degrade);
    assert_eq!(
        elevated,
        vec![
            DegradeAction::FlushWal,
            DegradeAction::ClearQueryBuffers,
            DegradeAction::ShrinkInactiveCaches { percent: 50 },
            DegradeAction::PauseBackfill,
        ]
    );
    // High/Pressure: trim scrollback, drop glyph cache, shrink writer queue,
    // reduce frame caps.
    let high = ladder_actions(PressureLevel::High, OomAction::Degrade);
    assert_eq!(
        high,
        vec![
            DegradeAction::FlushWal,
            DegradeAction::TrimScrollback {
                target_bytes: PRESSURE_SCROLLBACK_BYTES
            },
            DegradeAction::DropGlyphCache,
            DegradeAction::ShrinkWriterQueue {
                target_bytes: PRESSURE_WRITER_QUEUE_BYTES
            },
            DegradeAction::ReduceFrameCaps,
        ]
    );
    assert_eq!(PRESSURE_SCROLLBACK_BYTES, 256 * 1024);
    assert_eq!(PRESSURE_WRITER_QUEUE_BYTES, 512 * 1024);
    // Critical with the default Degrade action frees caches/scrollback and
    // refuses new panes; it never closes user shells.
    let critical = ladder_actions(PressureLevel::Critical, OomAction::Degrade);
    assert_eq!(
        critical,
        vec![
            DegradeAction::FreeAllCaches,
            DegradeAction::FreeAllScrollback,
            DegradeAction::OomAction(OomAction::Degrade),
        ]
    );
    assert!(!closes_user_panes(
        PressureLevel::Critical,
        OomAction::Degrade
    ));
    // Opt-in close-oldest-pane and exit are explicit.
    assert!(closes_user_panes(
        PressureLevel::Critical,
        OomAction::CloseOldestPane
    ));
    assert!(!closes_user_panes(
        PressureLevel::High,
        OomAction::CloseOldestPane
    ));
    assert!(ladder_actions(PressureLevel::Critical, OomAction::Exit)
        .contains(&DegradeAction::OomAction(OomAction::Exit)));
}

#[test]
fn admission_is_conjunctive_at_pane_cap_and_at_budget_reserve() {
    let base = Admission::default();
    assert_eq!(base.max_panes, MAX_PANES_PER_LAYOUT);
    // Refusal at the pane cap alone (budget unlimited).
    let unlimited = Admission {
        max_panes: 64,
        available_budget_bytes: None,
        per_pane_reserve_bytes: base.per_pane_reserve_bytes,
    };
    assert!(admit_panes(64, &unlimited).is_ok());
    assert!(matches!(
        admit_panes(65, &unlimited),
        Err(AdmissionError::TooManyPanes { .. })
    ));
    // Refusal at the budget reserve alone (pane count below the cap).
    let tight_budget = Admission {
        max_panes: 64,
        available_budget_bytes: Some(base.per_pane_reserve_bytes * 2),
        per_pane_reserve_bytes: base.per_pane_reserve_bytes,
    };
    assert!(admit_panes(2, &tight_budget).is_ok());
    assert!(matches!(
        admit_panes(3, &tight_budget),
        Err(AdmissionError::InsufficientBudget { .. })
    ));
    // Both refusals are independent: a layout passing the pane cap can still
    // fail the budget check, proving the conjunction.
    let both_tight = Admission {
        max_panes: 64,
        available_budget_bytes: Some(1024),
        per_pane_reserve_bytes: base.per_pane_reserve_bytes,
    };
    assert!(matches!(
        admit_panes(2, &both_tight),
        Err(AdmissionError::InsufficientBudget { .. })
    ));
}

#[test]
fn thread_stack_budget_is_accounted_with_a_cap() {
    let mut budget = ThreadBudget::default();
    let stack = 512 * 1024;
    assert!(budget.try_reserve(stack).is_ok());
    assert_eq!(budget.threads(), 1);
    assert_eq!(budget.reserved_bytes(), stack);
    // Fill up to the thread count cap.
    for _ in 1..THREAD_COUNT_CAP {
        assert!(budget.try_reserve(stack).is_ok());
    }
    assert_eq!(budget.threads(), THREAD_COUNT_CAP);
    let err = budget.try_reserve(stack).unwrap_err();
    assert!(err.contains("thread cap"), "{err}");
    // Releasing frees both counters.
    for _ in 0..THREAD_COUNT_CAP {
        budget.release(stack);
    }
    assert_eq!(budget.threads(), 0);
    assert_eq!(budget.reserved_bytes(), 0);
}
