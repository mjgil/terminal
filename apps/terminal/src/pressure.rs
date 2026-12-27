// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Memory-pressure monitor and non-destructive degradation ladder (task 39;
//! §5.1/§5.2, MEM-13/MEM-14 of `docs/spec-memory-budget.md`).
//!
//! The poller is low-frequency and allocation-light: Linux reads
//! `/proc/meminfo` `MemAvailable` plus cgroup v2 `memory.current`/`high`/
//! `max` through cached file contents; macOS uses the sampled fallback
//! (zeros when unavailable). Levels are computed from the signals and the
//! app soft budget; level changes emit a single transition event carrying the
//! ladder actions. The default Critical action is `degrade` (never closes
//! user panes); returning to Normal restores budgets lazily. Transition log
//! lines contain levels/actions only — never history text.

use crate::cache::{ladder_actions, DegradeAction, OomAction};
use crate::memory::{PressureLevel, SOFT_BUDGET_BYTES};

/// Minimum MemAvailable guard (512 MiB).
pub const MIN_AVAILABLE_GUARD_BYTES: u64 = 512 * 1024 * 1024;

/// Parsed pressure signals from meminfo/cgroup fixtures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PressureSample {
    pub mem_available_bytes: Option<u64>,
    pub total_ram_bytes: Option<u64>,
    pub cgroup_current_bytes: Option<u64>,
    pub cgroup_high_bytes: Option<u64>,
    /// `None` when cgroup `memory.max` is the literal `max`.
    pub cgroup_max_bytes: Option<u64>,
    /// True when `memory.max` was the literal `max`.
    pub cgroup_max_unlimited: bool,
}

/// Parse `MemAvailable: N kB` from `/proc/meminfo` text (bytes).
pub fn parse_meminfo_mem_available(text: &str) -> Option<u64> {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            let value: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(value * 1024);
        }
    }
    None
}

/// Parse `MemTotal: N kB` from `/proc/meminfo` text (bytes).
pub fn parse_meminfo_total(text: &str) -> Option<u64> {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let value: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(value * 1024);
        }
    }
    None
}

/// Parse a cgroup v2 numeric file (`12345` or `max`); returns `(bytes, unlimited)`.
pub fn parse_cgroup_value(text: &str) -> (Option<u64>, bool) {
    let trimmed = text.trim();
    if trimmed == "max" {
        return (None, true);
    }
    match trimmed.parse::<u64>() {
        Ok(value) => (Some(value), false),
        Err(_) => (None, false),
    }
}

/// Build a sample from fixture texts (meminfo, memory.current, memory.high,
/// memory.max).
pub fn sample_from_fixtures(
    meminfo: &str,
    memory_current: Option<&str>,
    memory_high: Option<&str>,
    memory_max: Option<&str>,
) -> PressureSample {
    let mut sample = PressureSample {
        mem_available_bytes: parse_meminfo_mem_available(meminfo),
        total_ram_bytes: parse_meminfo_total(meminfo),
        ..PressureSample::default()
    };
    if let Some(current) = memory_current {
        sample.cgroup_current_bytes = parse_cgroup_value(current).0;
    }
    if let Some(high) = memory_high {
        sample.cgroup_high_bytes = parse_cgroup_value(high).0;
    }
    if let Some(maximum) = memory_max {
        let (bytes, unlimited) = parse_cgroup_value(maximum);
        sample.cgroup_max_bytes = bytes;
        sample.cgroup_max_unlimited = unlimited;
    }
    sample
}

/// Monitor configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorConfig {
    /// App soft total (B11).
    pub soft_budget_bytes: u64,
    /// Optional hard cap (`--memory-max` or cgroup MemoryMax).
    pub hard_cap_bytes: Option<u64>,
    /// Critical hard-cap action (default Degrade).
    pub oom_action: OomAction,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            soft_budget_bytes: SOFT_BUDGET_BYTES,
            hard_cap_bytes: None,
            oom_action: OomAction::Degrade,
        }
    }
}

/// Compute the pressure level from a sample and the app's used soft bytes.
/// Precedence: Critical > High (Pressure) > Elevated > Normal.
pub fn evaluate(
    sample: &PressureSample,
    used_soft_bytes: u64,
    config: &MonitorConfig,
) -> PressureLevel {
    // Critical: cgroup MemoryMax reached or a configured hard cap exceeded.
    if let (Some(current), Some(maximum)) = (sample.cgroup_current_bytes, sample.cgroup_max_bytes) {
        if current >= maximum {
            return PressureLevel::Critical;
        }
    }
    if let Some(hard) = config.hard_cap_bytes {
        if used_soft_bytes >= hard {
            return PressureLevel::Critical;
        }
    }
    // Pressure/High: cgroup near MemoryHigh or low MemAvailable.
    if let (Some(current), Some(high)) = (sample.cgroup_current_bytes, sample.cgroup_high_bytes) {
        if current >= high {
            return PressureLevel::High;
        }
    }
    if let Some(available) = sample.mem_available_bytes {
        let guard = match sample.total_ram_bytes {
            Some(total) => MIN_AVAILABLE_GUARD_BYTES.max(total / 10),
            None => MIN_AVAILABLE_GUARD_BYTES,
        };
        if available < guard {
            return PressureLevel::High;
        }
    }
    // Elevated: soft total crossed.
    if used_soft_bytes >= config.soft_budget_bytes {
        return PressureLevel::Elevated;
    }
    PressureLevel::Normal
}

/// A single level transition with the ladder actions applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelEvent {
    pub from: PressureLevel,
    pub to: PressureLevel,
    pub actions: Vec<DegradeAction>,
    /// True when returning to Normal (budgets restore lazily).
    pub lazy_restore: bool,
}

/// Transition event state machine: emits one event per level change.
#[derive(Debug, Clone, Default)]
pub struct PressureMonitor {
    current: Option<PressureLevel>,
    transitions: u64,
}

impl PressureMonitor {
    /// New monitor (no current level yet).
    pub fn new() -> Self {
        Self::default()
    }

    /// Current level, if evaluated at least once.
    pub fn current(&self) -> Option<PressureLevel> {
        self.current
    }

    /// Number of emitted transitions.
    pub fn transitions(&self) -> u64 {
        self.transitions
    }

    /// Feed a new level. Returns `Some(event)` only when the level changed;
    /// repeated identical levels emit nothing (single transition event).
    pub fn update(&mut self, level: PressureLevel, oom_action: OomAction) -> Option<LevelEvent> {
        if self.current == Some(level) {
            return None;
        }
        let from = self.current.unwrap_or(PressureLevel::Normal);
        self.current = Some(level);
        self.transitions += 1;
        let actions = if level == PressureLevel::Normal {
            // MEM-13: returning to Normal restores budgets lazily — no
            // immediate reload actions.
            Vec::new()
        } else {
            ladder_actions(level, oom_action)
        };
        Some(LevelEvent {
            from,
            to: level,
            actions,
            lazy_restore: level == PressureLevel::Normal,
        })
    }

    /// One-line status banner text for MEM-14 (shown when degradation starts
    /// or ends); `None` at Normal.
    pub fn status_line(&self) -> Option<String> {
        match self.current? {
            PressureLevel::Normal => None,
            level => Some(format!(
                "memory pressure: {} (degraded — see --memory-report)",
                level.as_str()
            )),
        }
    }
}

/// Render a transition as a structured log line. Contains levels/action
/// kinds only — never history text or secrets.
pub fn format_transition(event: &LevelEvent) -> String {
    let actions: Vec<&str> = event
        .actions
        .iter()
        .map(|action| match action {
            DegradeAction::FlushWal => "flush_wal",
            DegradeAction::ClearQueryBuffers => "clear_query_buffers",
            DegradeAction::ShrinkInactiveCaches { .. } => "shrink_inactive_caches",
            DegradeAction::PauseBackfill => "pause_backfill",
            DegradeAction::TrimScrollback { .. } => "trim_scrollback",
            DegradeAction::DropGlyphCache => "drop_glyph_cache",
            DegradeAction::ShrinkWriterQueue { .. } => "shrink_writer_queue",
            DegradeAction::ReduceFrameCaps => "reduce_frame_caps",
            DegradeAction::FreeAllCaches => "free_all_caches",
            DegradeAction::FreeAllScrollback => "free_all_scrollback",
            DegradeAction::OomAction(_) => "oom_action",
        })
        .collect();
    format!(
        "pressure transition {} -> {} actions=[{}] lazy_restore={}",
        event.from.as_str(),
        event.to.as_str(),
        actions.join(","),
        event.lazy_restore
    )
}

/// Whether the default Critical handling is non-destructive (no user panes
/// closed).
pub fn critical_is_non_destructive(oom_action: OomAction) -> bool {
    oom_action == OomAction::Degrade
}

/// Live sample from the local OS (Linux `/proc/meminfo` + cgroup v2 under
/// `/sys/fs/cgroup`; other platforms yield an empty sample). Files are read
/// as plain strings (small, allocation-light) and are missing gracefully.
pub fn read_live_sample() -> PressureSample {
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let current = std::fs::read_to_string("/sys/fs/cgroup/memory.current").ok();
    let high = std::fs::read_to_string("/sys/fs/cgroup/memory.high").ok();
    let maximum = std::fs::read_to_string("/sys/fs/cgroup/memory.max").ok();
    sample_from_fixtures(
        &meminfo,
        current.as_deref(),
        high.as_deref(),
        maximum.as_deref(),
    )
}
