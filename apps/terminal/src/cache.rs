// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Byte-budgeted caches, deterministic eviction order and live-registry limits
//! (task 38; B8/B9/B12, MEM-7/MEM-11 of `docs/spec-memory-budget.md`).
//!
//! Caches (glyph/image atlas ≤ 32 MiB, inactive-session/preview/formatter
//! caches) are byte-budgeted LRUs with admission refusal for oversized
//! entries *before* the entry is cloned. Eviction is deterministic and
//! ordered: oldest scrollback → oldest closed-pane history → inactive cache →
//! glyph LRU; live ownership (active panes, PTYs, sessions) is never evicted.

use std::collections::BTreeMap;

use crate::memory::PressureLevel;

/// Glyph/image atlas budget (B8).
pub const GLYPH_ATLAS_BUDGET_BYTES: usize = 32 * 1024 * 1024;
/// Inactive-session/preview/formatter cache budget.
pub const INACTIVE_CACHE_BUDGET_BYTES: usize = 8 * 1024 * 1024;
/// Thread stack budget (B9): reserved stack bytes cap.
pub const THREAD_STACK_BUDGET_BYTES: u64 = 16 * 1024 * 1024;
/// Thread count cap (B9).
pub const THREAD_COUNT_CAP: usize = 32;
/// Scrollback trim target under Pressure (min(256 KiB, B3)).
pub const PRESSURE_SCROLLBACK_BYTES: usize = 256 * 1024;
/// Writer queue shrink target under Pressure.
pub const PRESSURE_WRITER_QUEUE_BYTES: usize = 512 * 1024;

/// Admission error for a cache entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheError {
    /// The entry alone exceeds the cache budget: refused before clone.
    EntryTooLarge { bytes: usize, budget: usize },
}

/// Byte-budgeted LRU cache. Values are opaque byte buffers; the size check
/// happens before the value is cloned into the cache.
#[derive(Debug, Clone)]
pub struct ByteBudgetCache<K: Ord + Clone> {
    budget: usize,
    used: usize,
    tick: u64,
    entries: BTreeMap<K, (u64, usize)>,
    values: BTreeMap<K, Vec<u8>>,
}

impl<K: Ord + Clone> ByteBudgetCache<K> {
    /// New cache with a byte budget.
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            used: 0,
            tick: 0,
            entries: BTreeMap::new(),
            values: BTreeMap::new(),
        }
    }

    /// Current used bytes.
    pub fn used_bytes(&self) -> usize {
        self.used
    }

    /// Configured budget.
    pub fn budget(&self) -> usize {
        self.budget
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Admit an entry: refuses `bytes > budget` before cloning `data`; evicts
    /// the least-recently-used entries until it fits.
    pub fn insert(&mut self, key: K, bytes: usize, data: &[u8]) -> Result<(), CacheError> {
        if bytes > self.budget {
            return Err(CacheError::EntryTooLarge {
                bytes,
                budget: self.budget,
            });
        }
        if self.entries.contains_key(&key) {
            // Replacing: remove the old size first.
            if let Some((_, old_size)) = self.entries.remove(&key) {
                self.used = self.used.saturating_sub(old_size);
            }
            self.values.remove(&key);
        }
        while self.used + bytes > self.budget && !self.entries.is_empty() {
            self.evict_one_lru();
        }
        self.tick += 1;
        self.entries.insert(key.clone(), (self.tick, bytes));
        self.values.insert(key, data.to_vec());
        self.used += bytes;
        Ok(())
    }

    /// Record a hit (bumps the LRU tick).
    pub fn touch(&mut self, key: &K) -> bool {
        if let Some(entry) = self.entries.get_mut(key) {
            self.tick += 1;
            entry.0 = self.tick;
            true
        } else {
            false
        }
    }

    /// Look up a cached value, bumping its LRU tick.
    pub fn get(&mut self, key: &K) -> Option<&[u8]> {
        self.touch(key);
        self.values.get(key).map(Vec::as_slice)
    }

    /// Evict the least-recently-used entry (deterministic: smallest tick,
    /// then key order).
    pub fn evict_one_lru(&mut self) -> Option<K> {
        let victim = self
            .entries
            .iter()
            .min_by(|a, b| a.1 .0.cmp(&b.1 .0).then(a.0.cmp(b.0)))
            .map(|(key, _)| key.clone())?;
        if let Some((_, size)) = self.entries.remove(&victim) {
            self.used = self.used.saturating_sub(size);
        }
        self.values.remove(&victim);
        Some(victim)
    }

    /// Evict LRU entries until used bytes are at most `target`.
    pub fn evict_to(&mut self, target: usize) -> usize {
        let mut evicted = 0usize;
        while self.used > target {
            if self.evict_one_lru().is_none() {
                break;
            }
            evicted += 1;
        }
        evicted
    }

    /// Drop every entry and zero the counter.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.values.clear();
        self.used = 0;
    }

    /// Shrink to `percent` % of the budget (pressure ladder: inactive caches
    /// to 50 % under Elevated).
    pub fn shrink_to_percent(&mut self, percent: usize) -> usize {
        let target = self.budget / 100 * percent.min(100);
        self.evict_to(target)
    }
}

/// Live ownership: active panes, sessions and PTYs are never evicted.
#[derive(Debug, Clone, Default)]
pub struct LiveRegistry {
    pub active_panes: std::collections::BTreeSet<String>,
    pub active_sessions: std::collections::BTreeSet<String>,
}

impl LiveRegistry {
    /// Whether `pane` is live (active) and therefore protected.
    pub fn is_protected(&self, pane: &str) -> bool {
        self.active_panes.contains(pane)
    }

    /// Filter eviction candidates to inactive ones, in the given order.
    pub fn evictable(&self, candidates: &[String]) -> Vec<String> {
        candidates
            .iter()
            .filter(|pane| !self.is_protected(pane))
            .cloned()
            .collect()
    }
}

/// Deterministic eviction order (MEM-11): oldest scrollback lines → oldest
/// closed-pane history → inactive caches → glyph LRU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvictionTarget {
    OldestScrollback,
    OldestClosedPaneHistory,
    InactiveCache,
    GlyphLru,
}

/// The MEM-11 eviction order.
pub fn eviction_order() -> [EvictionTarget; 4] {
    [
        EvictionTarget::OldestScrollback,
        EvictionTarget::OldestClosedPaneHistory,
        EvictionTarget::InactiveCache,
        EvictionTarget::GlyphLru,
    ]
}

/// Hard-cap action when Critical is reached (config `oom_action`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OomAction {
    /// Default: refuse new panes, drop caches/scrollback, continue.
    Degrade,
    /// Opt-in: close the oldest non-focused pane(s).
    CloseOldestPane,
    /// Opt-in: attempt clean shutdown.
    Exit,
}

/// A degradation step performed for a pressure level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DegradeAction {
    FlushWal,
    ClearQueryBuffers,
    ShrinkInactiveCaches { percent: usize },
    PauseBackfill,
    TrimScrollback { target_bytes: usize },
    DropGlyphCache,
    ShrinkWriterQueue { target_bytes: usize },
    ReduceFrameCaps,
    FreeAllCaches,
    FreeAllScrollback,
    OomAction(OomAction),
}

/// Actions the ladder applies for `level` (never closes user shells by
/// default).
pub fn ladder_actions(level: PressureLevel, oom_action: OomAction) -> Vec<DegradeAction> {
    match level {
        PressureLevel::Normal => Vec::new(),
        PressureLevel::Elevated => vec![
            DegradeAction::FlushWal,
            DegradeAction::ClearQueryBuffers,
            DegradeAction::ShrinkInactiveCaches { percent: 50 },
            DegradeAction::PauseBackfill,
        ],
        PressureLevel::High => vec![
            DegradeAction::FlushWal,
            DegradeAction::TrimScrollback {
                target_bytes: PRESSURE_SCROLLBACK_BYTES,
            },
            DegradeAction::DropGlyphCache,
            DegradeAction::ShrinkWriterQueue {
                target_bytes: PRESSURE_WRITER_QUEUE_BYTES,
            },
            DegradeAction::ReduceFrameCaps,
        ],
        PressureLevel::Critical => vec![
            DegradeAction::FreeAllCaches,
            DegradeAction::FreeAllScrollback,
            DegradeAction::OomAction(oom_action),
        ],
    }
}

/// Whether the ladder can ever close a user pane/shell: only when the
/// explicit opt-in `CloseOldestPane` action is configured at Critical.
pub fn closes_user_panes(level: PressureLevel, oom_action: OomAction) -> bool {
    level == PressureLevel::Critical && oom_action == OomAction::CloseOldestPane
}

/// Thread-stack budget accounting (B9).
#[derive(Debug, Clone, Default)]
pub struct ThreadBudget {
    reserved_bytes: u64,
    threads: usize,
}

impl ThreadBudget {
    /// Try to reserve `stack_bytes` for one more thread.
    pub fn try_reserve(&mut self, stack_bytes: u64) -> Result<(), String> {
        if self.threads + 1 > THREAD_COUNT_CAP {
            return Err(format!(
                "thread cap {THREAD_COUNT_CAP} reached; refusing new worker"
            ));
        }
        if self.reserved_bytes + stack_bytes > THREAD_STACK_BUDGET_BYTES {
            return Err(format!(
                "thread stack budget {THREAD_STACK_BUDGET_BYTES} B exceeded"
            ));
        }
        self.reserved_bytes += stack_bytes;
        self.threads += 1;
        Ok(())
    }

    /// Release one thread's stack reservation.
    pub fn release(&mut self, stack_bytes: u64) {
        self.reserved_bytes = self.reserved_bytes.saturating_sub(stack_bytes);
        self.threads = self.threads.saturating_sub(1);
    }

    /// Currently reserved stack bytes.
    pub fn reserved_bytes(&self) -> u64 {
        self.reserved_bytes
    }

    /// Current thread count.
    pub fn threads(&self) -> usize {
        self.threads
    }
}
