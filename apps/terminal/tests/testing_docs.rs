// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Testing-and-benchmarks documentation consistency (task 49): every test
//! file, script and env variable named in the document exists in the
//! workspace, and the documented gate commands are the ones the CI workflow
//! runs.

fn doc() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/testing-and-benchmarks.md"),
    )
    .expect("read docs/testing-and-benchmarks.md")
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `TERMINAL_<UPPER>` token in the document (deduplicated).
fn terminal_env_names(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut names = Vec::new();
    let mut index = 0;
    while let Some(offset) = text[index..].find("TERMINAL_") {
        let start = index + offset;
        let mut end = start;
        while end < bytes.len() {
            let byte = bytes[end];
            if byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_' {
                end += 1;
            } else {
                break;
            }
        }
        let name = &text[start..end];
        // The binary name `terminal` is lowercase; the prefix is uppercase, so
        // a bare `TERMINAL_` anchor inside a path is not a match here.
        if name.len() > "TERMINAL_".len() && !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
        index = end;
    }
    names
}

/// Concatenate the text of all `.rs`, `.sh` and `.toml` files under `dir`.
fn collect_text(dir: &std::path::Path, out: &mut String) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_text(&path, out);
        } else {
            let is_source = matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("rs" | "sh" | "toml")
            );
            if is_source {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    out.push_str(&text);
                    out.push('\n');
                }
            }
        }
    }
}

#[test]
fn documented_test_files_and_scripts_exist() {
    let text = doc();
    let root = repo_root();
    // Every script referenced exists and the test scripts are executable.
    for script in [
        "scripts/soak.sh",
        "scripts/daily-driver.sh",
        "scripts/verify-cli-docs.sh",
        "scripts/memory-baseline.sh",
    ] {
        let path = root.join(script);
        assert!(path.exists(), "missing {script}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if script != "scripts/memory-baseline.sh" {
                let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o111;
                assert_ne!(mode, 0, "{script} must be executable");
            }
        }
        assert!(text.contains(script), "doc does not mention {script}");
    }
    // Every suite file named in the suite map exists (crates history/core
    // lists and the app test list).
    for (dir, names) in [
        (
            "crates/terminal-core/tests",
            vec![
                "core_api",
                "parser_bounds",
                "osc_bounds",
                "osc",
                "fuzz",
                "scrollback",
                "conformance",
                "conformance_wide",
                "daily_driver",
            ],
        ),
        (
            "crates/terminal-history/tests",
            vec![
                "store_schema",
                "capture",
                "output_capture",
                "writer_queue",
                "ordering",
                "search",
                "retention",
                "privacy",
                "maintenance",
                "storage_format",
            ],
        ),
        (
            "crates/terminal-config/tests",
            vec!["schema", "profiles", "save", "launch", "config_reference"],
        ),
    ] {
        for name in names {
            let path = root.join(dir).join(format!("{name}.rs"));
            assert!(path.exists(), "missing {dir}/{name}.rs");
            assert!(text.contains(name), "doc does not mention {name}");
        }
    }
}

#[test]
fn documented_env_vars_and_gate_commands_match_the_code() {
    let text = doc();
    for var in [
        "TERMINAL_SOAK",
        "TERMINAL_SOAK_4H",
        "TERMINAL_HISTORY_LONG",
        "TERMINAL_BIN",
        "TERMINAL_AUTOMATION_SCRIPT",
        "TERMINAL_AUTOMATION_OUT",
    ] {
        assert!(text.contains(var), "doc missing env var {var}");
    }
    // Every `TERMINAL_*` name the doc mentions must be a real env var read by
    // some test, source file or script (a rename in the code must not leave a
    // documented name that gates nothing).
    let root = repo_root();
    let mut sources = String::new();
    for dir in ["apps", "crates", "scripts"] {
        collect_text(&root.join(dir), &mut sources);
    }
    for name in terminal_env_names(&text) {
        assert!(
            sources.contains(&name),
            "doc mentions env var {name} that no source/test/script reads"
        );
    }
    for command in [
        "cargo fmt --all --check",
        "cargo clippy --release --workspace --all-targets -- -D warnings",
        "cargo test --release --workspace",
        "cargo deny check licenses bans sources",
        "reuse lint",
        "bash scripts/check-docs.sh",
    ] {
        assert!(text.contains(command), "doc missing gate command {command}");
    }
    // The CI workflow runs the documented gate commands.
    let ci = std::fs::read_to_string(repo_root().join(".github/workflows/ci.yml")).unwrap();
    for needle in [
        "cargo fmt --all --check",
        "cargo clippy --release --workspace --all-targets -- -D warnings",
        "cargo test --release --workspace",
        "cargo-deny",
        "reuse-action",
    ] {
        assert!(ci.contains(needle), "CI workflow missing {needle}");
    }
    // Threshold constants documented in the table match the code.
    let gate = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/memory_gate.rs"),
    )
    .unwrap();
    assert!(gate.contains("80 * 1024 * 1024"));
    assert!(gate.contains("RELATIVE_BAND_PERCENT: u64 = 25"));
    assert!(gate.contains("ABSOLUTE_BAND_BYTES: u64 = 8 * 1024 * 1024"));
    assert!(text.contains("80 MiB"));
    assert!(text.contains("25 %"));
    assert!(text.contains("8 MiB"));
    // MEM-12 ship LTO note is present.
    assert!(text.contains("14 GiB"));
    assert!(text.contains("ship"));
}
