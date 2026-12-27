// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Memory counter, pressure level, report/JSON and baseline script tests
//! (task 37).

use terminal::memory::{
    report, report_json, report_text, run_memory_report, Component, MemoryCounters, PressureLevel,
    SOFT_BUDGET_BYTES,
};

#[test]
fn mutating_each_component_changes_only_its_counter() {
    let components = [
        Component::Grids,
        Component::Scrollback,
        Component::PaneMetadata,
        Component::PtyQueue,
        Component::History,
        Component::Cache,
        Component::UiBuffers,
        Component::ThreadStacks,
    ];
    for component in components {
        let mut counters = MemoryCounters::default();
        assert_eq!(counters.total_bytes(), 0);
        counters.add(component, 1024);
        assert_eq!(counters.total_bytes(), 1024, "{component:?}");
        // Exactly one field is non-zero.
        let snapshot = counters;
        let fields = [
            snapshot.grids_bytes,
            snapshot.scrollback_bytes,
            snapshot.pane_metadata_bytes,
            snapshot.pty_queue_bytes,
            snapshot.history_bytes,
            snapshot.cache_bytes,
            snapshot.ui_buffers_bytes,
            snapshot.thread_stack_bytes,
        ];
        assert_eq!(
            fields.iter().filter(|value| **value > 0).count(),
            1,
            "{component:?}"
        );
        // Setting replaces the value; clearing zeroes only that component.
        counters.set(component, 4096);
        assert_eq!(counters.total_bytes(), 4096);
        counters.clear(component);
        assert_eq!(counters.total_bytes(), 0);
    }
}

#[test]
fn closing_pane_and_cache_zeroes_counter_totals() {
    let mut counters = MemoryCounters::default();
    counters.add(Component::Grids, 1000);
    counters.add(Component::Scrollback, 2000);
    counters.add(Component::PtyQueue, 3000);
    counters.add(Component::Cache, 4000);
    assert_eq!(counters.total_bytes(), 10000);
    // Closing a pane releases grid, scrollback and its queue.
    counters.clear(Component::Grids);
    counters.clear(Component::Scrollback);
    counters.clear(Component::PtyQueue);
    assert_eq!(counters.total_bytes(), 4000);
    // Clearing the cache leaves zero.
    counters.clear(Component::Cache);
    assert_eq!(counters.total_bytes(), 0);
    counters.clear_all();
    assert_eq!(counters, MemoryCounters::default());
}

#[test]
fn pressure_level_thresholds_follow_the_soft_budget() {
    let budget = SOFT_BUDGET_BYTES;
    assert_eq!(PressureLevel::from_usage(0, budget), PressureLevel::Normal);
    assert_eq!(
        PressureLevel::from_usage(budget * 69 / 100, budget),
        PressureLevel::Normal
    );
    assert_eq!(
        PressureLevel::from_usage(budget * 71 / 100, budget),
        PressureLevel::Elevated
    );
    assert_eq!(
        PressureLevel::from_usage(budget * 70 / 100 + 1, budget),
        PressureLevel::Elevated
    );
    assert_eq!(
        PressureLevel::from_usage(budget * 86 / 100, budget),
        PressureLevel::High
    );
    assert_eq!(
        PressureLevel::from_usage(budget * 96 / 100, budget),
        PressureLevel::Critical
    );
    assert_eq!(PressureLevel::Normal.as_str(), "normal");
    assert_eq!(PressureLevel::Critical.as_str(), "critical");
}

fn parse_json_value<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let end = rest.find([',', '}'])?;
    Some(rest[..end].trim_matches('"'))
}

#[test]
fn json_report_schema_and_values_parse() {
    let mut counters = MemoryCounters::default();
    counters.add(Component::Grids, 123);
    counters.add(Component::ThreadStacks, 512 * 1024);
    let report = report(counters, SOFT_BUDGET_BYTES);
    let json = report_json(&report);
    for key in [
        "rss_bytes",
        "peak_rss_bytes",
        "virtual_bytes",
        "budget_bytes",
        "pressure_level",
        "threads",
        "grids_bytes",
        "scrollback_bytes",
        "pane_metadata_bytes",
        "pty_queue_bytes",
        "history_bytes",
        "cache_bytes",
        "ui_buffers_bytes",
        "thread_stack_bytes",
        "total_component_bytes",
    ] {
        assert!(
            json.contains(&format!("\"{key}\":")),
            "missing {key} in {json}"
        );
    }
    assert!(json.starts_with('{') && json.ends_with('}'));
    assert_eq!(parse_json_value(&json, "grids_bytes"), Some("123"));
    assert_eq!(
        parse_json_value(&json, "total_component_bytes"),
        Some("524411")
    );
    assert_eq!(parse_json_value(&json, "budget_bytes"), Some("268435456"));
    let level = parse_json_value(&json, "pressure_level").unwrap();
    assert!(
        ["normal", "elevated", "high", "critical"].contains(&level),
        "unexpected pressure level {level}"
    );
    let threads: u64 = parse_json_value(&json, "threads").unwrap().parse().unwrap();
    assert!(threads >= 1, "thread count reported");
    let rss: u64 = parse_json_value(&json, "rss_bytes")
        .unwrap()
        .parse()
        .unwrap();
    let peak: u64 = parse_json_value(&json, "peak_rss_bytes")
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        peak >= rss || rss == 0,
        "peak RSS should be >= RSS: {peak} vs {rss}"
    );
    // Text report carries the same counts.
    let text = report_text(&report);
    assert!(text.contains("grids_bytes: 123"));
    assert!(text.contains("pressure_level: "));
}

#[test]
fn headless_memory_report_command_returns_json_and_exit_0() {
    let (json, code) = run_memory_report(true);
    assert_eq!(code, 0);
    assert!(json.starts_with('{'));
    assert!(json.contains("\"rss_bytes\":"));
    let (text, code) = run_memory_report(false);
    assert_eq!(code, 0);
    assert!(text.starts_with("terminal memory report"));
}

#[test]
fn baseline_script_records_commit_build_hardware_and_workload_metadata() {
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/memory-baseline.sh");
    assert!(script.exists(), "scripts/memory-baseline.sh exists");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&script).unwrap().permissions().mode() & 0o111;
        assert_ne!(mode, 0, "script must be executable");
    }
    // The script must reference the metadata fields and the memory-report
    // flag (static check: it needs a release binary to run here).
    let text = std::fs::read_to_string(&script).unwrap();
    for needle in [
        "commit",
        "build_profile",
        "os",
        "arch",
        "workload",
        "--memory-report",
        "--json",
    ] {
        assert!(text.contains(needle), "script missing {needle}");
    }
}
