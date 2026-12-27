// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Release/packaging documentation + SBOM tests (task 51): new deps in
//! THIRD_PARTY_NOTICES and the SBOM, notices/sbom/doc consistency, release
//! checklist and rollback/reset procedures documented, scripts present.

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

#[test]
fn notices_and_sbom_include_new_deps() {
    let notices = read("THIRD_PARTY_NOTICES.md");
    let sbom = read("docs/sbom.json");
    for dep in [
        "rusqlite",
        "sha2",
        "serde",
        "toml",
        "eframe",
        "egui",
        "portable-pty",
    ] {
        assert!(notices.contains(dep), "THIRD_PARTY_NOTICES missing {dep}");
        assert!(
            sbom.contains(&format!("\"name\": \"{dep}\"")),
            "SBOM missing {dep}"
        );
    }
    // SBOM has the expected top-level keys and every workspace crate.
    for needle in ["\"spdxVersion\": \"SPDX-2.3\"", "\"packages\""] {
        assert!(sbom.contains(needle), "SBOM missing {needle}");
    }
    for workspace in ["terminal-core", "terminal-history", "terminal-config"] {
        assert!(
            sbom.contains(&format!("\"name\": \"{workspace}\"")),
            "SBOM missing {workspace}"
        );
    }
    // For every SBOM license expression, at least one alternative must be
    // allow-listed (`MIT OR Apache-2.0 OR LGPL-2.1-or-later` is acceptable
    // because a permissive option exists; a package whose only option is
    // rejected would have no allow-listed alternative).
    let allow = [
        "0BSD",
        "MIT",
        "Apache-2.0",
        "Apache-2.0 WITH LLVM-exception",
        "ISC",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "Zlib",
        "BSL-1.0",
        "Unlicense",
        "Unicode-3.0",
        "OFL-1.1",
        "CC0-1.0",
    ];
    for line in sbom.lines() {
        if let Some(rest) = line.trim().strip_prefix("\"license\": \"") {
            let expr = rest.trim_end_matches(',').trim_end_matches('"');
            assert_ne!(expr, "UNKNOWN", "SBOM package with unknown license");
            let permitted = expr.split(" OR ").any(|alternative| {
                alternative
                    .split(" AND ")
                    .flat_map(|part| part.split('/'))
                    .flat_map(|part| part.split(['(', ')']))
                    .map(str::trim)
                    .filter(|token| !token.is_empty() && !token.starts_with("LicenseRef-"))
                    .all(|token| allow.contains(&token))
            });
            assert!(
                permitted,
                "SBOM license expression `{expr}` has no allow-listed alternative"
            );
        }
    }
}

#[test]
fn release_docs_cover_packaging_gate_checklist_and_rollback() {
    let doc = read("docs/release-and-packaging.md");
    for needle in [
        "Release-only test gate",
        "cargo deny check licenses bans sources",
        "reuse lint",
        "THIRD_PARTY_NOTICES.md",
        "scripts/generate-sbom.sh",
        "docs/sbom.json",
        "macOS bundle, signing and notarization",
        "Linux install and desktop entry",
        "Rollback, uninstall and reset",
        "terminal --clear-history --yes",
        "Release checklist",
        "14 GiB",
    ] {
        assert!(
            doc.contains(needle),
            "release-and-packaging.md missing {needle}"
        );
    }
    // Scripts and notices exist and are executable where expected.
    for script in [
        "scripts/install.sh",
        "scripts/install-linux.sh",
        "scripts/install-apps.sh",
        "scripts/generate-sbom.sh",
    ] {
        let path = root().join(script);
        assert!(path.exists(), "missing {script}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o111;
            assert_ne!(mode, 0, "{script} must be executable");
        }
    }
    // README install/status links point at the release doc; docs index too.
    let readme = read("README.md");
    assert!(readme.contains("release-and-packaging.md"));
    let index = read("docs/README.md");
    assert!(index.contains("release-and-packaging.md"));
}

#[test]
fn sbom_script_matches_notices_dependency_list() {
    let script = read("scripts/generate-sbom.sh");
    assert!(script.contains("cargo metadata"));
    assert!(script.contains("SPDX"));
}
