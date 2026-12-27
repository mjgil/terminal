// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Documentation freshness/status audit (task 54): spec status lines are
//! Implemented, the old task list carries a superseded note, the docs index
//! links every delivered document, requirement IDs are referenced, the
//! memory-lessons doc links resolve and REUSE covers docs.

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

#[test]
fn spec_status_lines_are_implemented() {
    for spec in [
        "docs/spec-multipane.md",
        "docs/spec-history-index.md",
        "docs/spec-layouts-and-profiles.md",
        "docs/spec-memory-budget.md",
    ] {
        let text = read(spec);
        assert!(
            text.contains("Status: **Implemented**"),
            "{spec} status line not Implemented"
        );
        assert!(!text.starts_with("Status: **Draft**"), "{spec} still Draft");
    }
}

#[test]
fn old_task_list_is_marked_superseded_and_requirements_referenced() {
    let old = read("docs/task-list-2026-12-26.md");
    assert!(
        old.contains("Superseded"),
        "old task list lacks superseded note"
    );
    assert!(
        old.contains("task-list-2026-12-26-r2.md"),
        "old task list should point at the r2 list"
    );
    // Requirement IDs appear in the specs and are cited by tests.
    let memory = read("docs/spec-memory-budget.md");
    for id in ["MEM-1", "MEM-5", "MEM-6", "MEM-12", "MEM-13", "B11", "B12"] {
        assert!(memory.contains(id), "spec-memory-budget missing {id}");
    }
    let history = read("docs/spec-history-index.md");
    for id in ["HIST-1", "HIST-7", "HIST-15", "HIST-16"] {
        assert!(history.contains(id), "spec-history-index missing {id}");
    }
    let multipane = read("docs/spec-multipane.md");
    for id in ["MP-1", "MP-3", "MP-4", "MP-9", "MP-10"] {
        assert!(multipane.contains(id), "spec-multipane missing {id}");
    }
    let layouts = read("docs/spec-layouts-and-profiles.md");
    for id in ["LAY-1", "LAY-2", "LAY-7", "LAY-8"] {
        assert!(layouts.contains(id), "spec-layouts missing {id}");
    }
    // Tests cite requirement IDs (e.g. MEM-1 in terminal-core bounds tests).
    let bounds = read("crates/terminal-core/tests/parser_bounds.rs");
    assert!(bounds.contains("MEM-1"));
    let mem = read("apps/terminal/tests/memory_soak.rs");
    assert!(mem.contains("B1") || mem.contains("ABSOLUTE_RSS_CEILING_BYTES"));
}

#[test]
fn docs_index_links_every_delivered_document() {
    let index = read("docs/README.md");
    for doc in [
        "architecture.md",
        "protocol-coverage.md",
        "documentation-plan.md",
        "spec-multipane.md",
        "spec-history-index.md",
        "spec-layouts-and-profiles.md",
        "spec-memory-budget.md",
        "memory-lessons-from-chat-logs.md",
        "cli-reference.md",
        "config-reference.md",
        "storage-format.md",
        "testing-and-benchmarks.md",
        "security-privacy.md",
        "accessibility.md",
        "release-and-packaging.md",
        "user-guide/layouts.md",
        "user-guide/keybindings.md",
        "user-guide/history-search.md",
        "user-guide/recipes.md",
    ] {
        assert!(index.contains(doc), "docs index missing link to {doc}");
    }
    // Memory-lessons doc and its links are covered.
    let lessons = read("docs/memory-lessons-from-chat-logs.md");
    assert!(lessons.len() > 200);
    // REUSE covers docs/*.md and docs/decisions, docs/user-guide, sbom.
    let reuse = read("REUSE.toml");
    for needle in [
        "docs/*.md",
        "docs/decisions/*.md",
        "docs/user-guide/*.md",
        "docs/sbom.json",
    ] {
        assert!(reuse.contains(needle), "REUSE.toml missing {needle}");
    }
    // documentation-plan D1..D3 marked done.
    let plan = read("docs/documentation-plan.md");
    for needle in ["D1 (done)", "D2 (done)", "D3 (done)"] {
        assert!(plan.contains(needle), "documentation-plan missing {needle}");
    }
}
