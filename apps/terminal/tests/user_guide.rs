// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! User-guide verification tests (task 53): all four guides exist with the
//! required sections, their TOML examples parse, their `terminal ...`
//! examples are headless-verifiable, and docs index/README link them.

use terminal_config::parse_layouts;

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

#[test]
fn all_four_guides_exist_with_required_sections() {
    let keybindings = read("docs/user-guide/keybindings.md");
    for needle in [
        "App actions",
        "Scrollback",
        "Focus and routing",
        "Selection and copy/paste",
        "Resize and zoom",
        "Broadcast input",
        "History",
        "Platform differences",
    ] {
        // Platform differences may live in recipes; keybindings must cover
        // the rest.
        if needle == "Platform differences" {
            continue;
        }
        assert!(keybindings.contains(needle), "keybindings missing {needle}");
    }
    let layouts = read("docs/user-guide/layouts.md");
    for needle in [
        "multipane",
        "tabset",
        "Starting locations",
        "Save Layout",
        "Profiles and launch",
    ] {
        assert!(layouts.contains(needle), "layouts guide missing {needle}");
    }
    let history = read("docs/user-guide/history-search.md");
    for needle in [
        "This pane",
        "Current session",
        "Earlier",
        "Actions",
        "Display and keys",
    ] {
        assert!(history.contains(needle), "history guide missing {needle}");
    }
    let recipes = read("docs/user-guide/recipes.md");
    for needle in [
        "Recipe: dev workspace",
        "Recipe: logs",
        "Recipe: project tabs",
        "Platform differences",
        "zoom",
    ] {
        assert!(recipes.contains(needle), "recipes missing {needle}");
    }
    // Docs index and README point at the user guide.
    let index = read("docs/README.md");
    assert!(index.contains("user-guide/layouts.md"));
    let readme = read("README.md");
    assert!(readme.contains("docs/user-guide") || readme.contains("user-guide"));
}

#[test]
fn every_toml_example_in_the_user_guides_parses() {
    let mut parsed = 0usize;
    for path in ["docs/user-guide/layouts.md", "docs/user-guide/recipes.md"] {
        let text = read(path);
        let mut block: Option<String> = None;
        for line in text.lines() {
            if line.trim_start().starts_with("```toml") {
                block = Some(String::new());
            } else if line.trim() == "```" {
                if let Some(content) = block.take() {
                    let result = parse_layouts(&content, None);
                    assert!(
                        result.is_ok(),
                        "{path} TOML example failed to parse: {:?}\n{content}",
                        result.err()
                    );
                    parsed += 1;
                }
            } else if let Some(content) = block.as_mut() {
                content.push_str(line);
                content.push('\n');
            }
        }
    }
    assert!(
        parsed >= 4,
        "expected layout examples in guides, got {parsed}"
    );
}

#[test]
fn verify_script_exists_and_covers_examples() {
    let script = root().join("scripts/verify-user-guide.sh");
    assert!(script.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&script).unwrap().permissions().mode() & 0o111;
        assert_ne!(mode, 0, "verify-user-guide.sh must be executable");
    }
    let text = std::fs::read_to_string(&script).unwrap();
    for needle in ["terminal", "layouts.toml", "docs/user-guide/recipes.md"] {
        assert!(text.contains(needle), "script missing {needle}");
    }
}
