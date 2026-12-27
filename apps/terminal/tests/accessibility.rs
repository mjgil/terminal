// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Accessibility model tests (task 50): AT names/roles for tabs/panes/
//! selection/history/status, theme palettes with WCAG AA contrast, keyboard-
//! only action coverage and documentation checks.

use terminal::a11y::{
    contrast_ratio, describe_history, describe_panes, describe_tabs, keyboard_actions,
    meets_wcag_aa, palette, palette_meets_aa, pane_node, status_node, tab_node, A11yRole, Theme,
};

#[test]
fn at_nodes_expose_names_roles_and_focus_state() {
    let tabs = describe_tabs(&["dev".to_string(), "logs".to_string()], 0);
    assert_eq!(tabs.role, A11yRole::TabList);
    assert!(tabs.name.contains("dev (active)"));
    assert!(tabs.name.contains("logs"));
    assert!(tabs.selected);
    let active_tab = tab_node(0, "dev", true);
    assert_eq!(active_tab.role, A11yRole::Tab);
    assert!(active_tab.focused && active_tab.selected);
    assert!(active_tab.name.contains("Tab 1: dev"));
    let inactive = tab_node(1, "logs", false);
    assert!(!inactive.focused);
    // Panes: focus and selection summary.
    let group = describe_panes(4, 2, true, true);
    assert_eq!(group.role, A11yRole::Group);
    assert!(group.name.contains("4 panes"));
    assert!(group.name.contains("pane 3 focused"));
    assert!(group.name.contains("selection active"));
    assert!(group.name.contains("scrollback scrolled"));
    let pane = pane_node(2, "vim", true);
    assert_eq!(pane.role, A11yRole::Pane);
    assert!(pane.name.contains("Pane 3: vim"));
    assert!(pane.focused && pane.selected);
    let unfocused = pane_node(0, "shell", false);
    assert!(!unfocused.focused);
    // History and status nodes.
    let history = describe_history(true, 12, None);
    assert_eq!(history.role, A11yRole::ListBox);
    assert!(history.name.contains("12 items"));
    let disabled = describe_history(true, 0, Some("history is disabled in config"));
    assert_eq!(disabled.role, A11yRole::Status);
    assert!(disabled.name.contains("disabled"));
    let closed = describe_history(false, 0, None);
    assert!(closed.name.contains("closed"));
    let status = status_node("memory pressure: high");
    assert_eq!(status.role, A11yRole::Status);
    assert!(status.name.contains("memory pressure"));
}

#[test]
fn every_theme_palette_meets_wcag_aa_contrast() {
    for theme in [Theme::Dark, Theme::Light, Theme::HighContrast] {
        let p = palette(theme);
        let fg_ratio = contrast_ratio(p.fg, p.bg);
        let accent_ratio = contrast_ratio(p.accent, p.bg);
        assert!(
            meets_wcag_aa(fg_ratio),
            "{theme:?} fg/bg contrast {fg_ratio:.2} below 4.5"
        );
        assert!(
            meets_wcag_aa(accent_ratio),
            "{theme:?} accent/bg contrast {accent_ratio:.2} below 4.5"
        );
        assert!(palette_meets_aa(theme));
    }
    // High contrast is strictly black on white (21:1 for fg).
    let hc = palette(Theme::HighContrast);
    assert_eq!(hc.bg, (0, 0, 0));
    assert_eq!(hc.fg, (255, 255, 255));
    assert!((contrast_ratio(hc.fg, hc.bg) - 21.0).abs() < 0.01);
    // Theme names round-trip through config.
    assert_eq!(Theme::from_name("dark"), Theme::Dark);
    assert_eq!(Theme::from_name("light"), Theme::Light);
    assert_eq!(Theme::from_name("high-contrast"), Theme::HighContrast);
    assert_eq!(Theme::from_name("high_contrast"), Theme::HighContrast);
    assert_eq!(Theme::from_name("unknown"), Theme::Dark);
    assert_eq!(Theme::HighContrast.name(), "high-contrast");
}

#[test]
fn keyboard_only_action_map_covers_every_documented_action() {
    let actions = keyboard_actions();
    let names: Vec<&str> = actions.iter().map(|(name, _)| *name).collect();
    for required in [
        "New tab",
        "Split right",
        "Split down",
        "Close pane",
        "Next pane",
        "Previous pane",
        "Directional focus",
        "Scroll back (page)",
        "Scroll forward (page)",
        "Select all",
        "Copy selection",
        "Clear selection",
        "Paste",
        "History picker",
        "History navigate",
        "History preview",
        "Equalize splits",
        "Zoom pane",
        "Save layout",
    ] {
        assert!(
            names.contains(&required),
            "missing keyboard action {required}"
        );
    }
    // Every entry carries a keybinding string.
    for (name, keys) in &actions {
        assert!(!keys.is_empty(), "{name} has no keybinding");
    }
    // The keybindings user guide documents every keybinding.
    let guide = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/user-guide/keybindings.md"),
    )
    .unwrap();
    for needle in [
        "Ctrl+Shift+T",
        "Ctrl+Shift+D",
        "Ctrl+Shift+S",
        "Ctrl+Shift+W",
        "Ctrl+Shift+N",
        "Ctrl+Shift+P",
        "Ctrl+Shift+H",
        "Ctrl+Shift+A",
        "Ctrl+Shift+C",
        "Ctrl+Shift+E",
        "Ctrl+Shift+Z",
        "Ctrl+Shift+O",
        "Ctrl+Shift+B",
        "Ctrl+Shift+X",
        "PageUp",
        "PageDown",
        "Escape",
    ] {
        assert!(guide.contains(needle), "keybindings guide missing {needle}");
    }
}

#[test]
fn accessibility_documentation_exists_and_links() {
    let doc = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/accessibility.md"),
    )
    .expect("docs/accessibility.md exists");
    for needle in [
        "Keyboard-only",
        "VoiceOver",
        "AT-SPI2",
        "High contrast",
        "WCAG",
        "Known limits",
    ] {
        assert!(doc.contains(needle), "accessibility.md missing {needle}");
    }
    let readme = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/README.md"),
    )
    .unwrap();
    assert!(
        readme.contains("accessibility.md"),
        "docs index links accessibility.md"
    );
}
