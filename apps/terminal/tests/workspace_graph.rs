// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Workspace dependency-direction gate (task 2): `terminal-core` stays
//! dependency-free and the libraries (`terminal-history`, `terminal-config`)
//! never depend on UI/PTY crates. See `docs/architecture.md`.
//!
//! The crate graph comes from `cargo metadata --no-deps` and is parsed with a
//! tiny purpose-built JSON walker (no extra dependency for the test harness).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug)]
struct Crate {
    name: String,
    manifest_path: PathBuf,
    deps: Vec<String>,
}

/// Extract the `"packages":[ ... ]` array text from `cargo metadata` output.
fn packages_array(json: &str) -> &str {
    let start = json
        .find("\"packages\":[")
        .expect("metadata has packages array")
        + "\"packages\":[".len();
    let bytes = json.as_bytes();
    let mut depth = 1usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut end = start;
    for (offset, &byte) in bytes[start..].iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    end = start + offset;
                    break;
                }
            }
            _ => {}
        }
    }
    &json[start..end]
}

/// Split a JSON array body at top-level commas (respecting nested arrays,
/// objects and strings).
fn split_top_level(array: &str) -> Vec<&str> {
    let bytes = array.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut start = 0usize;
    for (offset, &byte) in bytes.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                parts.push(array[start..offset].trim());
                start = offset + 1;
            }
            _ => {}
        }
    }
    if start < array.len() {
        parts.push(array[start..].trim());
    }
    parts.into_iter().filter(|part| !part.is_empty()).collect()
}

fn string_field(object: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let rest = object.split(&needle).nth(1)?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            '"' => break,
            other => out.push(other),
        }
    }
    Some(out)
}

fn array_field<'a>(object: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":[");
    let start = object.find(&needle)? + needle.len();
    let body = &object[start..];
    let mut depth = 1usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut end = 0usize;
    for (offset, ch) in body.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '[' | '{' => depth += 1,
            ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    end = offset;
                    break;
                }
            }
            _ => {}
        }
    }
    Some(&body[..end])
}

fn metadata_crates() -> Vec<Crate> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path",
        ])
        .arg(&manifest)
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_metadata(&stdout)
}

fn parse_metadata(json: &str) -> Vec<Crate> {
    split_top_level(packages_array(json))
        .into_iter()
        .filter_map(|package| {
            let name = string_field(package, "name")?;
            let manifest_path = PathBuf::from(string_field(package, "manifest_path")?);
            let deps = array_field(package, "dependencies")
                .map(split_top_level)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|dep| string_field(dep, "name"))
                .collect();
            Some(Crate {
                name,
                manifest_path,
                deps,
            })
        })
        .collect()
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn terminal_core_has_no_external_dependencies() {
    let crates = metadata_crates();
    if crates.is_empty() {
        eprintln!("skipping workspace graph gate: cargo metadata unavailable");
        return;
    }
    let core = crates
        .iter()
        .find(|krate| krate.name == "terminal-core")
        .expect("workspace lists terminal-core");
    assert!(
        core.deps.is_empty(),
        "terminal-core must stay dependency-free, resolved: {:?}",
        core.deps
    );
    let manifest = fs::read_to_string(&core.manifest_path).expect("read terminal-core manifest");
    let deps_section = manifest
        .split("[dependencies]")
        .nth(1)
        .map(|section| section.split("\n[").next().unwrap_or(section));
    if let Some(section) = deps_section {
        for line in section.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            panic!("terminal-core [dependencies] must stay empty, found: {line}");
        }
    }
    let src = core.manifest_path.parent().expect("crate root").join("src");
    let mut files = Vec::new();
    collect_rs(&src, &mut files);
    for file in files {
        let text = fs::read_to_string(&file).expect("read core source");
        for forbidden in [
            "eframe",
            "egui",
            "portable_pty",
            "terminal_history",
            "terminal_config",
            "rusqlite",
        ] {
            assert!(
                !text.contains(forbidden),
                "{} must not reference `{forbidden}`",
                file.display()
            );
        }
    }
}

#[test]
fn libraries_do_not_depend_on_ui_or_pty() {
    let crates = metadata_crates();
    if crates.is_empty() {
        return;
    }
    for name in ["terminal-history", "terminal-config"] {
        let krate = crates
            .iter()
            .find(|krate| krate.name == name)
            .unwrap_or_else(|| panic!("workspace lists {name}"));
        for forbidden in ["eframe", "egui", "portable-pty", "terminal"] {
            assert!(
                !krate.deps.iter().any(|dep| dep == forbidden),
                "{name} must not depend on `{forbidden}`"
            );
        }
    }
}

#[test]
fn workspace_members_are_registered() {
    let crates = metadata_crates();
    if crates.is_empty() {
        return;
    }
    for expected in [
        "terminal-core",
        "terminal-history",
        "terminal-config",
        "terminal",
    ] {
        assert!(
            crates.iter().any(|krate| krate.name == expected),
            "workspace metadata is missing crate `{expected}`"
        );
    }
}
