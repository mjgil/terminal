// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Memory regression gate (task 43; §6.2 of `docs/spec-memory-budget.md`):
//! RSS samples are compared against a commit-based rolling baseline band
//! `max(+25 %, +8 MiB)` plus the absolute B1/B2 ceilings. The gate is
//! deterministic and unit-testable with a seeded regression control.

/// Absolute per-process RSS ceiling used as the hard gate cap (B1 idle
/// target ≤ 80 MiB plus the B2 per-pane budget for a small layout; the
/// running baseline is normally much lower so the relative band binds).
pub const ABSOLUTE_RSS_CEILING_BYTES: u64 = 80 * 1024 * 1024;
/// Relative band: sample may be at most baseline + 25 %.
pub const RELATIVE_BAND_PERCENT: u64 = 25;
/// Absolute band floor: sample may be at most baseline + 8 MiB even when the
/// baseline is tiny (avoids noise-driven flakiness).
pub const ABSOLUTE_BAND_BYTES: u64 = 8 * 1024 * 1024;

/// Gate configuration (pinned runner baseline + absolute ceiling).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryGate {
    pub baseline_bytes: u64,
    pub absolute_ceiling_bytes: u64,
}

impl Default for MemoryGate {
    fn default() -> Self {
        Self {
            baseline_bytes: 0,
            absolute_ceiling_bytes: ABSOLUTE_RSS_CEILING_BYTES,
        }
    }
}

/// Gate verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateVerdict {
    Pass { limit_bytes: u64 },
    Fail { limit_bytes: u64, sample_bytes: u64 },
}

impl MemoryGate {
    /// New gate for a recorded baseline.
    pub fn new(baseline_bytes: u64, absolute_ceiling_bytes: u64) -> Self {
        Self {
            baseline_bytes,
            absolute_ceiling_bytes,
        }
    }

    /// Effective limit: `min(ceiling, max(baseline + 25 %, baseline + 8 MiB))`.
    pub fn limit(&self) -> u64 {
        let relative = self.baseline_bytes + self.baseline_bytes * RELATIVE_BAND_PERCENT / 100;
        let floor = self.baseline_bytes + ABSOLUTE_BAND_BYTES;
        relative.max(floor).min(self.absolute_ceiling_bytes)
    }

    /// Evaluate a sample against the gate.
    pub fn evaluate(&self, sample_bytes: u64) -> GateVerdict {
        let limit_bytes = self.limit();
        if sample_bytes <= limit_bytes {
            GateVerdict::Pass { limit_bytes }
        } else {
            GateVerdict::Fail {
                limit_bytes,
                sample_bytes,
            }
        }
    }

    /// Whether the verdict passed.
    pub fn passes(&self, sample_bytes: u64) -> bool {
        matches!(self.evaluate(sample_bytes), GateVerdict::Pass { .. })
    }
}

/// Parse a baseline JSON line (from `scripts/memory-baseline.sh`) to extract
/// `rss_bytes` and `commit` (small hand-rolled scan; no JSON dependency).
pub fn parse_baseline_line(line: &str) -> Option<(String, u64)> {
    let commit = extract_string(line, "commit")?;
    let rss = extract_u64(line, "rss_bytes")?;
    Some((commit, rss))
}

fn extract_string(line: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let start = line.find(&needle)? + needle.len();
    let end = line[start..].find('"')?;
    Some(line[start..start + end].to_string())
}

fn extract_u64(line: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\":");
    let start = line.find(&needle)? + needle.len();
    let rest = &line[start..];
    let end = rest
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}
