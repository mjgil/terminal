// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Repository documentation link check, run as part of the normal test job.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_markdown(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_markdown(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
            out.push(path);
        }
    }
}

fn relative_link_exists(file: &Path, target: &str) -> bool {
    if target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("mailto:")
        || target.starts_with('#')
    {
        return true;
    }
    let path_part = target.split('#').next().unwrap_or_default();
    if path_part.is_empty() {
        return true;
    }
    let base = file.parent().unwrap_or_else(|| Path::new("."));
    base.join(path_part).exists()
}

fn links_in_line(line: &str) -> Vec<&str> {
    let mut links = Vec::new();
    let bytes = line.as_bytes();
    let mut index = 0;
    while let Some(offset) = line[index..].find("](") {
        let start = index + offset + 2;
        let Some(end_offset) = line[start..].find(')') else {
            break;
        };
        let end = start + end_offset;
        let target = line[start..end]
            .split_whitespace()
            .next()
            .unwrap_or_default();
        if !target.is_empty() {
            links.push(target);
        }
        index = end + 1;
        if index >= bytes.len() {
            break;
        }
    }
    links
}

#[test]
fn repository_markdown_relative_links_resolve() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("apps/terminal lives two levels below the repository root");
    let mut files = vec![
        repo_root.join("README.md"),
        repo_root.join("CONTRIBUTING.md"),
    ];
    collect_markdown(&repo_root.join("docs"), &mut files);

    let mut broken = Vec::new();
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let mut in_fence = false;
        for (line_no, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                continue;
            }
            for target in links_in_line(line) {
                if !relative_link_exists(&file, target) {
                    broken.push(format!("{}:{}: {}", file.display(), line_no + 1, target));
                }
            }
        }
    }
    assert!(
        broken.is_empty(),
        "broken documentation links:\n{}",
        broken.join("\n")
    );
}
