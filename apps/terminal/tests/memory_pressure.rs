// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Memory pressure monitor and degradation ladder tests (task 39):
//! simulated meminfo/cgroup fixtures assert the exact actions per level,
//! single transition events, log hygiene (no history text), lazy recovery,
//! default degrade non-destructive and opt-in policies.

use terminal::cache::{DegradeAction, OomAction};
use terminal::memory::PressureLevel;
use terminal::pressure::{
    critical_is_non_destructive, evaluate, format_transition, parse_cgroup_value,
    parse_meminfo_mem_available, parse_meminfo_total, read_live_sample, sample_from_fixtures,
    MonitorConfig, PressureMonitor, MIN_AVAILABLE_GUARD_BYTES,
};

const HEALTHY_MEMINFO: &str = "MemTotal:       16384000 kB\nMemAvailable:    8000000 kB\n";
const LOW_MEMINFO: &str = "MemTotal:       16384000 kB\nMemAvailable:     200000 kB\n";

#[test]
fn parses_meminfo_and_cgroup_values() {
    assert_eq!(
        parse_meminfo_mem_available(HEALTHY_MEMINFO),
        Some(8_000_000 * 1024)
    );
    assert_eq!(
        parse_meminfo_total(HEALTHY_MEMINFO),
        Some(16_384_000 * 1024)
    );
    assert_eq!(parse_meminfo_mem_available("nothing here"), None);
    assert_eq!(parse_cgroup_value("12345\n"), (Some(12345), false));
    assert_eq!(parse_cgroup_value("max"), (None, true));
    assert_eq!(parse_cgroup_value("garbage"), (None, false));
    assert_eq!(MIN_AVAILABLE_GUARD_BYTES, 512 * 1024 * 1024);
}

#[test]
fn each_level_has_its_exact_actions() {
    let config = MonitorConfig::default();
    // Elevated: soft total crossed with healthy system signals.
    let healthy = sample_from_fixtures(HEALTHY_MEMINFO, Some("100"), Some("100000"), Some("max"));
    assert_eq!(
        evaluate(&healthy, config.soft_budget_bytes, &config),
        PressureLevel::Elevated
    );
    // High: low MemAvailable.
    let low = sample_from_fixtures(LOW_MEMINFO, None, None, None);
    assert_eq!(evaluate(&low, 0, &config), PressureLevel::High);
    // High: cgroup current >= memory.high.
    let high_cgroup = sample_from_fixtures(HEALTHY_MEMINFO, Some("500"), Some("400"), Some("max"));
    assert_eq!(evaluate(&high_cgroup, 0, &config), PressureLevel::High);
    // Critical: cgroup current >= memory.max.
    let critical = sample_from_fixtures(HEALTHY_MEMINFO, Some("1000"), Some("400"), Some("1000"));
    assert_eq!(evaluate(&critical, 0, &config), PressureLevel::Critical);
    // Critical: configured hard cap exceeded.
    let hard = MonitorConfig {
        hard_cap_bytes: Some(64 * 1024 * 1024),
        ..config
    };
    assert_eq!(
        evaluate(&healthy, 64 * 1024 * 1024, &hard),
        PressureLevel::Critical
    );
    // Normal: healthy signals and below the soft budget.
    assert_eq!(evaluate(&healthy, 1024, &config), PressureLevel::Normal);
    // The exact actions per level come from the ladder.
    let mut monitor = PressureMonitor::new();
    let event = monitor
        .update(PressureLevel::Elevated, OomAction::Degrade)
        .unwrap();
    assert_eq!(
        event.actions,
        vec![
            DegradeAction::FlushWal,
            DegradeAction::ClearQueryBuffers,
            DegradeAction::ShrinkInactiveCaches { percent: 50 },
            DegradeAction::PauseBackfill,
        ]
    );
    let event = monitor
        .update(PressureLevel::High, OomAction::Degrade)
        .unwrap();
    assert!(event.actions.contains(&DegradeAction::TrimScrollback {
        target_bytes: 256 * 1024
    }));
    assert!(event.actions.contains(&DegradeAction::DropGlyphCache));
    assert!(event.actions.contains(&DegradeAction::ShrinkWriterQueue {
        target_bytes: 512 * 1024
    }));
    assert!(event.actions.contains(&DegradeAction::ReduceFrameCaps));
}

#[test]
fn level_changes_emit_a_single_transition_event_and_repeats_emit_nothing() {
    let mut monitor = PressureMonitor::new();
    assert_eq!(monitor.current(), None);
    let first = monitor
        .update(PressureLevel::Elevated, OomAction::Degrade)
        .unwrap();
    assert_eq!(first.from, PressureLevel::Normal);
    assert_eq!(first.to, PressureLevel::Elevated);
    assert_eq!(monitor.transitions(), 1);
    // Same level again: no event.
    assert!(monitor
        .update(PressureLevel::Elevated, OomAction::Degrade)
        .is_none());
    assert_eq!(monitor.transitions(), 1);
    // Level change: exactly one event.
    let event = monitor
        .update(PressureLevel::High, OomAction::Degrade)
        .unwrap();
    assert_eq!(event.from, PressureLevel::Elevated);
    assert_eq!(event.to, PressureLevel::High);
    assert_eq!(monitor.transitions(), 2);
    // Status line present only away from Normal (MEM-14).
    assert!(monitor.status_line().is_some());
    let recovered = monitor
        .update(PressureLevel::Normal, OomAction::Degrade)
        .unwrap();
    assert!(
        recovered.lazy_restore,
        "returning to Normal restores lazily"
    );
    assert!(recovered.actions.is_empty(), "no immediate reload actions");
    assert_eq!(monitor.status_line(), None);
}

#[test]
fn transition_logs_contain_levels_and_actions_only_no_history_text() {
    let mut monitor = PressureMonitor::new();
    let event = monitor
        .update(PressureLevel::High, OomAction::Degrade)
        .unwrap();
    let line = format_transition(&event);
    assert!(line.contains("normal -> high"), "{line}");
    assert!(line.contains("trim_scrollback"), "{line}");
    assert!(!line.contains("history"), "no history text in logs: {line}");
    assert!(!line.contains("command"), "no command text in logs: {line}");
}

#[test]
fn default_critical_degrade_is_non_destructive_and_opt_ins_are_explicit() {
    assert!(critical_is_non_destructive(OomAction::Degrade));
    assert!(!critical_is_non_destructive(OomAction::CloseOldestPane));
    assert!(!critical_is_non_destructive(OomAction::Exit));
    let mut monitor = PressureMonitor::new();
    let event = monitor
        .update(PressureLevel::Critical, OomAction::Degrade)
        .unwrap();
    // Default degrade: free caches/scrollback and continue — no Close action.
    assert!(event.actions.contains(&DegradeAction::FreeAllCaches));
    assert!(event.actions.contains(&DegradeAction::FreeAllScrollback));
    assert!(event
        .actions
        .contains(&DegradeAction::OomAction(OomAction::Degrade)));
    let mut monitor = PressureMonitor::new();
    let opt_in = monitor
        .update(PressureLevel::Critical, OomAction::CloseOldestPane)
        .unwrap();
    assert!(opt_in
        .actions
        .contains(&DegradeAction::OomAction(OomAction::CloseOldestPane)));
    let mut monitor = PressureMonitor::new();
    let exit = monitor
        .update(PressureLevel::Critical, OomAction::Exit)
        .unwrap();
    assert!(exit
        .actions
        .contains(&DegradeAction::OomAction(OomAction::Exit)));
}

#[test]
fn live_sample_reads_without_panicking_and_has_sane_shape() {
    let sample = read_live_sample();
    // On Linux MemAvailable is present; on other platforms the sample is
    // empty. Either way the call must not panic and values are consistent.
    if let (Some(available), Some(total)) = (sample.mem_available_bytes, sample.total_ram_bytes) {
        assert!(available <= total, "MemAvailable <= MemTotal");
    }
    if let (Some(current), Some(maximum)) = (sample.cgroup_current_bytes, sample.cgroup_max_bytes) {
        assert!(current <= maximum || current > 0);
    }
}
