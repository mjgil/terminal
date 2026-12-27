// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Optional `--memory-max` launcher tests (task 40): size parsing, systemd
//! scope arguments, refusal reasons without silent fallback, env forwarding,
//! cgroup-file verification, macOS watchdog policy and non-address-space
//! label.

use std::ffi::OsString;
use std::path::Path;

use terminal::memory_max::{
    build_systemd_run_args, forwarded_env, memory_high_bytes, parse_memory_size,
    plan_memory_max_launch, verify_cgroup_files, LaunchPlan, RefusalReason, RssWatchdog,
    SystemdProbe, FORWARDED_ENV,
};

#[test]
fn parses_memory_sizes_with_suffixes() {
    assert_eq!(parse_memory_size("512M").unwrap(), 512 * 1024 * 1024);
    assert_eq!(parse_memory_size("512MiB").unwrap(), 512 * 1024 * 1024);
    assert_eq!(parse_memory_size("1G").unwrap(), 1024 * 1024 * 1024);
    assert_eq!(parse_memory_size("1024K").unwrap(), 1024 * 1024);
    assert_eq!(parse_memory_size("2048").unwrap(), 2048);
    for bad in ["", "0", "0M", "abc", "-5M", "5X", "99999999999999999999G"] {
        assert!(parse_memory_size(bad).is_err(), "should reject {bad:?}");
    }
}

#[test]
fn systemd_scope_args_carry_the_hard_cap_properties_and_forwarded_env() {
    let env = forwarded_env(|key| match key {
        "DISPLAY" => Some(":0".to_string()),
        "DBUS_SESSION_BUS_ADDRESS" => Some("unix:path=/run/user/1000/bus".to_string()),
        "AT_SPI_BUS_ADDRESS" => Some("unix:path=/run/atspi".to_string()),
        _ => None,
    });
    let max = 512 * 1024 * 1024;
    let args = build_systemd_run_args(
        Path::new("/usr/bin/terminal"),
        &[OsString::from("--check")],
        max,
        &env,
    );
    let strings: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().to_string())
        .collect();
    assert_eq!(strings[0], "systemd-run");
    assert!(strings.contains(&"--user".to_string()));
    assert!(strings.contains(&"--scope".to_string()));
    // MemoryHigh < MemoryMax, MemoryMax set, MemorySwapMax=0, TasksMax, OOMPolicy=kill.
    let high = memory_high_bytes(max);
    assert!(high < max);
    assert!(strings.contains(&format!("MemoryHigh={high}")));
    assert!(strings.contains(&format!("MemoryMax={max}")));
    assert!(strings.contains(&"MemorySwapMax=0".to_string()));
    assert!(strings.iter().any(|s| s.starts_with("TasksMax=")));
    assert!(strings.contains(&"OOMPolicy=kill".to_string()));
    // The command follows `--` and the caller shell is not part of the unit.
    let separator = strings.iter().position(|s| s == "--").unwrap();
    assert_eq!(strings[separator + 1], "/usr/bin/terminal");
    assert_eq!(strings[separator + 2], "--check");
    // GUI/session env forwarded explicitly.
    assert!(strings.contains(&"DISPLAY=:0".to_string()));
    assert!(strings.contains(&"DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus".to_string()));
    assert!(strings.contains(&"AT_SPI_BUS_ADDRESS=unix:path=/run/atspi".to_string()));
    for key in [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_CURRENT_DESKTOP",
    ] {
        assert!(FORWARDED_ENV.contains(&key), "must forward {key}");
    }
}

#[test]
fn missing_requirements_are_refused_with_clear_errors_and_no_fallback() {
    let exe = Path::new("/usr/bin/terminal");
    // Non-Linux (non-macOS build path): refused.
    let not_linux = SystemdProbe {
        linux: false,
        ..SystemdProbe::default()
    };
    assert_eq!(not_linux.check(), Err(RefusalReason::NotLinux));
    assert_eq!(not_linux.check(), Err(RefusalReason::NotLinux));
    // Missing session bus.
    let no_bus = SystemdProbe {
        linux: true,
        session_bus: None,
        user_manager_socket_exists: true,
        memory_controller_delegated: true,
    };
    assert_eq!(no_bus.check(), Err(RefusalReason::MissingSessionBus));
    // Missing user manager socket.
    let no_manager = SystemdProbe {
        linux: true,
        session_bus: Some("unix:path=/run/user/1000/bus".to_string()),
        user_manager_socket_exists: false,
        memory_controller_delegated: true,
    };
    assert_eq!(no_manager.check(), Err(RefusalReason::MissingUserManager));
    // Missing delegated memory controller.
    let no_controller = SystemdProbe {
        linux: true,
        session_bus: Some("unix:path=/run/user/1000/bus".to_string()),
        user_manager_socket_exists: true,
        memory_controller_delegated: false,
    };
    assert_eq!(
        no_controller.check(),
        Err(RefusalReason::MissingMemoryController)
    );
    for reason in [
        RefusalReason::NotLinux,
        RefusalReason::MissingSessionBus,
        RefusalReason::MissingUserManager,
        RefusalReason::MissingMemoryController,
    ] {
        let text = reason.to_string();
        assert!(text.contains("--memory-max"), "{text}");
    }
    // On Linux, a refused plan is a Refused outcome (never a silent
    // fallback to running unscoped).
    if cfg!(target_os = "linux") {
        let plan = plan_memory_max_launch(64 * 1024 * 1024, exe, &[], &no_bus, &[]);
        assert!(matches!(plan, LaunchPlan::Refused(message) if message.contains("--memory-max")));
    }
    // A fully available probe yields the systemd scope plan.
    let ok = SystemdProbe {
        linux: true,
        session_bus: Some("unix:path=/run/user/1000/bus".to_string()),
        user_manager_socket_exists: true,
        memory_controller_delegated: true,
    };
    if cfg!(target_os = "linux") {
        let plan = plan_memory_max_launch(64 * 1024 * 1024, exe, &[], &ok, &[]);
        match plan {
            LaunchPlan::SystemdScope(args) => {
                assert_eq!(args[0].to_string_lossy(), "systemd-run");
            }
            other => panic!("expected scope plan, got {other:?}"),
        }
    }
}

#[test]
fn cgroup_files_are_verified_against_the_requested_cap() {
    let max = 512 * 1024 * 1024;
    let high = memory_high_bytes(max);
    let verified =
        verify_cgroup_files(&high.to_string(), &max.to_string(), "0", "256", max).unwrap();
    assert_eq!(verified.memory_max, max);
    assert_eq!(verified.memory_high, high);
    assert_eq!(verified.memory_swap_max, 0);
    assert_eq!(verified.pids_max, 256);
    // Mismatched max is an error.
    assert!(verify_cgroup_files(&high.to_string(), "1", "0", "256", max).is_err());
    // high must be below max.
    assert!(verify_cgroup_files(&max.to_string(), &max.to_string(), "0", "256", max).is_err());
    // swap must be 0.
    assert!(verify_cgroup_files(&high.to_string(), &max.to_string(), "5", "256", max).is_err());
    // pids must be positive.
    assert!(verify_cgroup_files(&high.to_string(), &max.to_string(), "0", "0", max).is_err());
}

#[test]
fn macos_watchdog_is_sampled_and_labelled_not_an_address_space_bound() {
    let watchdog = RssWatchdog::new(128 * 1024 * 1024);
    assert_eq!(watchdog.poll_ms, 100);
    assert!(!watchdog.over_budget(127 * 1024 * 1024));
    assert!(watchdog.over_budget(128 * 1024 * 1024));
    assert!(watchdog.over_budget(200 * 1024 * 1024));
    let label = RssWatchdog::label();
    assert!(label.contains("sampled"), "{label}");
    assert!(label.contains("not an address-space bound"), "{label}");
    assert!(label.contains("overshoot"), "{label}");
    #[cfg(target_os = "macos")]
    {
        let plan = plan_memory_max_launch(
            128 * 1024 * 1024,
            Path::new("/usr/bin/terminal"),
            &[],
            &SystemdProbe::default(),
            &[],
        );
        assert!(matches!(plan, LaunchPlan::MacosWatchdog(_)));
    }
}
