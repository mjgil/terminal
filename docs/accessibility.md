# Accessibility

Status: **Draft** (v1 behavior implemented; VoiceOver/AT-SPI2 manual checks
deferred to a workstation with a display server, task 55) · Last updated: 2026-12-26  
Related: [keybindings](user-guide/keybindings.md) · [multipane spec](spec-multipane.md) ·
[memory budget](spec-memory-budget.md) · [docs index](README.md)

## Keyboard-only flows

Every action is reachable from the keyboard; the full action map lives in
`apps/terminal/src/a11y.rs` (`keyboard_actions`) and is documented in
[keybindings.md](user-guide/keybindings.md):

1. **Tabs/panes**: `Ctrl+Shift+T` new tab, `Ctrl+Shift+D`/`Ctrl+Shift+S` split
   right/down, `Ctrl+Shift+W` close pane, `Ctrl+Shift+N`/`Ctrl+Shift+P`
   next/prev pane, `Ctrl+Shift+Arrows` directional focus, `Ctrl+Shift+Tab`
   next tab, `Ctrl+Shift+O` swap pane, `Ctrl+Shift+,`/`.` move tab.
2. **Focus/zoom/layout**: `Ctrl+Shift+E` equalize, `Ctrl+Shift+Z` zoom,
   `Ctrl+Shift+=`/`-` grow/shrink, `Save Layout...` menu action (dialog options
   reachable by keyboard).
3. **Scrollback**: wheel, `PageUp`/`PageDown` while scrolled,
   `Ctrl+Shift+Home`/`End`, typing returns to the live tail.
4. **Selection/copy/paste**: mouse drag/double/triple click or
   `Ctrl+Shift+A` select-all, `Ctrl+Shift+C` copy, `Escape` clears; paste via
   the paste event/menu. The focused pane shows the selection state.
5. **History**: `Ctrl+Shift+H` opens the picker, type to filter, `Up`/`Down`
   move (wrapping), `Enter` opens the preview (Copy/Insert/Jump; Send requires
   confirmation), `Alt+Up`/`Alt+Down` per-pane navigation when
   `history.pane_nav` is enabled (off by default).
6. **Memory/status**: `terminal --memory-report [--json]` is a headless
   keyboard-only diagnostic; pressure transitions show a one-line status
   banner (MEM-14).

## Assistive-technology exposure (AT-SPI2 / VoiceOver)

`apps/terminal/src/a11y.rs` produces the accessible names and roles the
front-end exposes:

| Element | Role | Accessible name |
| --- | --- | --- |
| Tab bar | `tablist` | `Tabs: dev (active), logs` |
| Tab | `tab` | `Tab N: <title>` (selected+focused when active) |
| Pane group | `group` | `Panes: 4 panes, pane 3 focused, selection active, scrollback scrolled` |
| Pane | `pane` | `Pane N: <title>` (focused+selected when focused) |
| History picker | `listbox` | `History picker: N items` (or `History disabled: <reason>`) |
| Status/notification | `status` | memory pressure line, close confirmation, failed-pane message |

Focus/selection state is carried on each node (`focused`, `selected`).

## Themes and contrast

`Theme::{Dark, Light, HighContrast}` and `palette(theme)`; profile `theme`
accepts `"dark"`, `"light"` and `"high-contrast"` (unknown names fall back to
dark). Contrast is checked with the WCAG 2.x relative-luminance formula
(`contrast_ratio`); every theme's foreground/background and
accent/background ratios meet WCAG AA (≥ 4.5:1), and high contrast is pure
white on black (21:1) with a yellow accent.

## Manual checklist (macOS VoiceOver / Linux AT-SPI2)

Not runnable in the headless CI sandbox (no display server); record results on
a workstation for task 55:

| Check | How | Expected |
| --- | --- | --- |
| Tab list | VoiceOver/Accerciser on the window | tablist exposes each tab name with the active tab marked |
| Pane focus | Move focus with `Ctrl+Shift+N`/`Arrows` | the focused pane node reports focus/selected |
| Selection | `Ctrl+Shift+A`, `Ctrl+Shift+C` | pane group name reports "selection active"; clipboard receives text |
| History picker | `Ctrl+Shift+H`, type, `Down`, `Enter` | listbox reports item count; preview dialog is reachable by keyboard |
| Status | trigger a memory-pressure line or a close confirmation | status node reads the message; dialog buttons are reachable |
| High contrast | set `theme = "high-contrast"` in `terminal.toml` | black background, white text, yellow accent; ratios ≥ 4.5:1 |

## Known limits

- The current egui painter exposes a custom canvas; native AT-SPI2/VoiceOver
  tree integration for individual terminal cells is not implemented yet — the
  accessible model covers tabs, panes, focus, selection, history sections and
  notifications.
- Screen-reader output of terminal grid text depends on the platform AT
  support for custom canvases.
- High contrast is applied via the theme palette; system-level inverted colors
  are not detected automatically.
