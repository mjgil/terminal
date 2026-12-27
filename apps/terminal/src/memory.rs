// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Memory counters, pressure level and `terminal --memory-report` (task 37;
//! §6.1 of `docs/spec-memory-budget.md`). Each component has its own byte
//! counter so a change in one component changes only that counter; closing a
//! pane or clearing a cache zeroes the matching counters. The report
//! distinguishes RSS, peak RSS, virtual size and component counters, and can
//! be rendered as JSON (`--json`).

use std::fmt::Write as _;

/// App soft total budget (B11 default, 256 MiB).
pub const SOFT_BUDGET_BYTES: u64 = 256 * 1024 * 1024;
/// Elevates at 70% of the soft budget.
pub const ELEVATED_PERCENT: u64 = 70;
/// High pressure at 85%.
pub const HIGH_PERCENT: u64 = 85;
/// Critical at 95%.
pub const CRITICAL_PERCENT: u64 = 95;

/// Per-component retained-byte counters (MEM-6/MEM-8).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryCounters {
    /// Dense screen grids (`Terminal` cells).
    pub grids_bytes: u64,
    /// Scrollback rings.
    pub scrollback_bytes: u64,
    /// Pane metadata (ids, titles, cwds, lifecycle records).
    pub pane_metadata_bytes: u64,
    /// Bounded per-pane PTY output queues (B4).
    pub pty_queue_bytes: u64,
    /// History writer queue + SQLite page cache/WAL (B5/B7).
    pub history_bytes: u64,
    /// Glyph/image caches (B8).
    pub cache_bytes: u64,
    /// UI buffers.
    pub ui_buffers_bytes: u64,
    /// Reserved thread stacks (B9).
    pub thread_stack_bytes: u64,
}

impl MemoryCounters {
    /// Sum of every component counter.
    pub fn total_bytes(&self) -> u64 {
        self.grids_bytes
            + self.scrollback_bytes
            + self.pane_metadata_bytes
            + self.pty_queue_bytes
            + self.history_bytes
            + self.cache_bytes
            + self.ui_buffers_bytes
            + self.thread_stack_bytes
    }

    /// Set one component and return the previous total (helpers used by the
    /// app when a pane opens/closes).
    pub fn set(&mut self, component: Component, bytes: u64) {
        match component {
            Component::Grids => self.grids_bytes = bytes,
            Component::Scrollback => self.scrollback_bytes = bytes,
            Component::PaneMetadata => self.pane_metadata_bytes = bytes,
            Component::PtyQueue => self.pty_queue_bytes = bytes,
            Component::History => self.history_bytes = bytes,
            Component::Cache => self.cache_bytes = bytes,
            Component::UiBuffers => self.ui_buffers_bytes = bytes,
            Component::ThreadStacks => self.thread_stack_bytes = bytes,
        }
    }

    /// Add to one component counter (saturating).
    pub fn add(&mut self, component: Component, bytes: u64) {
        let slot = match component {
            Component::Grids => &mut self.grids_bytes,
            Component::Scrollback => &mut self.scrollback_bytes,
            Component::PaneMetadata => &mut self.pane_metadata_bytes,
            Component::PtyQueue => &mut self.pty_queue_bytes,
            Component::History => &mut self.history_bytes,
            Component::Cache => &mut self.cache_bytes,
            Component::UiBuffers => &mut self.ui_buffers_bytes,
            Component::ThreadStacks => &mut self.thread_stack_bytes,
        };
        *slot = slot.saturating_add(bytes);
    }

    /// Zero one component counter (closing a pane/cache releases it).
    pub fn clear(&mut self, component: Component) {
        self.set(component, 0);
    }

    /// Zero every counter (all panes and caches released).
    pub fn clear_all(&mut self) {
        *self = Self::default();
    }
}

/// Named memory components.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Component {
    Grids,
    Scrollback,
    PaneMetadata,
    PtyQueue,
    History,
    Cache,
    UiBuffers,
    ThreadStacks,
}

/// Pressure level derived from used bytes vs the soft budget (§5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressureLevel {
    Normal,
    Elevated,
    High,
    Critical,
}

impl PressureLevel {
    /// Compute the pressure level for `used_bytes` against `budget_bytes`.
    pub fn from_usage(used_bytes: u64, budget_bytes: u64) -> Self {
        if budget_bytes == 0 {
            return if used_bytes == 0 {
                PressureLevel::Normal
            } else {
                PressureLevel::Critical
            };
        }
        let percent = used_bytes.saturating_mul(100) / budget_bytes;
        if percent >= CRITICAL_PERCENT {
            PressureLevel::Critical
        } else if percent >= HIGH_PERCENT {
            PressureLevel::High
        } else if percent >= ELEVATED_PERCENT {
            PressureLevel::Elevated
        } else {
            PressureLevel::Normal
        }
    }

    /// Lower-case name used in reports/JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            PressureLevel::Normal => "normal",
            PressureLevel::Elevated => "elevated",
            PressureLevel::High => "high",
            PressureLevel::Critical => "critical",
        }
    }
}

/// Process memory metrics, kept distinct (RSS vs peak RSS vs virtual size).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProcessMetrics {
    pub rss_bytes: u64,
    pub peak_rss_bytes: u64,
    pub virtual_bytes: u64,
}

/// Full memory report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryReport {
    pub process: ProcessMetrics,
    pub counters: MemoryCounters,
    pub pressure: PressureLevel,
    pub budget_bytes: u64,
    pub threads: u64,
}

/// Sample process metrics: `/proc/self/status` on Linux (VmRSS/VmHWM/VmSize);
/// on macOS the RSS is read from `ps -o rss= -p <pid>` (kilobytes) because
/// there is no `/proc`; zeros when unavailable.
pub fn sample_process_metrics() -> ProcessMetrics {
    #[cfg(target_os = "macos")]
    {
        if let Some(rss) = macos_rss_bytes() {
            return ProcessMetrics {
                rss_bytes: rss,
                peak_rss_bytes: rss,
                virtual_bytes: 0,
            };
        }
    }
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return ProcessMetrics::default();
    };
    let mut metrics = ProcessMetrics::default();
    for line in status.lines() {
        let mut fields = line.split_whitespace();
        let key = fields.next().unwrap_or("");
        let value_kb: u64 = fields.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        match key {
            "VmRSS:" => metrics.rss_bytes = value_kb * 1024,
            "VmHWM:" => metrics.peak_rss_bytes = value_kb * 1024,
            "VmSize:" => metrics.virtual_bytes = value_kb * 1024,
            _ => {}
        }
    }
    metrics
}

/// macOS RSS sample via `ps -o rss= -p <pid>` (kilobytes → bytes).
#[cfg(target_os = "macos")]
fn macos_rss_bytes() -> Option<u64> {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let kb: u64 = text.trim().parse().ok()?;
    Some(kb * 1024)
}

fn thread_count() -> u64 {
    let Ok(entries) = std::fs::read_dir("/proc/self/task") else {
        return 1;
    };
    entries.count() as u64
}

/// Build a report from the component counters at the default soft budget.
pub fn report(counters: MemoryCounters, budget_bytes: u64) -> MemoryReport {
    let process = sample_process_metrics();
    // Pressure considers the higher of component total and RSS.
    let used = counters.total_bytes().max(process.rss_bytes);
    MemoryReport {
        process,
        counters,
        pressure: PressureLevel::from_usage(used, budget_bytes),
        budget_bytes,
        threads: thread_count(),
    }
}

/// Hand-rolled JSON rendering (no serde dependency in the app crate).
pub fn report_json(report: &MemoryReport) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"rss_bytes\":{},\"peak_rss_bytes\":{},\"virtual_bytes\":{},\"budget_bytes\":{},\"pressure_level\":\"{}\",\"threads\":{},\"components\":{{\"grids_bytes\":{},\"scrollback_bytes\":{},\"pane_metadata_bytes\":{},\"pty_queue_bytes\":{},\"history_bytes\":{},\"cache_bytes\":{},\"ui_buffers_bytes\":{},\"thread_stack_bytes\":{}}},\"total_component_bytes\":{}}}",
        report.process.rss_bytes,
        report.process.peak_rss_bytes,
        report.process.virtual_bytes,
        report.budget_bytes,
        report.pressure.as_str(),
        report.threads,
        report.counters.grids_bytes,
        report.counters.scrollback_bytes,
        report.counters.pane_metadata_bytes,
        report.counters.pty_queue_bytes,
        report.counters.history_bytes,
        report.counters.cache_bytes,
        report.counters.ui_buffers_bytes,
        report.counters.thread_stack_bytes,
        report.counters.total_bytes()
    );
    out
}

/// Human-readable report (counts/bytes only; never history text).
pub fn report_text(report: &MemoryReport) -> String {
    format!(
        "terminal memory report\nrss_bytes: {}\npeak_rss_bytes: {}\nvirtual_bytes: {}\nbudget_bytes: {}\npressure_level: {}\nthreads: {}\ngrids_bytes: {}\nscrollback_bytes: {}\npane_metadata_bytes: {}\npty_queue_bytes: {}\nhistory_bytes: {}\ncache_bytes: {}\nui_buffers_bytes: {}\nthread_stack_bytes: {}\ntotal_component_bytes: {}\n",
        report.process.rss_bytes,
        report.process.peak_rss_bytes,
        report.process.virtual_bytes,
        report.budget_bytes,
        report.pressure.as_str(),
        report.threads,
        report.counters.grids_bytes,
        report.counters.scrollback_bytes,
        report.counters.pane_metadata_bytes,
        report.counters.pty_queue_bytes,
        report.counters.history_bytes,
        report.counters.cache_bytes,
        report.counters.ui_buffers_bytes,
        report.counters.thread_stack_bytes,
        report.counters.total_bytes()
    )
}

/// Run the headless `--memory-report [--json]` command. Returns output text
/// and exit code 0.
pub fn run_memory_report(json: bool) -> (String, i32) {
    let report = report(MemoryCounters::default(), SOFT_BUDGET_BYTES);
    let text = if json {
        report_json(&report)
    } else {
        report_text(&report)
    };
    (text, 0)
}
