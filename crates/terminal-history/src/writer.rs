// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Bounded history writer queue, batching, shutdown flush and disk-full
//! handling (task 23; B5/B7/MEM-8 of `docs/spec-memory-budget.md`,
//! HIST-15/§10 of `docs/spec-history-index.md`).
//!
//! The queue is capped at `queue_max_bytes` (2 MiB) or `queue_max_entries`
//! (4096) entries. When it is full, the oldest **output** entries are dropped
//! first (commands are kept when possible) and counted in `dropped_output`/
//! `dropped_command`; the producer (`enqueue`) never blocks the PTY. The
//! writer thread drains in batches (`batch_entries` = 256 entries or
//! `flush_ms` = 250 ms) inside one transaction, and `shutdown_flush_ms` (500)
//! bounds the final flush. A disk-full/read-only SQLite error stops indexing
//! and reports one warning, dropping the remaining queued entries.
//!
//! The queue state is a plain `Mutex<QueueInner>` so the accounting is
//! deterministic and directly testable; the writer thread wraps it and owns
//! the `HistoryStore` connection.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::config::HistoryConfig;
use crate::error::HistoryError;
use crate::output::{write_entry, InsertOutcome, NewEntry};
use crate::store::HistoryStore;

/// Maximum queued bytes (B5).
pub const QUEUE_MAX_BYTES: usize = 2 * 1024 * 1024;
/// Maximum queued entries (B5).
pub const QUEUE_MAX_ENTRIES: usize = 4096;

/// One queued entry plus its serialized byte size for the B5 budget.
#[derive(Debug, Clone)]
pub struct QueuedEntry {
    pub entry: NewEntry,
    pub bytes: usize,
}

impl QueuedEntry {
    /// Account the entry text + fixed row overhead against the queue budget.
    pub fn new(entry: NewEntry) -> Self {
        let bytes = entry.text.len() + 128;
        Self { entry, bytes }
    }
}

/// Counters for the writer queue (MEM-8/B5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueCounters {
    pub enqueued: u64,
    pub written: u64,
    pub coalesced: u64,
    pub dropped_output: u64,
    pub dropped_command: u64,
    pub dropped_closed: u64,
    pub batches: u64,
    pub disk_full_warnings: u64,
}

struct QueueInner {
    entries: VecDeque<QueuedEntry>,
    bytes: usize,
    closed: bool,
    disk_full: bool,
}

/// Bounded history writer queue (producer side is lock+nudge only, so a
/// noisy PTY never blocks on the SQLite writer).
pub struct WriterQueue {
    inner: Mutex<QueueInner>,
    wake: Condvar,
    counters: Mutex<QueueCounters>,
    max_bytes: usize,
    max_entries: usize,
}

impl WriterQueue {
    /// Create a queue with the B5 caps.
    pub fn new(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            inner: Mutex::new(QueueInner {
                entries: VecDeque::new(),
                bytes: 0,
                closed: false,
                disk_full: false,
            }),
            wake: Condvar::new(),
            counters: Mutex::new(QueueCounters::default()),
            max_bytes,
            max_entries,
        }
    }

    /// Queue with the default B5 limits (2 MiB / 4096 entries).
    pub fn with_defaults() -> Self {
        Self::new(QUEUE_MAX_BYTES, QUEUE_MAX_ENTRIES)
    }

    /// Enqueue an entry without blocking: when full, drop the oldest output
    /// entries first (commands kept when possible) and count the drops.
    /// Returns true when the entry was queued, false when it was dropped or
    /// the queue is closed/disk-full.
    pub fn enqueue(&self, entry: NewEntry) -> bool {
        let queued = QueuedEntry::new(entry);
        let mut guard = self.inner.lock().expect("writer queue poisoned");
        if guard.closed || guard.disk_full {
            let mut counters = self.counters.lock().expect("counters poisoned");
            match queued.entry.kind {
                crate::EntryKind::Output => counters.dropped_output += 1,
                crate::EntryKind::Command => counters.dropped_command += 1,
            }
            return false;
        }
        while guard.entries.len() >= self.max_entries || guard.bytes + queued.bytes > self.max_bytes
        {
            match Self::drop_one_oldest(&mut guard) {
                Some(dropped) => {
                    let mut counters = self.counters.lock().expect("counters poisoned");
                    match dropped {
                        crate::EntryKind::Output => counters.dropped_output += 1,
                        crate::EntryKind::Command => counters.dropped_command += 1,
                    }
                }
                None => break,
            }
        }
        if guard.entries.len() >= self.max_entries || guard.bytes + queued.bytes > self.max_bytes {
            // The single entry alone exceeds the budget or nothing could be
            // dropped: refuse it rather than block the producer.
            let mut counters = self.counters.lock().expect("counters poisoned");
            match queued.entry.kind {
                crate::EntryKind::Output => counters.dropped_output += 1,
                crate::EntryKind::Command => counters.dropped_command += 1,
            }
            return false;
        }
        guard.bytes += queued.bytes;
        guard.entries.push_back(queued);
        drop(guard);
        let mut counters = self.counters.lock().expect("counters poisoned");
        counters.enqueued += 1;
        self.wake.notify_one();
        true
    }

    /// Drop one entry at the front: oldest output if any, else oldest entry.
    fn drop_one_oldest(inner: &mut QueueInner) -> Option<crate::EntryKind> {
        let output_index = inner
            .entries
            .iter()
            .position(|queued| queued.entry.kind == crate::EntryKind::Output);
        let index = output_index.or(if inner.entries.is_empty() {
            None
        } else {
            Some(0)
        })?;
        let dropped = inner.entries.remove(index)?;
        inner.bytes = inner.bytes.saturating_sub(dropped.bytes);
        Some(dropped.entry.kind)
    }

    /// Pop up to `limit` entries for one writer batch (blocks up to `timeout`
    /// for the first entry). Returns an empty vector on timeout/close.
    pub fn next_batch(&self, limit: usize, timeout: Duration) -> Vec<QueuedEntry> {
        let mut guard = self.inner.lock().expect("writer queue poisoned");
        if guard.entries.is_empty() && !guard.closed && !guard.disk_full {
            let (new_guard, _) = self
                .wake
                .wait_timeout(guard, timeout)
                .expect("writer queue poisoned");
            guard = new_guard;
        }
        let mut batch = Vec::new();
        if guard.disk_full {
            return batch;
        }
        while batch.len() < limit {
            let Some(queued) = guard.entries.pop_front() else {
                break;
            };
            guard.bytes = guard.bytes.saturating_sub(queued.bytes);
            batch.push(queued);
        }
        batch
    }

    /// Number of queued entries.
    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .expect("writer queue poisoned")
            .entries
            .len()
    }

    /// Whether the queue is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Queued bytes accounting.
    pub fn queued_bytes(&self) -> usize {
        self.inner.lock().expect("writer queue poisoned").bytes
    }

    /// Snapshot of the counters.
    pub fn counters(&self) -> QueueCounters {
        *self.counters.lock().expect("counters poisoned")
    }

    /// Record a disk-full episode: stop accepting entries and drop what is
    /// queued (one warning counted).
    pub fn note_disk_full(&self) {
        let mut guard = self.inner.lock().expect("writer queue poisoned");
        guard.disk_full = true;
        let dropped = guard.entries.len();
        guard.entries.clear();
        guard.bytes = 0;
        drop(guard);
        let mut counters = self.counters.lock().expect("counters poisoned");
        counters.disk_full_warnings += 1;
        counters.dropped_closed += dropped as u64;
        self.wake.notify_all();
    }

    /// Clear the disk-full state after the condition clears.
    pub fn clear_disk_full(&self) {
        self.inner.lock().expect("writer queue poisoned").disk_full = false;
    }

    /// Whether the queue is in the disk-full state.
    pub fn is_disk_full(&self) -> bool {
        self.inner.lock().expect("writer queue poisoned").disk_full
    }

    /// Close the queue: no more enqueues; the writer drains what is queued.
    pub fn close(&self) {
        self.inner.lock().expect("writer queue poisoned").closed = true;
        self.wake.notify_all();
    }

    /// Whether the queue has been closed for draining (`close()` was called).
    pub fn is_closed(&self) -> bool {
        self.inner.lock().expect("writer queue poisoned").closed
    }

    fn inner_counters(&self) -> &Mutex<QueueCounters> {
        &self.counters
    }
}

fn is_disk_full_error(error: &HistoryError) -> bool {
    match error {
        HistoryError::Sqlite { message } => {
            let lower = message.to_lowercase();
            lower.contains("disk is full")
                || lower.contains("database or disk is full")
                || lower.contains("readonly")
                || lower.contains("read-only")
        }
        HistoryError::Io { message } => {
            let lower = message.to_lowercase();
            lower.contains("no space left")
        }
        _ => false,
    }
}

/// Owned writer thread wrapping a bounded [`WriterQueue`] and the store's
/// SQLite connection.
pub struct HistoryWriter {
    queue: Arc<WriterQueue>,
    handle: Option<JoinHandle<()>>,
    batch: usize,
    flush: Duration,
    shutdown_flush: Duration,
}

impl HistoryWriter {
    /// Spawn the writer thread for `store`; returns the handle and a queue
    /// the app can enqueue into without blocking.
    pub fn spawn(store: HistoryStore) -> (Self, Arc<WriterQueue>) {
        let config = store.config().clone();
        let db_path = store.path().to_path_buf();
        let queue = Arc::new(WriterQueue::new(
            config.queue_max_bytes,
            config.queue_max_entries,
        ));
        let writer_queue = Arc::clone(&queue);
        let batch = config.batch_entries.max(1);
        let flush = Duration::from_millis(config.flush_ms.max(1));
        let handle = std::thread::Builder::new()
            .name("history-writer".to_string())
            .stack_size(512 * 1024)
            .spawn(move || run_writer(store, writer_queue, config, db_path))
            .expect("spawn history writer");
        let writer = Self {
            queue: Arc::clone(&queue),
            handle: Some(handle),
            batch,
            flush,
            shutdown_flush: Duration::from_millis(crate::retention::SHUTDOWN_FLUSH_MS),
        };
        (writer, queue)
    }

    /// The shared queue handle.
    pub fn queue(&self) -> &Arc<WriterQueue> {
        &self.queue
    }

    /// Batch size used by the writer thread.
    pub fn batch_size(&self) -> usize {
        self.batch
    }

    /// Flush interval used by the writer thread.
    pub fn flush_interval(&self) -> Duration {
        self.flush
    }

    /// Shutdown flush budget.
    pub fn shutdown_budget(&self) -> Duration {
        self.shutdown_flush
    }

    /// Close the queue and join the writer thread; returns true when the
    /// thread exited within the shutdown flush budget (`shutdown_flush_ms`).
    ///
    /// The budget is a *report*, never a reason to abandon the thread: the
    /// writer owns the SQLite connection and may still owe the final flush, so
    /// this always joins rather than detaching (detaching would silently drop
    /// queued history on exit).
    pub fn shutdown(mut self) -> bool {
        self.queue.close();
        let deadline = Instant::now() + self.shutdown_flush;
        let mut within_budget = true;
        let handle = self.handle.take();
        if let Some(handle) = handle {
            while !handle.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            if !handle.is_finished() {
                within_budget = false;
            }
            // Always join: the queued rows must be committed before we return.
            let _ = handle.join();
        }
        within_budget
    }
}

fn run_writer(
    store: HistoryStore,
    queue: Arc<WriterQueue>,
    config: HistoryConfig,
    db_path: std::path::PathBuf,
) {
    let mut last_by_pane: std::collections::HashMap<
        String,
        (i64, crate::EntryKind, [u8; 32], i64),
    > = std::collections::HashMap::new();
    loop {
        // On close, drain everything still queued in one transaction rather
        // than `batch_entries` at a time: the shutdown flush has a 500 ms
        // budget and every extra transaction is another commit to wait on.
        let closed = queue.is_closed();
        let limit = if closed {
            usize::MAX
        } else {
            config.batch_entries.max(1)
        };
        let batch = queue.next_batch(limit, Duration::from_millis(config.flush_ms.max(1)));
        if batch.is_empty() {
            // Nothing queued: exit when closed, otherwise wait again. The
            // closed check is unconditional -- after a disk-full episode the
            // queue was already dropped, so disk_full must not keep the writer
            // thread spinning past close.
            if closed {
                break;
            }
            continue;
        }
        let mut wrote = 0u64;
        let mut coalesced = 0u64;
        let mut disk_full = false;
        {
            let conn = store.connection();
            let _ = conn.execute_batch("BEGIN IMMEDIATE;");
            for queued in &batch {
                let last = last_by_pane.get(&queued.entry.pane_id).copied();
                match write_entry(conn, &config, &queued.entry, last) {
                    Ok((outcome, id, kind, hash, mono)) => {
                        match outcome {
                            InsertOutcome::Inserted(_) => wrote += 1,
                            InsertOutcome::Coalesced(..) => coalesced += 1,
                        }
                        last_by_pane.insert(queued.entry.pane_id.clone(), (id, kind, hash, mono));
                    }
                    Err(error) if is_disk_full_error(&error) => {
                        disk_full = true;
                        break;
                    }
                    Err(_) => {}
                }
            }
            let _ = conn.execute_batch("COMMIT;");
        }
        {
            let mut counters = queue.inner_counters().lock().expect("counters poisoned");
            counters.written += wrote;
            counters.coalesced += coalesced;
            counters.batches += 1;
        }
        // Periodic maintenance: keep the WAL bounded between batches and
        // release SQLite memory after checkpointing (B7/MEM-8, task 42).
        // Skipped for the shutdown drain: the WAL autocheckpoint (500 pages)
        // still bounds it, and the shutdown flush must stay inside its budget.
        if !closed {
            let _ = crate::maintenance::periodic_maintenance(
                store.connection(),
                &db_path,
                crate::maintenance::WAL_CHECKPOINT_THRESHOLD_BYTES,
            );
        }
        if disk_full {
            queue.note_disk_full();
        }
    }
}
