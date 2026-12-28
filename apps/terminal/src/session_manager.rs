// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Bounded per-pane PTY queues and the multi-pane session manager
//! (task 8, B4/MEM-2/MEM-3/MEM-4 in `docs/spec-memory-budget.md`).
//!
//! Each pane owns a [`PaneQueue`] capped at [`QUEUE_MAX_BYTES`] (256 KiB) with
//! blocking reader backpressure and a per-frame drain cap of
//! [`FRAME_DRAIN_BYTES`] (64 KiB). The [`SessionManager`] round-robins drain
//! across panes so one noisy pane cannot starve another, requests small
//! reader thread stacks ([`READER_STACK_BYTES`], 512 KiB) and accounts for
//! every reader thread; closing a pane signals the reader, joins it and
//! releases the queue.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use portable_pty::{native_pty_system, CommandBuilder, PtySize};

use crate::session::Session;

/// Hard per-pane queued-bytes cap (B4).
pub const QUEUE_MAX_BYTES: usize = 256 * 1024;
/// Maximum bytes drained per pane per frame (B4).
pub const FRAME_DRAIN_BYTES: usize = 64 * 1024;
/// Requested reader thread stack size (B9: ≤ 512 KiB).
pub const READER_STACK_BYTES: usize = 512 * 1024;
/// Reader chunk size for `read` calls.
const READER_CHUNK: usize = 8 * 1024;

fn to_io(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

/// Default start directory for a freshly spawned shell: `$HOME`, falling
/// back to the invoking process's cwd only when `$HOME` is unavailable.
/// New panes and new tabs both start here so a window launched from Finder,
/// a launcher, or a deep project directory opens at the user's home.
pub fn default_start_dir(
    home: Option<std::ffi::OsString>,
    current: Option<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    home.filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .or(current)
}

/// Bounded byte queue between one PTY reader thread and the UI thread.
pub struct PaneQueue {
    inner: Mutex<QueueInner>,
    space: Condvar,
    data: Condvar,
    closed: AtomicBool,
}

struct QueueInner {
    chunks: VecDeque<Vec<u8>>,
    bytes: usize,
    high_water: usize,
    dropped_bytes: u64,
}

impl Default for PaneQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl PaneQueue {
    /// Create an empty bounded queue.
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(QueueInner {
                chunks: VecDeque::new(),
                bytes: 0,
                high_water: 0,
                dropped_bytes: 0,
            }),
            space: Condvar::new(),
            data: Condvar::new(),
            closed: AtomicBool::new(false),
        }
    }

    /// Push bytes from the reader thread, blocking while the queue is full
    /// (PTY backpressure: the reader pauses and the kernel pipe fills).
    /// Returns `false` when the queue was closed.
    pub fn push_blocking(&self, data: Vec<u8>) -> bool {
        if data.is_empty() {
            return !self.closed.load(Ordering::Acquire);
        }
        let mut guard = self.inner.lock().expect("pane queue poisoned");
        while !self.closed.load(Ordering::Acquire)
            && guard.bytes > 0
            && guard.bytes + data.len() > QUEUE_MAX_BYTES
        {
            guard = self.space.wait(guard).expect("pane queue poisoned");
        }
        if self.closed.load(Ordering::Acquire) {
            return false;
        }
        guard.bytes += data.len();
        guard.high_water = guard.high_water.max(guard.bytes);
        guard.chunks.push_back(data);
        drop(guard);
        self.data.notify_one();
        true
    }

    /// Try to push without blocking (tests / non-blocking producers).
    pub fn try_push(&self, data: Vec<u8>) -> bool {
        let mut guard = self.inner.lock().expect("pane queue poisoned");
        if self.closed.load(Ordering::Acquire)
            || (guard.bytes > 0 && guard.bytes + data.len() > QUEUE_MAX_BYTES)
        {
            guard.dropped_bytes = guard.dropped_bytes.saturating_add(data.len() as u64);
            return false;
        }
        guard.bytes += data.len();
        guard.high_water = guard.high_water.max(guard.bytes);
        guard.chunks.push_back(data);
        drop(guard);
        self.data.notify_one();
        true
    }

    /// Drain up to `max_bytes` into `out`; returns bytes moved. With `max_bytes
    /// == 0` drains everything currently queued.
    pub fn drain(&self, max_bytes: usize, out: &mut Vec<u8>) -> usize {
        let mut guard = self.inner.lock().expect("pane queue poisoned");
        let limit = if max_bytes == 0 {
            usize::MAX
        } else {
            max_bytes
        };
        let mut taken = 0usize;
        while taken < limit {
            let Some(front) = guard.chunks.front_mut() else {
                break;
            };
            let room = limit - taken;
            if front.len() <= room {
                let chunk = guard.chunks.pop_front().expect("front exists");
                taken += chunk.len();
                out.extend_from_slice(&chunk);
            } else {
                out.extend_from_slice(&front[..room]);
                front.drain(..room);
                taken += room;
            }
        }
        guard.bytes = guard.bytes.saturating_sub(taken);
        if taken > 0 {
            self.space.notify_all();
        }
        taken
    }

    /// Number of queued bytes.
    pub fn queued_bytes(&self) -> usize {
        self.inner.lock().expect("pane queue poisoned").bytes
    }

    /// Highest queued-byte watermark observed.
    pub fn high_water(&self) -> usize {
        self.inner.lock().expect("pane queue poisoned").high_water
    }

    /// Bytes refused by `try_push` while full.
    pub fn dropped_bytes(&self) -> u64 {
        self.inner
            .lock()
            .expect("pane queue poisoned")
            .dropped_bytes
    }

    /// Close the queue: wakes blocked readers and drainers.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        let _guard = self.inner.lock().expect("pane queue poisoned");
        self.space.notify_all();
        self.data.notify_all();
    }
}

/// Shared reader thread accounting (B9).
#[derive(Debug, Default)]
pub struct ThreadAccounting {
    live_readers: AtomicU64,
    live_reader_stack_bytes: AtomicU64,
    spawned_readers: AtomicU64,
}

impl ThreadAccounting {
    /// Currently live reader threads.
    pub fn live_readers(&self) -> u64 {
        self.live_readers.load(Ordering::Relaxed)
    }

    /// Bytes reserved for live reader stacks.
    pub fn live_reader_stack_bytes(&self) -> u64 {
        self.live_reader_stack_bytes.load(Ordering::Relaxed)
    }

    /// Total reader threads spawned since start (successful joins should
    /// bring `live_readers` back down).
    pub fn spawned_readers(&self) -> u64 {
        self.spawned_readers.load(Ordering::Relaxed)
    }
}

/// One pane: PTY session, bounded queue and its reader thread.
pub struct PaneSession {
    pub id: usize,
    session: Session,
    queue: Arc<PaneQueue>,
    reader: Option<JoinHandle<()>>,
}

impl PaneSession {
    fn spawn(
        id: usize,
        rows: u16,
        cols: u16,
        queue: Arc<PaneQueue>,
        accounting: Arc<ThreadAccounting>,
    ) -> io::Result<Self> {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(to_io)?;
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
        let mut command = CommandBuilder::new(shell);
        command.env("TERM", "xterm-256color");
        if let Some(cwd) = default_start_dir(std::env::var_os("HOME"), std::env::current_dir().ok())
        {
            command.cwd(cwd);
        }
        let child = pair.slave.spawn_command(command).map_err(to_io)?;
        drop(pair.slave);
        let master = pair.master;
        let mut reader = master.try_clone_reader().map_err(to_io)?;
        let writer = master.take_writer().map_err(to_io)?;
        let session = Session::from_parts(master, writer, child);

        let reader_queue = Arc::clone(&queue);
        let reader_accounting = Arc::clone(&accounting);
        reader_accounting
            .live_readers
            .fetch_add(1, Ordering::Relaxed);
        reader_accounting
            .live_reader_stack_bytes
            .fetch_add(READER_STACK_BYTES as u64, Ordering::Relaxed);
        reader_accounting
            .spawned_readers
            .fetch_add(1, Ordering::Relaxed);
        let handle = std::thread::Builder::new()
            .name(format!("pty-reader-{id}"))
            .stack_size(READER_STACK_BYTES)
            .spawn(move || {
                let mut buffer = [0u8; READER_CHUNK];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(n) => {
                            if !reader_queue.push_blocking(buffer[..n].to_vec()) {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                reader_accounting
                    .live_readers
                    .fetch_sub(1, Ordering::Relaxed);
                reader_accounting
                    .live_reader_stack_bytes
                    .fetch_sub(READER_STACK_BYTES as u64, Ordering::Relaxed);
            })
            .map_err(to_io)?;

        Ok(Self {
            id,
            session,
            queue,
            reader: Some(handle),
        })
    }

    /// Write bytes to the PTY.
    pub fn write(&mut self, bytes: &[u8]) {
        self.session.write(bytes);
    }

    /// Resize the PTY.
    pub fn resize(&mut self, rows: u16, cols: u16) {
        self.session.resize(rows, cols);
    }

    /// Queued bytes awaiting drain.
    pub fn queued_bytes(&self) -> usize {
        self.queue.queued_bytes()
    }

    /// Drain at most `max_bytes` of output into `out` (0 = unlimited).
    pub fn drain(&self, max_bytes: usize, out: &mut Vec<u8>) -> usize {
        self.queue.drain(max_bytes, out)
    }

    /// Close the queue and join the reader thread, then drop the PTY.
    pub fn close(mut self) {
        self.queue.close();
        self.session.terminate();
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for PaneSession {
    fn drop(&mut self) {
        self.queue.close();
        self.session.terminate();
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
    }
}

/// Multi-pane session manager: round-robin bounded drain across panes.
pub struct SessionManager {
    panes: Vec<PaneSession>,
    next_id: usize,
    round_robin: usize,
    accounting: Arc<ThreadAccounting>,
    frame_drain_cap: usize,
}

impl Default for SessionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionManager {
    /// New empty manager with default caps.
    pub fn new() -> Self {
        Self {
            panes: Vec::new(),
            next_id: 0,
            round_robin: 0,
            accounting: Arc::new(ThreadAccounting::default()),
            frame_drain_cap: FRAME_DRAIN_BYTES,
        }
    }

    /// Spawn a new pane on a fresh PTY with a 512 KiB stack reader thread.
    pub fn spawn_pane(&mut self, rows: u16, cols: u16) -> io::Result<usize> {
        let id = self.next_id;
        self.next_id += 1;
        let queue = Arc::new(PaneQueue::new());
        let pane = PaneSession::spawn(
            id,
            rows,
            cols,
            Arc::clone(&queue),
            Arc::clone(&self.accounting),
        )?;
        self.panes.push(pane);
        Ok(id)
    }

    /// Number of live panes.
    pub fn len(&self) -> usize {
        self.panes.len()
    }

    /// Whether there are no panes.
    pub fn is_empty(&self) -> bool {
        self.panes.is_empty()
    }

    /// Thread accounting counters.
    pub fn thread_accounting(&self) -> &ThreadAccounting {
        &self.accounting
    }

    /// Per-frame per-pane drain cap currently configured.
    pub fn frame_drain_cap(&self) -> usize {
        self.frame_drain_cap
    }

    /// Access a pane by index (spawn order).
    pub fn pane_mut(&mut self, index: usize) -> Option<&mut PaneSession> {
        self.panes.get_mut(index)
    }

    /// Drain output from every pane round-robin, capped at
    /// `frame_drain_cap` bytes per pane per frame. Returns `(pane_id, bytes)`
    /// pairs that produced data, in processing order.
    pub fn drain_frame(&mut self, out: &mut Vec<(usize, Vec<u8>)>) -> Vec<(usize, usize)> {
        let mut report = Vec::new();
        let count = self.panes.len();
        if count == 0 {
            return report;
        }
        let start = self.round_robin % count;
        for step in 0..count {
            let index = (start + step) % count;
            let mut buffer = Vec::new();
            let taken = self.panes[index].drain(self.frame_drain_cap, &mut buffer);
            if taken > 0 {
                let id = self.panes[index].id;
                report.push((id, taken));
                out.push((id, buffer));
            }
        }
        self.round_robin = (start + 1) % count;
        report
    }

    /// Close and join one pane, removing it from the manager.
    pub fn close_pane(&mut self, index: usize) -> bool {
        if index >= self.panes.len() {
            return false;
        }
        let pane = self.panes.remove(index);
        pane.close();
        if self.panes.is_empty() {
            self.round_robin = 0;
        }
        true
    }

    /// Close every pane (joins all reader threads).
    pub fn close_all(&mut self) {
        for pane in self.panes.drain(..) {
            pane.close();
        }
        self.round_robin = 0;
    }
}

impl Drop for SessionManager {
    fn drop(&mut self) {
        self.close_all();
    }
}
