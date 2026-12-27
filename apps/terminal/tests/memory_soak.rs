// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Memory/soak harness tests and regression gate controls (task 43):
//! ramp-up bounded-RSS 8-pane flood, gate pass/fail bands, seeded regression
//! control proving the gate fails, baseline JSON metadata, and the harness
//! script's documented suites.

use std::time::{Duration, Instant};

use terminal::memory::{sample_process_metrics, PressureLevel};
use terminal::memory_gate::{
    parse_baseline_line, GateVerdict, MemoryGate, ABSOLUTE_BAND_BYTES, ABSOLUTE_RSS_CEILING_BYTES,
    RELATIVE_BAND_PERCENT,
};
use terminal::pressure::{evaluate, sample_from_fixtures, MonitorConfig};
use terminal::session_manager::SessionManager;

fn soak_seconds() -> u64 {
    // `TERMINAL_SOAK_4H=1` is the documented long soak (4 hours, 8 panes,
    // nightly/pinned runner only; never PR CI). It wins over TERMINAL_SOAK.
    if std::env::var("TERMINAL_SOAK_4H").as_deref() == Ok("1") {
        4 * 60 * 60
    } else if std::env::var("TERMINAL_SOAK").as_deref() == Ok("1") {
        60
    } else {
        2
    }
}

#[test]
fn gate_band_is_max_relative_or_absolute_floor_capped_by_the_ceiling() {
    assert_eq!(ABSOLUTE_RSS_CEILING_BYTES, 80 * 1024 * 1024);
    assert_eq!(RELATIVE_BAND_PERCENT, 25);
    assert_eq!(ABSOLUTE_BAND_BYTES, 8 * 1024 * 1024);
    // Small baseline: the +8 MiB floor binds.
    let small = MemoryGate::new(2 * 1024 * 1024, ABSOLUTE_RSS_CEILING_BYTES);
    assert_eq!(small.limit(), 10 * 1024 * 1024);
    // Large baseline: the +25 % band binds.
    let large = MemoryGate::new(60 * 1024 * 1024, ABSOLUTE_RSS_CEILING_BYTES);
    assert_eq!(large.limit(), 75 * 1024 * 1024);
    // The absolute ceiling caps everything (no sample can pass above B1).
    let huge = MemoryGate::new(120 * 1024 * 1024, ABSOLUTE_RSS_CEILING_BYTES);
    assert_eq!(huge.limit(), ABSOLUTE_RSS_CEILING_BYTES);
}

#[test]
fn seeded_regression_control_proves_the_gate_fails() {
    let baseline = 20 * 1024 * 1024u64;
    let gate = MemoryGate::new(baseline, ABSOLUTE_RSS_CEILING_BYTES);
    // Passing sample within the band.
    assert!(gate.passes(baseline));
    assert!(matches!(
        gate.evaluate(baseline + 4 * 1024 * 1024),
        GateVerdict::Pass { .. }
    ));
    // Seeded regression: a 50 % RSS increase (above the +25 % band and the
    // +8 MiB floor for this 20 MiB baseline) must fail the gate.
    let regressed = baseline + baseline * 50 / 100;
    let verdict = gate.evaluate(regressed);
    match verdict {
        GateVerdict::Fail {
            limit_bytes,
            sample_bytes,
        } => {
            assert_eq!(sample_bytes, regressed);
            assert!(sample_bytes > limit_bytes);
        }
        other => panic!("seeded regression control must fail the gate, got {other:?}"),
    }
    // An absolute ceiling breach fails even with a matching baseline.
    let over_ceiling = MemoryGate::new(ABSOLUTE_RSS_CEILING_BYTES, ABSOLUTE_RSS_CEILING_BYTES);
    assert!(!over_ceiling.passes(ABSOLUTE_RSS_CEILING_BYTES + 1));
}

#[test]
fn baseline_metadata_is_parsed_from_the_json_line() {
    let line = r#"{"commit":"abc1234","build_profile":"release","os":"Linux","arch":"aarch64","host":"h","workload":"idle-1-pane","rss_bytes":2793472,"peak_rss_bytes":2793472,"virtual_bytes":15056896,"budget_bytes":268435456,"pressure_level":"normal","threads":1,"components":{},"total_component_bytes":0}"#;
    let (commit, rss) = parse_baseline_line(line).unwrap();
    assert_eq!(commit, "abc1234");
    assert_eq!(rss, 2_793_472);
    assert!(parse_baseline_line("not json").is_none());
}

#[test]
fn eight_pane_flood_keeps_rss_bounded_without_growth() {
    if !std::path::Path::new("/bin/sh").exists() {
        return;
    }
    let mut manager = SessionManager::new();
    for _ in 0..8 {
        manager.spawn_pane(24, 80).expect("spawn pane");
    }
    // Flood every pane with fast output.
    for index in 0..8 {
        if let Some(pane) = manager.pane_mut(index) {
            pane.write(b"yes\n");
        }
    }
    let deadline = Instant::now() + Duration::from_secs(soak_seconds());
    let mut samples = Vec::new();
    let mut chunks = Vec::new();
    while Instant::now() < deadline {
        chunks.clear();
        manager.drain_frame(&mut chunks);
        // Bounded per-frame drain: at most 64 KiB per pane per frame.
        for (_id, data) in &chunks {
            assert!(data.len() <= 64 * 1024);
        }
        samples.push(sample_process_metrics().rss_bytes);
        std::thread::sleep(Duration::from_millis(20));
    }
    manager.close_all();
    assert_eq!(manager.thread_accounting().live_readers(), 0);
    let first = samples.iter().copied().find(|rss| *rss > 0).unwrap_or(0);
    let last = samples.last().copied().unwrap_or(0);
    if first > 0 {
        // RSS must not grow unboundedly under a bounded flood: allow a 50 %
        // warm-up band plus 16 MiB slack.
        let limit = first + first / 2 + 16 * 1024 * 1024;
        assert!(
            last <= limit,
            "8-pane flood RSS grew: first={first} last={last} limit={limit}"
        );
        // Post-warm-up slope: drop the first 10 % of samples (warm-up) and
        // compare the mean of the first and last tenths of the remainder.
        let warm = samples.len() / 10;
        let rest = &samples[warm..];
        let tenth = (rest.len() / 10).max(1);
        let head_mean = rest[..tenth].iter().map(|v| *v as i128).sum::<i128>() / tenth as i128;
        let tail_mean = rest[rest.len() - tenth..]
            .iter()
            .map(|v| *v as i128)
            .sum::<i128>()
            / tenth as i128;
        let slope_bytes_per_sample = (tail_mean - head_mean) / (rest.len() as i128).max(1);
        eprintln!(
            "8-pane flood: first_rss={first} last_rss={last} samples={} warmup_dropped={warm} head_mean={head_mean} tail_mean={tail_mean} slope_bytes_per_sample={slope_bytes_per_sample}",
            samples.len()
        );
        if std::env::var("TERMINAL_SOAK_4H").as_deref() == Ok("1") {
            // The long soak must show a near-zero post-warm-up slope.
            assert!(
                tail_mean <= head_mean + 1024 * 1024,
                "4h soak RSS slope too steep: head={head_mean} tail={tail_mean}"
            );
        }
    }
}

#[test]
fn simulated_512_mib_low_memory_trigger_reaches_high_pressure() {
    // Fixture: 512 MiB RAM with MemAvailable below max(512 MiB, 10 % RAM).
    let meminfo = "MemTotal:        524288 kB\nMemAvailable:     20480 kB\n";
    let sample = sample_from_fixtures(meminfo, None, None, None);
    let config = MonitorConfig::default();
    assert_eq!(
        evaluate(&sample, 64 * 1024 * 1024, &config),
        PressureLevel::High
    );
}

#[test]
fn soak_script_documents_all_suites_and_is_executable() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/soak.sh");
    assert!(script.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&script).unwrap().permissions().mode() & 0o111;
        assert_ne!(mode, 0);
    }
    let text = std::fs::read_to_string(&script).unwrap();
    for suite in [
        "fuzz",
        "memory_soak",
        "lifecycle_cycles",
        "memory_pressure",
        "search_latency",
        "store_schema",
        "memory-baseline.sh",
        "TERMINAL_SOAK",
        "TERMINAL_HISTORY_LONG",
    ] {
        assert!(text.contains(suite), "soak.sh missing {suite}");
    }
}
