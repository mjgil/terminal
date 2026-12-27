// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! ADR documentation checks (task 52): all three ADRs exist, are Accepted,
//! carry the required sections, requirement IDs and test references, and are
//! linked from the architecture doc.

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

#[test]
fn all_adrs_exist_accepted_and_link_from_architecture() {
    let architecture = read("docs/architecture.md");
    let adrs = [
        (
            "docs/decisions/ADR-0001-pane-tree-model.md",
            &["MP-1", "MP-3", "MP-4", "MP-5"][..],
        ),
        (
            "docs/decisions/ADR-0002-history-storage.md",
            &["HIST-1", "HIST-7", "HIST-15", "HIST-16"][..],
        ),
        (
            "docs/decisions/ADR-0003-memory-pressure-policy.md",
            &["MEM-1", "MEM-5", "MEM-12", "MEM-13", "B11", "B12"][..],
        ),
    ];
    for (path, reqs) in adrs {
        let text = read(path);
        assert!(
            text.contains("Status: **Accepted**"),
            "{path} must be Accepted"
        );
        assert!(text.contains("## Context"), "{path} missing Context");
        assert!(text.contains("## Decision"), "{path} missing Decision");
        assert!(
            text.contains("## Consequences"),
            "{path} missing Consequences"
        );
        assert!(
            text.contains("## Alternatives considered"),
            "{path} missing Alternatives"
        );
        assert!(text.contains("Review sign-off"), "{path} missing sign-off");
        for req in reqs {
            assert!(text.contains(req), "{path} missing requirement id {req}");
        }
        assert!(text.contains("tests/"), "{path} missing test references");
        let route = path.trim_start_matches("docs/");
        assert!(
            architecture.contains(&format!("({route})")),
            "docs/architecture.md does not link {path}"
        );
    }
    let history = read("docs/spec-history-index.md");
    assert!(history.contains("ADR-0002-history-storage.md"));
    let memory = read("docs/spec-memory-budget.md");
    assert!(memory.contains("ADR-0003-memory-pressure-policy.md"));
    let multipane = read("docs/spec-multipane.md");
    assert!(multipane.contains("ADR-0001-pane-tree-model.md"));
    let index = read("docs/README.md");
    for name in ["ADR-0001", "ADR-0002", "ADR-0003"] {
        assert!(index.contains(name), "docs index missing {name}");
    }
}
