// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Render scratch/atlas tests and a before/after allocation smoke (task 41):
//! reusable buffers, bounded glyph atlas, row-run grouping and allocation
//! growth across repeated frames.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui;
use terminal::cache::GLYPH_ATLAS_BUDGET_BYTES;
use terminal::pane_render::{paint_pane_with_scratch, CellMetrics};
use terminal::render_scratch::{row_runs, GlyphAtlas, GlyphEntry, RenderScratch};
use terminal_core::Terminal;

/// Counting allocator to measure allocations around a frame.
struct CountingAlloc;
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static ALLOC_BYTES: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        ALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        ALLOC_BYTES.fetch_add(new_size, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn render_scratch_reuses_buffers_and_clears_temporaries() {
    let mut scratch = RenderScratch::new();
    scratch.frame_begin();
    scratch.input_bytes.extend_from_slice(b"abc");
    scratch.drain_chunks.push((0, vec![1, 2, 3]));
    scratch.run_text.push_str("row run");
    scratch.search.push_str("query");
    scratch.status.push_str("status");
    scratch.rows.push(7);
    let capacity_after_first =
        scratch.input_bytes.capacity() + scratch.run_text.capacity() + scratch.search.capacity();
    scratch.frame_end();
    // Every per-frame temporary is cleared at frame end.
    assert!(scratch.input_bytes.is_empty());
    assert!(scratch.drain_chunks.is_empty());
    assert!(scratch.run_text.is_empty());
    assert!(scratch.search.is_empty());
    assert!(scratch.status.is_empty());
    assert!(scratch.rows.is_empty());
    // The capacity is retained for the next frame (reuse, no per-frame
    // growth).
    assert!(scratch.retained_capacity_bytes() >= capacity_after_first);
    scratch.frame_begin();
    scratch.frame_end();
    assert_eq!(scratch.frames, 2);
}

#[test]
fn glyph_atlas_is_bounded_and_refuses_oversized_entries() {
    assert_eq!(GLYPH_ATLAS_BUDGET_BYTES, 32 * 1024 * 1024);
    let mut atlas = GlyphAtlas::default();
    assert!(atlas.is_empty());
    let glyph = GlyphEntry {
        width: 8,
        height: 16,
        bytes: vec![1u8; 256],
    };
    assert!(atlas.insert(GlyphAtlas::key('a', 0), &glyph));
    assert!(atlas.get(&GlyphAtlas::key('a', 0)).is_some());
    assert_eq!(atlas.used_bytes(), 256);
    assert_eq!(atlas.len(), 1);
    // Oversized entry refused before clone.
    let mut tiny = GlyphAtlas::new(100);
    let big = GlyphEntry {
        width: 8,
        height: 16,
        bytes: vec![2u8; 200],
    };
    assert!(!tiny.insert("big".to_string(), &big));
    assert_eq!(tiny.refused, 1);
    assert!(tiny.is_empty());
    // Pressure shrink and clear zero the atlas counter.
    let mut atlas = GlyphAtlas::default();
    for index in 0..100u32 {
        let g = GlyphEntry {
            width: 8,
            height: 16,
            bytes: vec![0u8; 1024],
        };
        assert!(atlas.insert(
            GlyphAtlas::key(char::from(b'a' + (index % 26) as u8), index),
            &g
        ));
    }
    assert!(atlas.used_bytes() > 0);
    atlas.shrink_to_percent(50);
    assert!(atlas.used_bytes() <= GLYPH_ATLAS_BUDGET_BYTES / 100 * 50);
    atlas.clear();
    assert_eq!(atlas.used_bytes(), 0);
    assert!(atlas.is_empty());
}

#[test]
fn row_runs_group_same_style_cells_without_allocating_per_cell() {
    let mut runs = Vec::new();
    let keys = [1u32, 1, 1, 2, 2, 1];
    let count = row_runs(&keys, &mut runs);
    assert_eq!(count, 3);
    assert_eq!(runs[0].start_col, 0);
    assert_eq!(runs[0].len, 3);
    assert_eq!(runs[1].start_col, 3);
    assert_eq!(runs[1].len, 2);
    assert_eq!(runs[2].start_col, 5);
    assert_eq!(runs[2].len, 1);
    // Reusing the runs vector does not grow it across calls.
    let capacity = runs.capacity();
    for _ in 0..10 {
        row_runs(&keys, &mut runs);
    }
    assert_eq!(runs.capacity(), capacity);
}

#[test]
fn buffered_paint_with_reused_scratch_has_bounded_allocations_per_frame() {
    let metrics = CellMetrics::default();
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 500.0));
    let mut terminal = Terminal::new(24, 80);
    for index in 0..24 {
        terminal.feed(&format!(
            "row {index} some text with mixed colours \x1b[31mred\x1b[0m tail\r\n"
        ));
    }
    let ctx = egui::Context::default();
    let mut scratch = RenderScratch::new();
    // Warm-up frame (layouts/glyph cache inside egui are built once).
    let mut painted = 0usize;
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            scratch.frame_begin();
            painted = paint_pane_with_scratch(
                ui.painter(),
                rect,
                &terminal,
                metrics,
                true,
                None,
                &mut scratch,
            );
            scratch.frame_end();
        });
    });
    assert!(painted > 0);
    let mut per_frame = Vec::new();
    for _ in 0..5 {
        let before = ALLOC_COUNT.load(Ordering::Relaxed);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                scratch.frame_begin();
                painted = paint_pane_with_scratch(
                    ui.painter(),
                    rect,
                    &terminal,
                    metrics,
                    true,
                    None,
                    &mut scratch,
                );
                scratch.frame_end();
            });
        });
        per_frame.push(ALLOC_COUNT.load(Ordering::Relaxed) - before);
    }
    // Frames do not grow allocations unboundedly (no per-cell/per-frame leak
    // growth): the last frame is not more than the first plus a small slack.
    let first = per_frame[0];
    let last = *per_frame.last().unwrap();
    assert!(
        last <= first + 64,
        "allocations per frame grew: {per_frame:?}"
    );
    // The buffered path allocates far fewer times than one per painted glyph
    // (rows+runs instead of per-cell): painted glyphs exceed allocations.
    assert!(
        first < painted,
        "expected far fewer allocations ({first}) than painted glyphs ({painted})"
    );
    eprintln!(
        "render alloc smoke: painted={painted} allocs/frame={per_frame:?} bytes_total={}",
        ALLOC_BYTES.load(Ordering::Relaxed)
    );
}
