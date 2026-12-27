// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Optional `--memory-max SIZE` launcher hard cap (task 40; §5.3 of
//! `docs/spec-memory-budget.md`).
//!
//! Linux v1: requires a systemd **user manager** with delegated cgroup v2
//! memory controller and a session bus. The app is launched inside a
//! transient user scope sized with `MemoryHigh < MemoryMax`,
//! `MemorySwapMax=0`, `TasksMax` and `OOMPolicy=kill`; the caller shell stays
//! outside the unit and GUI/session environment variables are forwarded
//! explicitly. When the requirements are missing, `--memory-max` is refused
//! with a clear error — there is no silent fallback. macOS uses a sampled
//! physical-RSS watchdog (explicitly labelled as not an address-space bound).

use std::ffi::OsString;
use std::path::Path;

/// Environment variables forwarded into the transient user scope so GUI and
/// session-bus access keep working (at least these per §5.3).
pub const FORWARDED_ENV: &[&str] = &[
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "XDG_SESSION_DESKTOP",
    "WAYLAND_SOCKET",
    "AT_SPI_BUS_ADDRESS",
];

/// Parsed `--memory-max` size.
pub fn parse_memory_size(raw: &str) -> Result<u64, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("memory size must not be empty".to_string());
    }
    let (digits, suffix) = split_size(trimmed);
    let value: u64 = digits.parse().map_err(|_| {
        format!("invalid memory size `{raw}`: expected a number with optional K/M/G suffix")
    })?;
    let multiplier: u64 = match suffix.to_ascii_uppercase().as_str() {
        "" | "B" => 1,
        "K" | "KB" | "KIB" => 1024,
        "M" | "MB" | "MIB" => 1024 * 1024,
        "G" | "GB" | "GIB" => 1024 * 1024 * 1024,
        _ => return Err(format!("invalid memory suffix in `{raw}`")),
    };
    if value == 0 {
        return Err("memory size must be greater than 0".to_string());
    }
    value
        .checked_mul(multiplier)
        .ok_or_else(|| format!("memory size `{raw}` is too large"))
}

fn split_size(raw: &str) -> (&str, &str) {
    let split = raw
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(raw.len());
    (&raw[..split], &raw[split..])
}

/// Why `--memory-max` is refused on this environment (no silent fallback).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefusalReason {
    /// `--memory-max` systemd scoping is Linux-only in v1.
    NotLinux,
    /// No session D-Bus address for the user manager.
    MissingSessionBus,
    /// No systemd user manager socket (`$XDG_RUNTIME_DIR/systemd/private`).
    MissingUserManager,
    /// The delegated cgroup v2 memory controller is not available.
    MissingMemoryController,
}

impl std::fmt::Display for RefusalReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotLinux => write!(
                f,
                "--memory-max with systemd scoping is only supported on Linux with a systemd user manager"
            ),
            Self::MissingSessionBus => write!(
                f,
                "--memory-max requires a systemd user manager with the session bus (DBUS_SESSION_BUS_ADDRESS is not set); no silent fallback is used"
            ),
            Self::MissingUserManager => write!(
                f,
                "--memory-max requires a systemd user manager ($XDG_RUNTIME_DIR/systemd/private); run without --memory-max or use an externally configured cgroup"
            ),
            Self::MissingMemoryController => write!(
                f,
                "--memory-max requires the delegated cgroup v2 memory controller; no silent fallback is used"
            ),
        }
    }
}

/// Probe inputs used to check the systemd-user requirements (injectable for
/// tests).
#[derive(Debug, Clone, Default)]
pub struct SystemdProbe {
    pub linux: bool,
    pub session_bus: Option<String>,
    pub user_manager_socket_exists: bool,
    pub memory_controller_delegated: bool,
}

impl SystemdProbe {
    /// Probe the current process environment.
    pub fn current() -> Self {
        let session_bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
        let socket = std::env::var_os("XDG_RUNTIME_DIR")
            .map(|dir| Path::new(&dir).join("systemd/private"))
            .map(|path| path.exists())
            .unwrap_or(false);
        // A user session with a cgroup v2 mount at /sys/fs/cgroup and a
        // writable user scope path is the practical delegated-controller
        // signal; missing files fall back to false.
        let memory_controller_delegated = Path::new("/sys/fs/cgroup/cgroup.controllers").exists()
            && std::fs::read_to_string("/sys/fs/cgroup/cgroup.controllers")
                .map(|text| text.split_whitespace().any(|name| name == "memory"))
                .unwrap_or(false);
        Self {
            linux: cfg!(target_os = "linux"),
            session_bus,
            user_manager_socket_exists: socket,
            memory_controller_delegated,
        }
    }

    /// Check the requirements; returns the first missing one.
    pub fn check(&self) -> Result<(), RefusalReason> {
        if !self.linux {
            return Err(RefusalReason::NotLinux);
        }
        if self.session_bus.as_deref().unwrap_or("").is_empty() {
            return Err(RefusalReason::MissingSessionBus);
        }
        if !self.user_manager_socket_exists {
            return Err(RefusalReason::MissingUserManager);
        }
        if !self.memory_controller_delegated {
            return Err(RefusalReason::MissingMemoryController);
        }
        Ok(())
    }
}

/// `MemoryHigh` is set below `MemoryMax` (90 %) so pressure mode engages
/// before the hard cap (§5.3).
pub fn memory_high_bytes(memory_max: u64) -> u64 {
    memory_max - memory_max / 10
}

/// Build the `systemd-run --user --scope` argument list that launches `exe`
/// with `args` inside a transient scope with the §5.3 limits. The caller
/// shell stays outside the unit (the command is spawned, never the shell).
pub fn build_systemd_run_args(
    exe: &Path,
    args: &[OsString],
    memory_max: u64,
    env: &[(String, String)],
) -> Vec<OsString> {
    // systemd-run --user --scope -p Property=Value ... -- EXE ARGS
    let mut out: Vec<OsString> = ["systemd-run", "--user", "--scope", "--quiet", "--collect"]
        .into_iter()
        .map(OsString::from)
        .collect();
    for property in [
        format!("MemoryHigh={}", memory_high_bytes(memory_max)),
        format!("MemoryMax={memory_max}"),
        "MemorySwapMax=0".to_string(),
        "TasksMax=256".to_string(),
        "OOMPolicy=kill".to_string(),
    ] {
        out.push(OsString::from("-p"));
        out.push(OsString::from(property));
    }
    for (key, value) in env {
        out.push(OsString::from("--setenv"));
        out.push(OsString::from(format!("{key}={value}")));
    }
    out.push(OsString::from("--"));
    out.push(exe.as_os_str().to_os_string());
    out.extend(args.iter().cloned());
    out
}

/// Collect the GUI/session environment variables from `lookup` (only those
/// that are set). Also mirrors them into the caller's env for the scope via
/// `--setenv`.
pub fn forwarded_env<F>(mut lookup: F) -> Vec<(String, String)>
where
    F: FnMut(&str) -> Option<String>,
{
    let mut out = Vec::new();
    for key in FORWARDED_ENV {
        if let Some(value) = lookup(key) {
            out.push((key.to_string(), value));
        }
    }
    out
}

/// Verify the effective cgroup files after launch (§5.3: verify, don't trust
/// the wrapper command line). Returns the parsed values or a mismatch error.
pub fn verify_cgroup_files(
    memory_high: &str,
    memory_max: &str,
    memory_swap_max: &str,
    pids_max: &str,
    expected_max: u64,
) -> Result<VerifiedCgroup, String> {
    let parse = |text: &str| -> Option<u64> { text.trim().parse::<u64>().ok() };
    let high = parse(memory_high).ok_or("memory.high is not numeric")?;
    let max = parse(memory_max).ok_or("memory.max is not numeric")?;
    let swap = parse(memory_swap_max).ok_or("memory.swap.max is not numeric")?;
    let pids = parse(pids_max).ok_or("pids.max is not numeric")?;
    if max != expected_max {
        return Err(format!("memory.max is {max}, expected {expected_max}"));
    }
    if high >= max {
        return Err(format!(
            "memory.high ({high}) must be below memory.max ({max})"
        ));
    }
    if swap != 0 {
        return Err(format!("memory.swap.max must be 0, got {swap}"));
    }
    if pids == 0 {
        return Err("pids.max must be positive".to_string());
    }
    Ok(VerifiedCgroup {
        memory_high: high,
        memory_max: max,
        memory_swap_max: swap,
        pids_max: pids,
    })
}

/// Verified cgroup v2 limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedCgroup {
    pub memory_high: u64,
    pub memory_max: u64,
    pub memory_swap_max: u64,
    pub pids_max: u64,
}

/// macOS sampled RSS watchdog (§5.3): polls physical RSS so over-budget runs
/// follow the configured policy. Explicitly labelled: polling permits
/// temporary overshoot and is **not** a strict kernel address-space bound
/// (virtual reservations, GPU memory and child processes are outside it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RssWatchdog {
    pub cap_bytes: u64,
    /// Poll interval is 100 ms in the app loop (recorded for documentation).
    pub poll_ms: u64,
}

impl RssWatchdog {
    /// New watchdog with the hard cap.
    pub fn new(cap_bytes: u64) -> Self {
        Self {
            cap_bytes,
            poll_ms: 100,
        }
    }

    /// Documentation label used in `--memory-report`/help.
    pub fn label() -> &'static str {
        "sampled physical-RSS watchdog (not an address-space bound; polling allows temporary overshoot; virtual reservations, GPU memory and child processes are outside it)"
    }

    /// Whether the sampled RSS has reached the cap.
    pub fn over_budget(&self, rss_bytes: u64) -> bool {
        rss_bytes >= self.cap_bytes
    }
}

/// Outcome of a `--memory-max` launch attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchPlan {
    /// systemd-run scope command to spawn (the caller shell stays outside).
    SystemdScope(Vec<OsString>),
    /// macOS watchdog launch (the app runs behind the sampled RSS watchdog).
    MacosWatchdog(RssWatchdog),
    /// Refused with a clear reason (exit 1; no silent fallback).
    Refused(String),
}

/// Plan a `--memory-max` launch for `exe` with `args`.
pub fn plan_memory_max_launch(
    memory_max: u64,
    exe: &Path,
    args: &[OsString],
    probe: &SystemdProbe,
    env: &[(String, String)],
) -> LaunchPlan {
    if cfg!(target_os = "macos") {
        return LaunchPlan::MacosWatchdog(RssWatchdog::new(memory_max));
    }
    match probe.check() {
        Ok(()) => LaunchPlan::SystemdScope(build_systemd_run_args(exe, args, memory_max, env)),
        Err(reason) => LaunchPlan::Refused(reason.to_string()),
    }
}
