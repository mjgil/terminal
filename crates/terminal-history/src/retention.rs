// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Retention pruning parameters (HIST-16..HIST-20). The pruning implementation
//! lives in the retention tasks; this module defines the shared chunk/config
//! constants.

/// Number of rows deleted per retention chunk before a checkpoint (HIST-15).
pub const RETENTION_CHUNK_ROWS: usize = 10_000;

/// Maximum time spent flushing queued entries at shutdown (HIST-15).
pub const SHUTDOWN_FLUSH_MS: u64 = 500;
