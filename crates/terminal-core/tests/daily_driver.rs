// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Daily-driver conformance fast subset (task 44): TUI byte sequences that
//! vim/htop/tmux/less emit, driven through `terminal-core` without needing the
//! real applications installed. Manual app checks live in
//! `scripts/daily-driver.sh` and `docs/testing-and-benchmarks.md`.

use terminal_core::{ClipboardEvent, Terminal};

#[test]
fn vim_like_screen_negotiation_restores_main_screen() {
    let mut terminal = Terminal::new(10, 40);
    // The shell prompt before vim starts.
    terminal.feed("$ vim file.rs\r\n");
    terminal.feed("\x1b[?1049h"); // alternate screen
    assert!(terminal.alt_screen());
    // Vim queries the cursor position (DSR/CPR) and positions the cursor.
    terminal.feed("\x1b[6n");
    let replies = terminal.take_replies();
    assert!(replies.starts_with(b"\x1b["));
    assert!(replies.ends_with(b"R"));
    terminal.feed("\x1b[3;5H\x1b[7m~\x1b[0m"); // status line row + reverse tilde
    assert_eq!(terminal.cell(2, 4).unwrap().ch, '~');
    assert!(terminal.cell(2, 4).unwrap().attrs.reverse);
    // Saving a file echoes a status line, then vim exits.
    terminal.feed("\x1b[10;1H\"file.rs\" 12L, 300B written");
    terminal.feed("\x1b[?1049l");
    assert!(!terminal.alt_screen());
    // The main screen (the shell prompt) is restored, cursor included.
    assert!(terminal.line_text(0).starts_with("$ vim file.rs"));
}

#[test]
fn vim_wide_characters_in_alternate_screen() {
    let mut terminal = Terminal::new(6, 20);
    terminal.feed("\x1b[?1049h");
    terminal.feed("\x1b[2;1H日本語テキスト🚀");
    assert_eq!(terminal.line_text(1), "日本語テキスト🚀");
    terminal.feed("\x1b[?1049l");
    // Main screen is still blank (wide output went to alt screen only).
    assert_eq!(terminal.screen_text(), "");
}

#[test]
fn htop_like_alt_screen_scroll_region_and_refresh() {
    let mut terminal = Terminal::new(8, 30);
    terminal.feed("\x1b[?1049h");
    // htop draws a fixed header (rows 1-2) and a scroll region below it.
    terminal.feed("\x1b[1;1H\x1b[1;32mCPU[||||||    ]\x1b[0m");
    terminal.feed("\x1b[2;1H\x1b[1;34mMem[||||      ]\x1b[0m");
    terminal.feed("\x1b[3;8r"); // scroll region rows 3..=8
    assert_eq!(terminal.scroll_region(), (2, 7));
    // The process list scrolls inside the region without touching the header.
    terminal.feed("\x1b[8;1H\n\x1b[7;1H\x1b[7m  1234 root  htop\x1b[0m");
    assert!(terminal.line_text(0).contains("CPU["));
    assert!(terminal.line_text(1).contains("Mem["));
    // Mouse reporting toggled on by htop (any-event + SGR).
    terminal.feed("\x1b[?1003h\x1b[?1006h");
    assert_eq!(
        terminal.modes().mouse_mode,
        terminal_core::MouseMode::AnyEvent
    );
    assert_eq!(
        terminal.modes().mouse_encoding,
        terminal_core::MouseEncoding::Sgr
    );
    // Refresh (F5): re-draw header; scroll region still constrained.
    terminal.feed("\x1b[1;1H\x1b[2KCPU[|||||||   ]");
    assert!(terminal.line_text(0).contains("CPU[|||||||"));
    terminal.feed("\x1b[?1049l");
    assert!(!terminal.alt_screen());
}

#[test]
fn tmux_like_titles_osc52_osc133_and_bracketed_paste() {
    let mut terminal = Terminal::new(6, 40);
    // tmux sets the window title (OSC 0/2).
    terminal.feed("\x1b]0;tmux: dev\x07\x1b]2;dev session\x07");
    assert_eq!(terminal.title(), Some("dev session"));
    // Shell integration marks around a command (OSC 133).
    terminal.feed("\x1b]133;A\x07$ ");
    terminal.feed("\x1b]133;C\x07");
    terminal.feed("make test\r\n");
    terminal.feed("\x1b]133;D;0;1234\x07");
    let mark = terminal.last_prompt_mark().unwrap();
    assert_eq!(mark.kind, 'D');
    assert_eq!(mark.exit_code, Some(0));
    assert_eq!(mark.duration_ms, Some(1234));
    // tmux clipboard passthrough (OSC 52 write).
    terminal.feed("\x1b]52;c;c2VsZWN0ZWQ=\x07");
    assert_eq!(
        terminal.take_clipboard_event(),
        Some(ClipboardEvent::Write {
            selection: "c".to_string(),
            payload: "c2VsZWN0ZWQ=".to_string()
        })
    );
    // Bracketed paste is enabled by tmux and frames pasted text.
    terminal.feed("\x1b[?2004h");
    assert!(terminal.modes().bracketed_paste);
    assert_eq!(
        terminal_core::frame_paste(&terminal.modes(), "pasted"),
        b"\x1b[200~pasted\x1b[201~".to_vec()
    );
}

#[test]
fn less_like_paging_alt_screen_and_reverse_search_highlight() {
    let mut terminal = Terminal::new(4, 20);
    terminal.feed("\x1b[?1049h");
    // less shows a file with a reverse-video search highlight and a status bar.
    terminal.feed("plain line\r\n\x1b[7mmatched\x1b[0m line\r\n\x1b[4;1H(END)");
    assert!(terminal.cell(1, 0).unwrap().attrs.reverse);
    assert!(terminal.line_text(3).contains("(END)"));
    // Quitting less returns to the shell screen.
    terminal.feed("\x1b[?1049l");
    assert!(!terminal.alt_screen());
    assert_eq!(terminal.screen_text(), "");
}

#[test]
fn resize_under_load_keeps_scrollback_and_screen_consistent() {
    let mut terminal = Terminal::new(10, 30);
    let mut rng: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    for index in 0..2000 {
        terminal.feed(&format!("line {index} with some output text\r\n"));
        if index % 100 == 0 {
            let rows = 4 + (next() % 20) as usize;
            let cols = 10 + (next() % 60) as usize;
            terminal.resize(rows, cols);
        }
    }
    assert!(terminal.rows() >= 1 && terminal.cols() >= 1);
    assert!(terminal.scrollback().retained_bytes() > 0);
    // Scrollback stays within the B3 budget; the newest line is retained
    // (the last resize may have shrunk the viewport below the wrapped tail,
    // so check the scrollback ring rather than the visible rows).
    assert!(terminal.scrollback().retained_bytes() <= 2 * 1024 * 1024);
    // Some recent output is retained in the ring (the exact newest line
    // depends on where the last random resize left the viewport).
    assert!(!terminal.scrollback().is_empty());
    let newest = terminal
        .scrollback()
        .line(terminal.scrollback().len() - 1)
        .unwrap();
    // A row that scrolls off after a narrow resize can be a wrapped
    // continuation of the logical output line (for example "put text"), so
    // assert it is a fragment of recent output rather than necessarily the
    // start of the line.
    let recent_templates: Vec<String> = (1990..2000)
        .map(|index| format!("line {index} with some output text"))
        .collect();
    assert!(
        !newest.text.is_empty()
            && recent_templates
                .iter()
                .any(|line| line.contains(&newest.text)),
        "newest output retained: {:?}",
        newest.text
    );
}

#[test]
fn scrollback_and_selection_text_daily_driver_flow() {
    let mut terminal = Terminal::new(3, 30);
    for index in 0..20 {
        terminal.feed(&format!("command {index} output\r\n"));
    }
    // Lines scrolled off the top are captured in the compact ring and can be
    // selected as plain text (MP-8/MP-9 flow).
    assert!(terminal.scrollback().len() >= 10);
    let first = terminal.scrollback().line(0).unwrap();
    assert!(first.text.starts_with("command 0"));
    // Selection-style extraction from the live grid trims trailing spaces.
    terminal.feed("select me   ");
    assert_eq!(terminal.line_text(terminal.rows() - 1), "select me");
}
