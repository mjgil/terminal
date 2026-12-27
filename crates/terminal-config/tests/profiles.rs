// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! terminal.toml profiles loader, defaults and validation tests (task 31).

use std::collections::BTreeMap;

use terminal_config::{
    builtin_default_profile, load_terminal_config, parse_terminal_config, resolve_pane_start,
    validate_terminal_config, ConfigError, Profile, ProfileSet, ResolveContext, TerminalFile,
};

const PROFILE_DOC: &str = r#"
version = 1

[profiles.default]
shell = "/bin/zsh"
args = []
env = {}
font_family = ""
font_size = 14.0
theme = "dark"
scrollback_lines = 5000
scrollback_max_bytes = 2097152
confirm_close = true
restart_on_exit = false

[profiles.dev]
shell = "/bin/zsh"
start_location = "~/src"
font_size = 15.0
"#;

#[test]
fn missing_file_yields_builtin_default_profile() {
    let missing = std::env::temp_dir().join("terminal-config-missing-xyz-12345.toml");
    let set = load_terminal_config(&missing).unwrap();
    assert_eq!(set.names(), vec!["default".to_string()]);
    let default = set.get("default").unwrap();
    assert_eq!(default, &builtin_default_profile());
    assert_eq!(default.font_size, 14.0);
    assert_eq!(default.theme, "dark");
    assert_eq!(default.scrollback_lines, 5000);
    assert_eq!(default.scrollback_max_bytes, 2_097_152);
    assert!(default.confirm_close);
    assert!(!default.restart_on_exit);
    assert!(default.shell.is_none());
    assert!(default.args.is_empty());
    assert!(default.env.is_empty());
    assert!(default.start_location.is_none());
    assert_eq!(default.font_family, "");
}

#[test]
fn every_profile_field_defaults_match_the_spec_table() {
    let file = parse_terminal_config("version = 1\n").unwrap();
    let set = ProfileSet::from_file(file, None);
    let default = set.get("default").unwrap();
    assert_eq!(default, &Profile::default());
    let minimal =
        parse_terminal_config("version = 1\n[profiles.minimal]\nfont_size = 16.0\n").unwrap();
    let profile = minimal.profiles.get("minimal").unwrap();
    assert_eq!(profile.font_size, 16.0);
    assert_eq!(profile.font_family, "");
    assert_eq!(profile.theme, "dark");
    assert_eq!(profile.scrollback_lines, 5000);
    assert_eq!(profile.scrollback_max_bytes, 2_097_152);
    assert!(profile.confirm_close);
    assert!(!profile.restart_on_exit);
}

#[test]
fn parses_full_document_and_profile_fields() {
    let file = parse_terminal_config(PROFILE_DOC).unwrap();
    let set = ProfileSet::from_file(file, None);
    let dev = set.get("dev").unwrap();
    assert_eq!(dev.shell.as_deref(), Some("/bin/zsh"));
    assert_eq!(dev.start_location.as_deref(), Some("~/src"));
    assert_eq!(dev.font_size, 15.0);
    let default = set.get("default").unwrap();
    assert_eq!(default.shell.as_deref(), Some("/bin/zsh"));
    let mut env = BTreeMap::new();
    env.insert("A".to_string(), "1".to_string());
    let file =
        parse_terminal_config("version = 1\n[profiles.x]\nenv = { A = \"1\" }\nargs = [\"-l\"]\n")
            .unwrap();
    let x = file.profiles.get("x").unwrap();
    assert_eq!(x.env, env);
    assert_eq!(x.args, vec!["-l".to_string()]);
}

#[test]
fn invalid_keys_and_numbers_produce_path_errors() {
    // Unknown key in a profile.
    let err = parse_terminal_config("version = 1\n[profiles.x]\ntypo_key = 1\n").unwrap_err();
    let message = err.to_string();
    assert!(message.contains("typo_key"), "{message}");
    // font_size <= 0 or non-finite.
    for bad in ["0.0", "-1.0"] {
        let doc = format!("version = 1\n[profiles.x]\nfont_size = {bad}\n");
        let err = parse_terminal_config(&doc).unwrap_err();
        assert!(matches!(err, ConfigError::Schema { .. }), "{err}");
        assert!(err.to_string().contains("font_size"), "{err}");
    }
    // Both scrollback caps zero.
    let err = parse_terminal_config(
        "version = 1\n[profiles.x]\nscrollback_lines = 0\nscrollback_max_bytes = 0\n",
    )
    .unwrap_err();
    assert!(err.to_string().contains("scrollback"), "{err}");
    // Empty theme and empty profile name.
    let err = parse_terminal_config("version = 1\n[profiles.x]\ntheme = \"\"\n").unwrap_err();
    assert!(err.to_string().contains("theme"), "{err}");
    // Remote start location rejected.
    let err =
        parse_terminal_config("version = 1\n[profiles.x]\nstart_location = \"ssh://host/x\"\n")
            .unwrap_err();
    assert!(err.to_string().contains("start_location"), "{err}");
    // Non-literal $SHELL value rejected.
    let err = parse_terminal_config("version = 1\n[profiles.x]\nshell = \"$SHELL\"\n").unwrap_err();
    assert!(err.to_string().contains("shell"), "{err}");
    // Newer version rejected.
    let err = parse_terminal_config("version = 99\n").unwrap_err();
    assert!(
        matches!(err, ConfigError::NewerVersion { found: 99, .. }),
        "{err}"
    );
}

#[test]
fn unknown_profile_error_lists_available_names() {
    let file = parse_terminal_config(PROFILE_DOC).unwrap();
    let set = ProfileSet::from_file(file, None);
    let err = set.get("nope").unwrap_err();
    let message = err.to_string();
    assert!(message.contains("unknown profile `nope`"), "{message}");
    assert!(message.contains("default"), "{message}");
    assert!(message.contains("dev"), "{message}");
    if let ConfigError::UnknownProfile { name, available } = err {
        assert_eq!(name, "nope");
        assert_eq!(available, vec!["default".to_string(), "dev".to_string()]);
    } else {
        panic!("expected UnknownProfile");
    }
}

#[test]
fn override_precedence_explicit_pane_then_profile_then_inherit() {
    let home = std::env::temp_dir();
    let profile = Profile {
        start_location: Some(home.display().to_string()),
        ..Profile::default()
    };
    let context = ResolveContext {
        home: Some(home.clone()),
        inherit: Some(home.clone()),
    };
    // Explicit pane location wins over the profile's.
    let explicit =
        resolve_pane_start(Some(&home.display().to_string()), &profile, &context).unwrap();
    assert_eq!(explicit.path, home);
    // Without an explicit location the profile's start_location applies.
    let from_profile = resolve_pane_start(None, &profile, &context).unwrap();
    assert_eq!(from_profile.path, home);
    // Without either, inherit applies.
    let bare = Profile::default();
    let from_inherit = resolve_pane_start(None, &bare, &context).unwrap();
    assert_eq!(from_inherit.path, home);
    assert!(from_inherit.warning.is_none());
    // An explicit `home` value is honored even with no profile location.
    let home_value = resolve_pane_start(Some("home"), &bare, &context).unwrap();
    assert_eq!(home_value.path, home);
}

#[test]
fn errors_do_not_echo_profile_values() {
    let secret = "super-secret-token-value";
    let doc =
        format!("version = 1\n[profiles.x]\nenv = {{ API = \"{secret}\" }}\nfont_size = -1.0\n");
    let err = parse_terminal_config(&doc).unwrap_err();
    assert!(
        !err.to_string().contains(secret),
        "error leaks secret: {err}"
    );
    let doc = format!(
        "version = 1\n[profiles.x]\nshell = \"{secret}\"\nstart_location = \"ssh://{secret}@host\"\n"
    );
    let err = parse_terminal_config(&doc).unwrap_err();
    assert!(
        !err.to_string().contains(secret),
        "error leaks secret: {err}"
    );
    let file = TerminalFile {
        version: 1,
        profiles: BTreeMap::new(),
    };
    validate_terminal_config(&file).unwrap();
}
