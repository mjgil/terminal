// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Accessibility model (task 50): accessible names/roles for tabs, panes,
//! focus, selection, history sections and status/notifications, theme
//! palettes (dark, light, high contrast) with WCAG contrast helpers, and the
//! keyboard-only action map. The egui front-end can expose these names/roles
//! to AT-SPI2 (Linux) and VoiceOver (macOS); the pure model is unit-testable
//! without a display server.

/// Accessibility role used for exposed nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum A11yRole {
    TabList,
    Tab,
    Group,
    Pane,
    Text,
    ListBox,
    ListItem,
    Status,
    Dialog,
    Button,
}

impl A11yRole {
    /// AT-friendly role name.
    pub fn as_str(self) -> &'static str {
        match self {
            A11yRole::TabList => "tablist",
            A11yRole::Tab => "tab",
            A11yRole::Group => "group",
            A11yRole::Pane => "pane",
            A11yRole::Text => "text",
            A11yRole::ListBox => "listbox",
            A11yRole::ListItem => "listitem",
            A11yRole::Status => "status",
            A11yRole::Dialog => "dialog",
            A11yRole::Button => "button",
        }
    }
}

/// One exposed accessibility node (name, role, state).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11yNode {
    pub role: A11yRole,
    pub name: String,
    pub focused: bool,
    pub selected: bool,
}

impl A11yNode {
    /// Build a node.
    pub fn new(role: A11yRole, name: impl Into<String>) -> Self {
        Self {
            role,
            name: name.into(),
            focused: false,
            selected: false,
        }
    }

    /// Mark as focused.
    pub fn focused(mut self) -> Self {
        self.focused = true;
        self
    }

    /// Mark as selected.
    pub fn selected(mut self) -> Self {
        self.selected = true;
        self
    }
}

/// Describe the tab bar for assistive technology.
pub fn describe_tabs(titles: &[String], active: usize) -> A11yNode {
    let list: Vec<String> = titles
        .iter()
        .enumerate()
        .map(|(index, title)| {
            if index == active {
                format!("{title} (active)")
            } else {
                title.clone()
            }
        })
        .collect();
    let mut node = A11yNode::new(A11yRole::TabList, format!("Tabs: {}", list.join(", ")));
    node.selected = true;
    node
}

/// Describe one tab node.
pub fn tab_node(index: usize, title: &str, active: bool) -> A11yNode {
    let node = A11yNode::new(A11yRole::Tab, format!("Tab {}: {title}", index + 1));
    if active {
        node.selected().focused()
    } else {
        node
    }
}

/// Describe the pane group with focus/selection summary.
pub fn describe_panes(
    pane_count: usize,
    focused_index: usize,
    has_selection: bool,
    scrolled: bool,
) -> A11yNode {
    let mut parts = vec![format!("{pane_count} panes")];
    parts.push(format!("pane {} focused", focused_index + 1));
    if has_selection {
        parts.push("selection active".to_string());
    }
    if scrolled {
        parts.push("scrollback scrolled".to_string());
    }
    let mut node = A11yNode::new(A11yRole::Group, format!("Panes: {}", parts.join(", ")));
    node.focused = true;
    node
}

/// Describe one pane node (title + focus).
pub fn pane_node(index: usize, title: &str, focused: bool) -> A11yNode {
    let mut node = A11yNode::new(A11yRole::Pane, format!("Pane {}: {title}", index + 1));
    if focused {
        node.focused = true;
        node.selected = true;
    }
    node
}

/// Describe the history picker sections.
pub fn describe_history(open: bool, item_count: usize, disabled_reason: Option<&str>) -> A11yNode {
    if let Some(reason) = disabled_reason {
        return A11yNode::new(A11yRole::Status, format!("History disabled: {reason}"));
    }
    if open {
        A11yNode::new(
            A11yRole::ListBox,
            format!("History picker: {item_count} items"),
        )
        .focused()
    } else {
        A11yNode::new(A11yRole::ListBox, "History picker closed")
    }
}

/// Describe a status/notification line (memory pressure, close confirm,
/// failed pane).
pub fn status_node(message: &str) -> A11yNode {
    A11yNode::new(A11yRole::Status, message)
}

/// Theme choice for the front-end (profile `theme`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
    HighContrast,
}

impl Theme {
    /// Resolve a profile `theme` name (unknown names fall back to Dark).
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "light" => Theme::Light,
            "high-contrast" | "high_contrast" | "highcontrast" => Theme::HighContrast,
            _ => Theme::Dark,
        }
    }

    /// Theme name written in config.
    pub fn name(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::HighContrast => "high-contrast",
        }
    }
}

/// RGB palette for a theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub fg: (u8, u8, u8),
    pub bg: (u8, u8, u8),
    pub accent: (u8, u8, u8),
}

/// Palette for a theme. High contrast uses black background, white text and
/// yellow accent for maximum contrast.
pub fn palette(theme: Theme) -> Palette {
    match theme {
        Theme::Dark => Palette {
            fg: (220, 220, 220),
            bg: (18, 20, 24),
            accent: (96, 165, 250),
        },
        Theme::Light => Palette {
            fg: (24, 26, 32),
            bg: (248, 248, 250),
            accent: (30, 100, 200),
        },
        Theme::HighContrast => Palette {
            fg: (255, 255, 255),
            bg: (0, 0, 0),
            accent: (255, 255, 0),
        },
    }
}

fn channel_luminance(value: u8) -> f32 {
    let c = f32::from(value) / 255.0;
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Relative luminance per WCAG 2.x.
pub fn relative_luminance(rgb: (u8, u8, u8)) -> f32 {
    0.2126 * channel_luminance(rgb.0)
        + 0.7152 * channel_luminance(rgb.1)
        + 0.0722 * channel_luminance(rgb.2)
}

/// WCAG contrast ratio between two colours (1.0..=21.0).
pub fn contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (light, dark) = if la >= lb { (la, lb) } else { (lb, la) };
    (light + 0.05) / (dark + 0.05)
}

/// Whether a contrast ratio meets WCAG AA for normal text (≥ 4.5:1).
pub fn meets_wcag_aa(ratio: f32) -> bool {
    ratio >= 4.5
}

/// Whether a palette's text/background and accent/background meet WCAG AA.
pub fn palette_meets_aa(theme: Theme) -> bool {
    let p = palette(theme);
    meets_wcag_aa(contrast_ratio(p.fg, p.bg)) && meets_wcag_aa(contrast_ratio(p.accent, p.bg))
}

/// Keyboard-only action map: every user action reachable without a mouse.
/// Returns `(action name, default keybinding, docs anchor)`.
pub fn keyboard_actions() -> Vec<(&'static str, &'static str)> {
    vec![
        ("New tab", "Ctrl+Shift+T"),
        ("Split right", "Ctrl+Shift+D"),
        ("Split down", "Ctrl+Shift+S"),
        ("Close pane", "Ctrl+Shift+W"),
        ("Next pane", "Ctrl+Shift+N"),
        ("Previous pane", "Ctrl+Shift+P"),
        ("Directional focus", "Ctrl+Shift+Arrow keys"),
        ("Next tab", "Ctrl+Shift+Tab"),
        ("Scroll back (page)", "PageUp while scrolled"),
        ("Scroll forward (page)", "PageDown while scrolled"),
        ("Oldest line", "Ctrl+Shift+Home"),
        ("Live tail", "Ctrl+Shift+End"),
        ("Select all", "Ctrl+Shift+A (Cmd+A on macOS)"),
        ("Copy selection", "Ctrl+Shift+C (Cmd+C on macOS)"),
        ("Clear selection", "Escape"),
        ("Paste", "Cmd+V on macOS / paste event"),
        ("History picker", "Ctrl+Shift+H"),
        ("History navigate", "Up/Down"),
        ("History preview", "Enter"),
        ("Equalize splits", "Ctrl+Shift+E"),
        ("Zoom pane", "Ctrl+Shift+Z"),
        ("Grow pane", "Ctrl+Shift+="),
        ("Shrink pane", "Ctrl+Shift+-"),
        ("Swap pane", "Ctrl+Shift+O"),
        ("Move tab left/right", "Ctrl+Shift+, / Ctrl+Shift+."),
        ("Broadcast input", "Ctrl+Shift+B"),
        ("Exclude pane from broadcast", "Ctrl+Shift+X"),
        ("Save layout", "Menu: Save Layout..."),
        (
            "History per-pane nav",
            "Alt+Up / Alt+Down (when pane_nav enabled)",
        ),
        ("Help/version", "--help / --version"),
    ]
}
