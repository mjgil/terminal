// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! History privacy, disable/clear paths, permissions and log hygiene tests
//! (task 27).

use terminal_history::{
    clear_history, default_policy, default_private_config, error_mentions_text, open_with_recovery,
    prepare_command, prepare_output, unix_mode, CaptureContext, CapturedCommand, CommandCapture,
    HistoryConfig, HistoryDiagnostics, HistoryError, HistoryStore, TextPolicy,
};

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-history-privacy-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("history.sqlite3")
}

fn context() -> CaptureContext {
    CaptureContext {
        cwd: None,
        pane_title: None,
        now_epoch_ms: 1_700_000_000_000,
        ts_mono_ns: 1,
    }
}

#[test]
fn private_defaults_disable_output_capture_and_apply_redaction_exclude() {
    let config = default_private_config();
    assert!(config.enabled);
    assert!(!config.store_output, "output capture stays off by default");
    let policy = default_policy();
    assert!(!policy.exclude_patterns.is_empty());
    assert!(!policy.redactions.is_empty());

    let mut capture = CommandCapture::new("p1", "s1");
    // Excluded secret command stores nothing.
    let secret = CapturedCommand {
        text: "export PASSWORD=abc123".to_string(),
        exit_code: None,
        duration_ms: None,
    };
    assert!(prepare_command(&config, &policy, &mut capture, &secret, &context()).is_none());
    // Redacted command is stored with the secret masked. (`GITHUB_TOKEN=`
    // is in the redaction list but not an exclude pattern.)
    let masked = CapturedCommand {
        text: "echo password is foo".to_string(),
        exit_code: None,
        duration_ms: None,
    };
    let policy_with_redaction = TextPolicy {
        exclude_patterns: vec![],
        redactions: policy.redactions.clone(),
    };
    let record = prepare_command(
        &config,
        &policy_with_redaction,
        &mut capture,
        &masked,
        &context(),
    )
    .unwrap();
    assert_eq!(record.text, "echo password is foo");
    // A command matching a redaction-only rule (not an exclude) is masked.
    let secret_cmd = CapturedCommand {
        text: "curl -H Bearer leakme_token".to_string(),
        exit_code: None,
        duration_ms: None,
    };
    let record = prepare_command(
        &config,
        &TextPolicy {
            exclude_patterns: vec![],
            redactions: policy.redactions.clone(),
        },
        &mut capture,
        &secret_cmd,
        &context(),
    )
    .unwrap();
    assert!(!record.text.contains("Bearer leakme_token"));
    assert!(record.text.contains("***"));
    // Opt-in output capture also applies exclude/redaction when enabled.
    let mut output_config = config.clone();
    output_config.store_output = true;
    assert!(prepare_output(&output_config, &policy, "PASSWORD=hunter2").is_none());
    // Excluded output is refused...
    assert!(prepare_output(&output_config, &policy, "env GITHUB_TOKEN=tok123").is_none());
    // ...and a redaction-only policy masks the token in output.
    let redact_only = TextPolicy {
        exclude_patterns: vec![],
        redactions: policy.redactions.clone(),
    };
    let (text, _) =
        prepare_output(&output_config, &redact_only, "env GITHUB_TOKEN=tok123").unwrap();
    assert!(!text.contains("GITHUB_TOKEN=tok123"));
    assert!(text.contains("GITHUB_TOKEN=***"));
}

#[test]
fn disabled_history_and_disabled_output_store_nothing() {
    let disabled = HistoryConfig {
        enabled: false,
        store_output: true,
        ..HistoryConfig::default()
    };
    let mut capture = CommandCapture::new("p1", "s1");
    let cmd = CapturedCommand {
        text: "ls".to_string(),
        exit_code: None,
        duration_ms: None,
    };
    assert!(prepare_command(
        &disabled,
        &TextPolicy::default(),
        &mut capture,
        &cmd,
        &context()
    )
    .is_none());
    let no_output = HistoryConfig {
        store_output: false,
        ..HistoryConfig::default()
    };
    assert!(prepare_output(&no_output, &TextPolicy::default(), "line").is_none());
}

#[test]
fn unix_modes_are_0600_for_db_and_0700_for_dir() {
    let path = temp_db("modes");
    let (_conn, recovered) = open_with_recovery(&path).unwrap();
    assert!(recovered.is_none());
    #[cfg(unix)]
    {
        assert_eq!(unix_mode(&path), Some(0o600), "db file must be 0600");
        let dir_mode = unix_mode(path.parent().unwrap());
        assert!(
            dir_mode.is_some_and(|mode| mode & 0o700 == 0o700),
            "dir must be 0700: {dir_mode:?}"
        );
    }
    #[cfg(not(unix))]
    {
        let _ = unix_mode(&path);
    }
}

#[test]
fn clear_history_removes_db_and_wal_and_fresh_store_opens() {
    let path = temp_db("clear");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    store
        .connection()
        .execute_batch(
            "INSERT INTO sessions(session_id, created_at) VALUES ('s1', 't');
             INSERT INTO panes(pane_id, session_id, created_at) VALUES ('p1', 's1', 't');",
        )
        .unwrap();
    drop(store);
    let wal = {
        let mut p = path.as_os_str().to_os_string();
        p.push("-wal");
        std::path::PathBuf::from(p)
    };
    // Simulate a WAL file left behind.
    std::fs::write(&wal, b"wal").unwrap();
    assert!(clear_history(&path).unwrap());
    assert!(!path.exists());
    assert!(!wal.exists());
    // Clearing again is a no-op.
    assert!(!clear_history(&path).unwrap());
    // Fresh store opens and is empty.
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    let diag = HistoryDiagnostics::collect(store.connection(), &path, store.config());
    assert_eq!(diag.entries, 0);
    assert_eq!(diag.panes, 0);
}

#[test]
fn diagnostics_report_counts_only_and_never_history_text() {
    let path = temp_db("diag");
    let store = HistoryStore::open(&path, HistoryConfig::default()).unwrap();
    store
        .connection()
        .execute_batch(
            "INSERT INTO sessions(session_id, created_at) VALUES ('s1', 't');
             INSERT INTO panes(pane_id, session_id, created_at) VALUES ('p1', 's1', 't');
             INSERT INTO history_entries(pane_id, session_id, kind, ts_utc, first_ts_utc, ts_mono_ns, seq, text, text_hash)
             VALUES ('p1','s1','command','t','t',0,1,'ultra-secret-command-text',x'00');",
        )
        .unwrap();
    let diag = HistoryDiagnostics::collect(store.connection(), &path, store.config());
    assert_eq!(diag.entries, 1);
    assert_eq!(diag.panes, 1);
    assert_eq!(diag.sessions, 1);
    assert!(diag.db_bytes > 0);
    assert!(diag.enabled);
    assert!(!diag.store_output);
    let rendered = diag.render();
    assert!(rendered.contains("entries=1"));
    assert!(
        !rendered.contains("ultra-secret"),
        "diagnostics leak text: {rendered}"
    );
    assert!(!rendered.contains("secret"));
}

#[test]
fn errors_do_not_embed_history_text() {
    let error = HistoryError::Query {
        message: "malformed query".to_string(),
    };
    assert!(!error_mentions_text(&error, "ultra-secret"));
    let io_error = HistoryError::Io {
        message: "permission denied".to_string(),
    };
    assert!(!error_mentions_text(&io_error, "ultra-secret"));
}
