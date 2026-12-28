// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Bounded session manager tests (task 8): queue caps and backpressure,
//! per-frame drain cap, round-robin drain across panes, no starvation of an
//! echo pane while another floods, resize propagation, 100 open/close cycles
//! without leaking reader threads and thread-stack accounting.
//!
//! These spawn real PTYs with `/bin/sh`; they are skipped when `/bin/sh` is
//! unavailable.

use std::io::Write;
use std::time::{Duration, Instant};

use terminal::session_manager::{
    PaneQueue, SessionManager, FRAME_DRAIN_BYTES, QUEUE_MAX_BYTES, READER_STACK_BYTES,
};

fn shell_available() -> bool {
    std::path::Path::new("/bin/sh").exists()
}

#[test]
fn pane_queue_caps_queued_bytes_and_reports_watermark() {
    let queue = PaneQueue::new();
    let chunk = vec![b'x'; 16 * 1024];
    // Fill up to the cap; try_push refuses past it.
    let mut accepted = 0usize;
    while queue.try_push(chunk.clone()) {
        accepted += 1;
    }
    assert!(accepted > 0);
    assert!(queue.queued_bytes() <= QUEUE_MAX_BYTES);
    assert!(queue.high_water() <= QUEUE_MAX_BYTES);
    assert!(queue.dropped_bytes() >= chunk.len() as u64);
}

#[test]
fn pane_queue_drain_respects_the_per_frame_cap() {
    let queue = PaneQueue::new();
    for _ in 0..8 {
        assert!(queue.try_push(vec![b'a'; 16 * 1024]));
    }
    let total = queue.queued_bytes();
    let mut out = Vec::new();
    // Per-frame drain is capped at 64 KiB.
    let first = queue.drain(FRAME_DRAIN_BYTES, &mut out);
    assert_eq!(first, FRAME_DRAIN_BYTES.min(total));
    assert_eq!(out.len(), first);
    let mut rest = Vec::new();
    while queue.queued_bytes() > 0 {
        queue.drain(FRAME_DRAIN_BYTES, &mut rest);
    }
    assert_eq!(first + rest.len(), total);
}

#[test]
fn pane_queue_close_wakes_blocked_reader() {
    let queue = std::sync::Arc::new(PaneQueue::new());
    let producer_queue = std::sync::Arc::clone(&queue);
    let handle = std::thread::spawn(move || {
        let chunk = vec![b'z'; 32 * 1024];
        while producer_queue.push_blocking(chunk.clone()) {}
    });
    // Wait until full, then close; the blocked push must return false.
    let deadline = Instant::now() + Duration::from_secs(5);
    while queue.queued_bytes() == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(50));
    queue.close();
    let _ = handle.join();
    assert!(queue.queued_bytes() <= QUEUE_MAX_BYTES);
}

#[test]
fn default_start_dir_prefers_home_over_the_invoking_cwd() {
    use std::ffi::OsString;
    use std::path::PathBuf;
    use terminal::session_manager::default_start_dir;
    let home = OsString::from("/home/u");
    let cwd = PathBuf::from("/work/dir");
    assert_eq!(
        default_start_dir(Some(home.clone()), Some(cwd.clone())),
        Some(PathBuf::from("/home/u"))
    );
    assert_eq!(default_start_dir(None, Some(cwd.clone())), Some(cwd));
    assert_eq!(default_start_dir(None, None), None);
}

#[test]
fn pane_shell_starts_in_home_not_the_invoking_cwd() {
    if !shell_available() {
        return;
    }
    let home = std::env::var("HOME").expect("HOME set");
    // Run from a cwd that is provably not $HOME so the old
    // `current_dir()` behaviour would fail this test.
    let scratch = std::env::temp_dir().join(format!("terminal-start-dir-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("scratch dir");
    let previous = std::env::current_dir().expect("cwd");
    std::env::set_current_dir(&scratch).expect("chdir scratch");
    let mut manager = SessionManager::new();
    manager.spawn_pane(24, 80).expect("spawn pane");
    manager.pane_mut(0).unwrap().write(b"echo PWD_IS:$PWD\n");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen = String::new();
    while Instant::now() < deadline {
        let mut chunks = Vec::new();
        manager.drain_frame(&mut chunks);
        for (_id, data) in chunks {
            seen.push_str(&String::from_utf8_lossy(&data));
        }
        if seen.contains(&format!("PWD_IS:{home}")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::env::set_current_dir(&previous);
    let _ = std::fs::remove_dir_all(&scratch);
    assert!(
        seen.contains(&format!("PWD_IS:{home}")),
        "pane shell did not start in $HOME: {seen}"
    );
    manager.close_all();
}

#[test]
fn session_manager_spawns_pane_with_bounded_reader_and_accounts_stack() {
    if !shell_available() {
        return;
    }
    let mut manager = SessionManager::new();
    let id = manager.spawn_pane(24, 80).expect("spawn pane");
    assert_eq!(id, 0);
    assert_eq!(manager.len(), 1);
    assert_eq!(manager.thread_accounting().live_readers(), 1);
    assert_eq!(
        manager.thread_accounting().live_reader_stack_bytes(),
        READER_STACK_BYTES as u64
    );
    assert_eq!(manager.frame_drain_cap(), FRAME_DRAIN_BYTES);
    manager.close_all();
    assert_eq!(manager.thread_accounting().live_readers(), 0);
    assert_eq!(manager.thread_accounting().live_reader_stack_bytes(), 0);
}

#[test]
fn flood_in_one_pane_does_not_starve_round_robin_drain() {
    if !shell_available() {
        return;
    }
    let mut manager = SessionManager::new();
    let flood = manager.spawn_pane(24, 80).expect("spawn flood pane");
    let echo = manager.spawn_pane(24, 80).expect("spawn echo pane");
    // Flood pane: `yes` produces output continuously.
    manager.pane_mut(0).unwrap().write(b"yes\n");
    // Echo pane: shell reads a line and echoes a marker.
    manager
        .pane_mut(1)
        .unwrap()
        .write(b"read line; echo MARKER:$line\n");
    std::thread::sleep(Duration::from_millis(300));
    if let Some(pane) = manager.pane_mut(1) {
        pane.write(b"hello\n");
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut echo_seen = false;
    let mut report = Vec::new();
    while Instant::now() < deadline && !echo_seen {
        let mut chunks = Vec::new();
        report = manager.drain_frame(&mut chunks);
        for (id, data) in &chunks {
            if *id == echo && String::from_utf8_lossy(data).contains("MARKER:hello") {
                echo_seen = true;
            }
            if *id == flood {
                assert!(data.len() <= FRAME_DRAIN_BYTES);
            }
        }
    }
    assert!(
        echo_seen,
        "echo pane did not respond while flood pane was noisy"
    );
    assert!(!report.is_empty());
    manager.close_all();
}

#[test]
fn every_pane_is_drained_at_most_the_per_frame_cap() {
    if !shell_available() {
        return;
    }
    let mut manager = SessionManager::new();
    manager.spawn_pane(24, 80).expect("pane 0");
    manager.spawn_pane(24, 80).expect("pane 1");
    manager.pane_mut(0).unwrap().write(b"yes\n");
    manager.pane_mut(1).unwrap().write(b"yes\n");
    std::thread::sleep(Duration::from_millis(300));
    let mut chunks = Vec::new();
    manager.drain_frame(&mut chunks);
    for (_id, data) in &chunks {
        assert!(
            data.len() <= FRAME_DRAIN_BYTES,
            "per-pane frame drain exceeded cap: {}",
            data.len()
        );
    }
    manager.close_all();
}

#[test]
fn pty_resize_is_propagated_to_the_child() {
    if !shell_available() {
        return;
    }
    let mut manager = SessionManager::new();
    manager.spawn_pane(24, 80).expect("spawn pane");
    manager.pane_mut(0).unwrap().write(b"stty size\n");
    std::thread::sleep(Duration::from_millis(200));
    let mut chunks = Vec::new();
    manager.drain_frame(&mut chunks);
    manager.pane_mut(0).unwrap().resize(40, 120);
    // Clear whatever was queued, then ask again after resize.
    let mut chunks2 = Vec::new();
    manager.drain_frame(&mut chunks2);
    manager.pane_mut(0).unwrap().write(b"stty size\n");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen = false;
    while Instant::now() < deadline && !seen {
        let mut chunks = Vec::new();
        manager.drain_frame(&mut chunks);
        for (_id, data) in chunks {
            if String::from_utf8_lossy(&data).contains("40 120") {
                seen = true;
            }
        }
    }
    assert!(seen, "resized PTY did not report 40 120");
    manager.close_all();
}

#[test]
fn hundred_open_close_cycles_leave_no_reader_threads() {
    if !shell_available() {
        return;
    }
    let mut manager = SessionManager::new();
    for _ in 0..100 {
        let _ = manager.spawn_pane(24, 80).expect("spawn pane");
        assert_eq!(manager.thread_accounting().live_readers(), 1);
        assert!(manager.close_pane(0));
        assert_eq!(manager.thread_accounting().live_readers(), 0);
        assert_eq!(manager.thread_accounting().live_reader_stack_bytes(), 0);
    }
    assert_eq!(manager.thread_accounting().spawned_readers(), 100);
    assert!(manager.is_empty());
}

#[test]
fn child_process_is_terminated_on_close() {
    if !shell_available() {
        return;
    }
    let mut manager = SessionManager::new();
    manager.spawn_pane(24, 80).expect("spawn pane");
    assert_eq!(manager.len(), 1);
    assert!(manager.close_pane(0));
    assert!(manager.is_empty());
    // Dropping the manager with an open pane must also join cleanly.
    let mut manager = SessionManager::new();
    manager.spawn_pane(24, 80).expect("spawn pane");
    drop(manager);
    let _ = std::io::stdout().flush();
}
