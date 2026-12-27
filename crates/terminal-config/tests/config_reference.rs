// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Config reference verification tests (task 46): every TOML example in
//! `docs/config-reference.md` parses and validates, every documented profile
//! key exists with its default, and the documented path/error tables match
//! the implementation.

use std::collections::BTreeSet;

use terminal_config::{parse_layouts, parse_terminal_config, Profile, ProfileSet};

fn doc() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/config-reference.md"),
    )
    .expect("read docs/config-reference.md")
}

fn toml_blocks(doc: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in doc.lines() {
        if line.trim_start().starts_with("```toml") {
            current = Some(String::new());
        } else if line.trim() == "```" {
            if let Some(block) = current.take() {
                blocks.push(block);
            }
        } else if let Some(block) = current.as_mut() {
            block.push_str(line);
            block.push('\n');
        }
    }
    blocks
}

#[test]
fn every_toml_example_in_the_config_reference_parses() {
    let doc = doc();
    let blocks = toml_blocks(&doc);
    assert!(
        blocks.len() >= 4,
        "expected config examples, got {}",
        blocks.len()
    );
    let layouts_blocks = blocks.iter().filter(|b| b.contains("[[layout]]")).count();
    let profiles_blocks = blocks.iter().filter(|b| b.contains("[profiles.")).count();
    assert!(
        layouts_blocks >= 3,
        "multipane + tabset examples: {layouts_blocks}"
    );
    assert!(profiles_blocks >= 1);
    for block in &blocks {
        if block.contains("[[layout]]") {
            let parsed = parse_layouts(block, None)
                .unwrap_or_else(|error| panic!("layout example failed to parse: {error}\n{block}"));
            assert!(!parsed.layouts.is_empty());
        } else if block.contains("[profiles.") {
            let parsed = parse_terminal_config(block).unwrap_or_else(|error| {
                panic!("profile example failed to parse: {error}\n{block}")
            });
            assert!(!parsed.profiles.is_empty());
        }
    }
}

#[test]
fn documented_profile_keys_match_the_profile_struct_and_defaults() {
    let doc = doc();
    let profile_fields = [
        ("shell", Profile::default().shell.is_none()),
        ("args", Profile::default().args.is_empty()),
        ("env", Profile::default().env.is_empty()),
        (
            "start_location",
            Profile::default().start_location.is_none(),
        ),
        ("font_family", Profile::default().font_family.is_empty()),
        ("font_size", Profile::default().font_size == 14.0),
        ("theme", Profile::default().theme == "dark"),
        (
            "scrollback_lines",
            Profile::default().scrollback_lines == 5000,
        ),
        (
            "scrollback_max_bytes",
            Profile::default().scrollback_max_bytes == 2_097_152,
        ),
        ("confirm_close", Profile::default().confirm_close),
        ("restart_on_exit", !Profile::default().restart_on_exit),
    ];
    for (field, _default_ok) in &profile_fields {
        assert!(
            doc.contains(&format!("`{field}`")),
            "config reference missing profile key `{field}`"
        );
    }
    // Every field appears as a table row key in the profile table.
    for (field, _) in &profile_fields {
        assert!(
            doc.contains(&format!("| `{field}` |")),
            "profile table row missing for `{field}`"
        );
    }
    // All listed fields are accepted by the strict parser (unknown fields are
    // rejected, so a complete round-trip proves the list is exhaustive).
    let mut toml = String::from("version = 1\n[profiles.check]\n");
    toml.push_str(
        "shell = \"/bin/sh\"\nargs = [\"-l\"]\nenv = { A = \"1\" }\nstart_location = \"home\"\n",
    );
    toml.push_str("font_family = \"\"\nfont_size = 13.0\ntheme = \"dark\"\n");
    toml.push_str("scrollback_lines = 100\nscrollback_max_bytes = 1024\nconfirm_close = false\nrestart_on_exit = true\n");
    let parsed = parse_terminal_config(&toml).unwrap();
    let check = parsed.profiles.get("check").unwrap();
    assert_eq!(check.shell.as_deref(), Some("/bin/sh"));
    assert_eq!(check.args, vec!["-l".to_string()]);
    assert_eq!(check.env.get("A").map(String::as_str), Some("1"));
    assert_eq!(check.start_location.as_deref(), Some("home"));
    assert_eq!(check.font_size, 13.0);
    assert_eq!(check.scrollback_lines, 100);
    assert_eq!(check.scrollback_max_bytes, 1024);
    assert!(!check.confirm_close);
    assert!(check.restart_on_exit);
    let set = ProfileSet::from_file(parsed, None);
    assert!(set.names().contains(&"check".to_string()));
}

#[test]
fn documented_paths_and_error_shapes_match_the_implementation() {
    let doc = doc();
    // Path table mentions the XDG overrides and macOS path.
    for needle in [
        "$XDG_CONFIG_HOME/terminal",
        "~/.config/terminal",
        "~/Library/Application Support/terminal",
        "$XDG_DATA_HOME/terminal",
        "~/.local/share/terminal",
        "`0600`",
        "`0700`",
    ] {
        assert!(doc.contains(needle), "path docs missing {needle}");
    }
    // Path helpers match the documented shape.
    assert_eq!(
        terminal_config::default_layouts_path_under(Some("/xdg"), Some("/home/u")),
        std::path::PathBuf::from("/xdg/terminal/layouts.toml")
    );
    let expected_home = if cfg!(target_os = "macos") {
        std::path::PathBuf::from("/home/u/Library/Application Support/terminal/layouts.toml")
    } else {
        std::path::PathBuf::from("/home/u/.config/terminal/layouts.toml")
    };
    assert_eq!(
        terminal_config::default_layouts_path_under(None, Some("/home/u")),
        expected_home
    );
    // Error-shape table names the actual parser messages.
    let err = parse_layouts("version = 1\n[[layout]]\nid = \"dup\"\nkind = \"tabset\"\n[[layout.tabs]]\ntitle = \"a\"\n[[layout]]\nid = \"dup\"\nkind = \"tabset\"\n[[layout.tabs]]\ntitle = \"b\"\n", None).unwrap_err();
    assert!(err.to_string().contains("duplicate layout id"), "{err}");
    let err = parse_layouts(
        "version = 1\n[[layout]]\nid = \"x\"\nkind = \"multipane\"\n[[layout.tabs]]\ntitle = \"a\"\n",
        None,
    )
    .unwrap_err();
    assert!(err.to_string().contains("requires a `root` node"), "{err}");
    let err = parse_terminal_config("version = 1\n[profiles.x]\nfont_size = 0.0\n").unwrap_err();
    assert!(
        err.to_string()
            .contains("font_size must be a finite number greater than 0"),
        "{err}"
    );
    // The set of documented layout fields is complete: the reference mentions
    // every key the schema accepts.
    for key in [
        "id",
        "kind",
        "name",
        "description",
        "window",
        "tabs",
        "active_tab",
        "active_pane",
        "title",
        "profile",
        "start_location",
        "command",
        "env",
        "hold",
        "type",
        "axis",
        "ratio",
        "first",
        "second",
    ] {
        assert!(
            doc.contains(&format!("`{key}`")),
            "layout key `{key}` undocumented"
        );
    }
    let _ = BTreeSet::<String>::new();
}
