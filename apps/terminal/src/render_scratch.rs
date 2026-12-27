// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Reusable per-frame render buffers and the bounded glyph atlas cache
//! (task 41; MEM-5/B8 of `docs/spec-memory-budget.md`).
//!
//! `RenderScratch` owns reusable `Vec`/`String` temporaries for input bytes,
//! drain chunks, formatter output, search text and row runs so the frame loop
//! does not allocate per cell. `GlyphAtlas` is a byte-budgeted LRU (B8,
//! ≤ 32 MiB) whose entries are admitted through `ByteBudgetCache` (oversized
//! entries refused before cloning).

use std::collections::BTreeMap;

use crate::cache::{ByteBudgetCache, GLYPH_ATLAS_BUDGET_BYTES};

/// Reusable per-frame scratch buffers. Call `frame_begin` at the start of a
/// frame (clears lengths, keeps capacity), then reuse the buffers; `frame_end`
/// clears per-frame temporaries (MEM-5).
#[derive(Debug, Default)]
pub struct RenderScratch {
    /// Input bytes collected from egui events before the PTY write.
    pub input_bytes: Vec<u8>,
    /// Drain chunks for one frame (`pane_id`, bytes).
    pub drain_chunks: Vec<(usize, Vec<u8>)>,
    /// Reusable text run buffer for formatter/row runs.
    pub run_text: String,
    /// Reusable search/query buffer.
    pub search: String,
    /// Reusable header/status buffer.
    pub status: String,
    /// Reusable row/line index list.
    pub rows: Vec<usize>,
    /// Frames rendered since creation.
    pub frames: u64,
}

impl RenderScratch {
    /// New scratch with empty buffers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a frame: clear lengths but keep capacities.
    pub fn frame_begin(&mut self) {
        self.input_bytes.clear();
        self.drain_chunks.clear();
        self.run_text.clear();
        self.search.clear();
        self.status.clear();
        self.rows.clear();
        self.frames += 1;
    }

    /// End a frame: clear per-frame temporaries (MEM-5).
    pub fn frame_end(&mut self) {
        self.input_bytes.clear();
        self.drain_chunks.clear();
        self.run_text.clear();
        self.search.clear();
        self.status.clear();
        self.rows.clear();
    }

    /// Total capacity retained across the scratch buffers (diagnostic).
    pub fn retained_capacity_bytes(&self) -> usize {
        self.input_bytes.capacity()
            + self
                .drain_chunks
                .iter()
                .map(|(_, chunk)| chunk.capacity())
                .sum::<usize>()
            + self.drain_chunks.capacity() * std::mem::size_of::<(usize, Vec<u8>)>()
            + self.run_text.capacity()
            + self.search.capacity()
            + self.status.capacity()
            + self.rows.capacity() * std::mem::size_of::<usize>()
    }
}

/// One glyph atlas entry: a small opaque byte payload (RLE glyph mask or a
/// packed bitmap) with its byte size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphEntry {
    pub width: u16,
    pub height: u16,
    pub bytes: Vec<u8>,
}

/// Bounded glyph/image atlas cache (B8 ≤ 32 MiB) with LRU eviction and
/// admission refusal for oversized entries.
pub struct GlyphAtlas {
    cache: ByteBudgetCache<String>,
    /// Approximate per-entry overhead excluded from the payload bytes.
    pub refused: u64,
    pub evictions: u64,
}

impl Default for GlyphAtlas {
    fn default() -> Self {
        Self::new(GLYPH_ATLAS_BUDGET_BYTES)
    }
}

impl GlyphAtlas {
    /// New atlas with an explicit byte budget.
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            cache: ByteBudgetCache::new(budget_bytes),
            refused: 0,
            evictions: 0,
        }
    }

    /// Cache key for a character + style fingerprint.
    pub fn key(ch: char, style: u32) -> String {
        let mut key = String::with_capacity(6);
        key.push(ch);
        key.push('#');
        key.push_str(&style.to_string());
        key
    }

    /// Admit a glyph under `key`. Entries over the atlas budget are refused
    /// before the payload is cloned (B8/MEM-7 admission).
    pub fn insert(&mut self, key: String, entry: &GlyphEntry) -> bool {
        let bytes = entry.bytes.len();
        let before = self.cache.len();
        match self.cache.insert(key, bytes, &entry.bytes) {
            Ok(()) => {
                if self.cache.len() <= before && bytes > 0 {
                    self.evictions += 1;
                }
                true
            }
            Err(_) => {
                self.refused += 1;
                false
            }
        }
    }

    /// Look up a glyph payload (bumps LRU).
    pub fn get(&mut self, key: &str) -> Option<&[u8]> {
        self.cache.get(&key.to_string())
    }

    /// Used bytes.
    pub fn used_bytes(&self) -> usize {
        self.cache.used_bytes()
    }

    /// Number of cached glyphs.
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    /// Whether the atlas is empty.
    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    /// Shrink to `percent` % of the budget (pressure ladder: drop glyph cache
    /// to minimum).
    pub fn shrink_to_percent(&mut self, percent: usize) -> usize {
        self.cache.shrink_to_percent(percent)
    }

    /// Drop every cached glyph (Critical pressure: free all caches).
    pub fn clear(&mut self) {
        self.cache.clear();
    }
}

/// A row run: contiguous same-style cells in a row, rendered with one
/// layout/paint call rather than one per cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowRun {
    pub start_col: usize,
    pub len: usize,
    pub key: u32,
}

/// Group the style keys of one row into runs, writing into `runs` (reused
/// buffer; cleared first). Returns the number of runs.
pub fn row_runs(keys: &[u32], runs: &mut Vec<RowRun>) -> usize {
    runs.clear();
    let mut start = 0usize;
    while start < keys.len() {
        let key = keys[start];
        let mut end = start + 1;
        while end < keys.len() && keys[end] == key {
            end += 1;
        }
        runs.push(RowRun {
            start_col: start,
            len: end - start,
            key,
        });
        start = end;
    }
    runs.len()
}

/// Reusable row-run scratch keyed by row index (diagnostic helper).
#[derive(Debug, Default)]
pub struct RowRunCache {
    pub keys: Vec<u32>,
    pub runs: BTreeMap<usize, Vec<RowRun>>,
}
