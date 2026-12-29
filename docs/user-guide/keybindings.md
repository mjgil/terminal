# Keybindings and actions

Status: **Draft** (active defaults; verified against the release binary in
task 53) · Last updated: 2026-12-26  
Related: [multipane spec](../spec-multipane.md) · [architecture](../architecture.md) ·
[documentation plan](../documentation-plan.md)

Defaults follow MP-9/§5 of the multipane spec: `Ctrl+Shift+...` on Linux and
`Cmd+...` on macOS for app-level actions. Native macOS copy/paste
(`Cmd+C`/`Cmd+V`) and select-all (`Cmd+A`) are wired alongside the
`Ctrl+Shift` bindings below and the menu buttons; every action is reachable
from the keyboard (see [accessibility](../accessibility.md)) and the menu bar
exposes the same actions on both platforms.

## App actions (v1, task 10)

| Action | Linux key | Menu button | Effect |
| --- | --- | --- | --- |
| New tab | `Ctrl+Shift+T` | `+ Tab` | Open a single-pane tab focused on a fresh pane |
| Split right | `Ctrl+Shift+D` | `Split Right` | Replace the focused pane with a horizontal split (`SplitAction::Right` → `SplitAxis::Horizontal`), focus the new pane |
| Split down | `Ctrl+Shift+S` | `Split Down` | Replace the focused pane with a vertical split (`SplitAction::Down` → `SplitAxis::Vertical`), focus the new pane |
| Close pane | `Ctrl+Shift+W` | `Close Pane` | Close the focused pane; collapse its parent; last pane closes the tab |
| Next tab | `Ctrl+Shift+Tab` | — | Cycle to the next tab |
| Select tab | click tab segment | — | Switch the active tab |
| Focus pane | click pane | — | Move focus to the clicked pane (accent border moves) |

## Terminal input (forwarded to the focused pane)

Printable text, Enter (`CR`), Backspace (`0x7f`), Tab, Escape, arrows (honoring
DECCKM `?1` via `Terminal::arrow_key`), Home/End, Delete, PageUp/PageDown,
and `Ctrl+A..Z`. DSR/CPR replies from the core are written back to the focused
pane's PTY.

## Scrollback (MP-8, task 11)

| Action | Input | Effect |
| --- | --- | --- |
| Scroll up (older) | mouse wheel up over a pane | Move that pane's viewport offset up by `WHEEL_LINES` (3); no PTY write, no resize |
| Scroll down (newer) | mouse wheel down over a pane | Move the viewport towards the live tail; reaching 0 resumes follow-tail |
| Page up | `PageUp` while scrolled | Page back `PAGE_LINES` (12) rows (not sent to the PTY while scrolled) |
| Page down | `PageDown` while scrolled | Page forward; reaching the tail resumes follow-tail |
| Oldest line | `Ctrl+Shift+Home` | Jump to the oldest retained line |
| Live tail | `Ctrl+Shift+End` or typing | Return the viewport to the live grid |
| Scroll indicator | right edge of a scrolled pane | Accent thumb fraction = offset / retained lines |

When the pane is scrolled, the pane rect paints the compact `ScrollbackRing`
window at the per-pane offset instead of the live grid.

## Focus and routing (task 12)

| Action | Input | Effect |
| --- | --- | --- |
| Focus pane | click a pane | Click focuses the pane (hit-tested by pane rect) |
| Directional focus | `Ctrl+Shift+Arrow` | Move focus to the nearest pane in that direction (ties: closer then layout order) |
| Next pane | `Ctrl+Shift+N` / `Next Pane` button | Cycle forward in layout order (wrap configurable, on by default) |
| Previous pane | `Ctrl+Shift+P` / `Prev Pane` button | Cycle backward in layout order |
| Wheel over a pane | wheel | Scrolls that pane's scrollback unless its app is mouse-reporting, then the wheel event is sent to that pane's PTY |
| Hover focus | config `focus_follows_mouse` (off by default) | Pointer hover focuses the pane when enabled |

Keyboard input is always routed only to the focused pane.

## Paste, IME and titles (task 13)

- Paste (`Event::Paste`) goes to the focused pane; when the pane's app has
  enabled bracketed paste (`?2004`) the text is wrapped in
  `ESC[200~`…`ESC[201~`, and it is bounded by `clipboard_max_bytes`.
- IME preedit is displayed locally (never sent to the PTY) and committed to
  the focused pane; switching focus or closing the pane cancels the
  composition.
- OSC 0/2 titles update the pane/tab title after control-character stripping
  and a 256-character truncation; a user-pinned title overrides OSC titles.
- OSC 8 hyperlinks show their destination in the status line on hover and open
  only on a modified click or context-menu action, with the `http`/`https`/
  `mailto` allowlist (see [security-privacy](../security-privacy.md)).

## Selection and copy/paste (task 14, MP-9)

| Action | Input | Effect |
| --- | --- | --- |
| Cell selection | mouse drag inside a pane | Select a cell range (one pane only) |
| Word selection | double-click | Select the word at the pointer (alphanumeric/`_` run) |
| Line selection | triple-click | Select the whole row |
| Select all | `Cmd+A` (macOS) / `Ctrl+Shift+A` | Select the whole focused pane grid |
| Copy | `Cmd+C` (macOS) / `Ctrl+Shift+C` | Copy the selection as plain text (trailing spaces trimmed, ≤ 1 MiB) to the system clipboard (and primary on Linux) |
| Paste | `Cmd+V` (macOS) / paste event | Insert into the focused pane; bracketed-paste framed when `?2004` is active |
| Clear selection | click, `Escape`, resize, pane close | Selection is cleared |

## Pane lifecycle (task 15)

- A spawn failure (bad `SHELL`, missing cwd, PTY error) leaves the tree intact
  and shows a `Failed` pane with the message and a Retry action; Retry
  re-spawns in place.
- A missing starting cwd falls back to the parent pane's cwd, then `$HOME`,
  with a visible warning.
- A shell exit keeps the pane visible with an exit banner offering Restart
  (re-spawn in the recorded cwd) and Close.
- Closing a pane with a running child or foreground command asks for
  confirmation (skipped when `confirm_close = false`); closing the last pane
  closes its tab; closing the focused pane moves focus to the nearest sibling.
- New splits inherit the focused pane's cwd unless an explicit starting
  location is given; `ssh://` locations are rejected in v1.
- Duplicate-tab is a v1.1 feature and is reported as unsupported in v1.

## Resize and zoom (task 16)

| Action | Input | Effect |
| --- | --- | --- |
| Drag divider | drag a split divider (≥4 px hit area) | Update the split ratio, clamped to 0.05..0.95 and to pane minimums (20×3) |
| Equalize | `Ctrl+Shift+E` / `Equalize` button | Set every split ratio in the tab to 0.5 |
| Zoom/unzoom | `Ctrl+Shift+Z` / `Zoom` button | Render only the focused pane filling the tab, resizing its grid and PTY (`TIOCSWINSZ`) to the full container; toggle again to restore |
| Grow focused pane | `Ctrl+Shift+=` | Increase the focused pane's share against the nearest divider by 5 % |
| Shrink focused pane | `Ctrl+Shift+-` | Decrease the share by 5 % |
| Tiny container | — | Panes keep ≥1×1 with a "pane too small" hint; no panic |

Note: zooming deliberately resizes the pane's grid and PTY, so running TUIs
(`vim`, `less`, `tmux`) may reflow on zoom and unzoom.

## Broadcast input (task 17)

| Action | Input | Effect |
| --- | --- | --- |
| Toggle broadcast | `Ctrl+Shift+B` | Send keyboard input bytes to every pane in the active tab except excluded panes (off by default; resets on tab change) |
| Exclude focused pane | `Ctrl+Shift+X` | Toggle the focused pane's exclusion from broadcast |
| Indicator | status/tab bar | Shows broadcast active with the excluded-pane count |

Tab-wide broadcast is the v1 scope; named broadcast groups are v1.1.

## Swap and tab reorder (task 18)

| Action | Input | Effect |
| --- | --- | --- |
| Swap pane | `Ctrl+Shift+O` | Swap the focused pane with the next pane in layout order (pane state, history and PTY stay with the pane; rects change) |
| Move tab left | `Ctrl+Shift+,` | Reorder the active tab one position left and keep it active |
| Move tab right | `Ctrl+Shift+.` | Reorder the active tab one position right |

Moving a pane to a new tab or window is planned for v1.1 and has no enabled v1
action.

## History (task 28)

| Action | Input | Effect |
| --- | --- | --- |
| Open history picker | `Ctrl+Shift+H` | Toggle the history search overlay (sections: This pane, Current session groups, Earlier) |
| Navigate results | `Up` / `Down` | Move the selection (wrapping) |
| Open selection | `Enter` | Preview the selected entry (Copy / Insert / Jump) |
| Change scope | scope toggle in the picker | Cycle pane-grouped → scope-flat → global recency |
| Preview actions | click a result / `Enter` | Preview overlay: Copy, Insert into active pane (no send), Jump to pane; Send requires confirmation |
| Per-pane history nav | `Alt+Up` / `Alt+Down` (only when `history.pane_nav = true`, default off) | Walk that pane's command history at an idle prompt; when off the keys go to the shell unchanged |

See [history-search.md](history-search.md).

## Roadmap

- `Cmd` equivalents on macOS, directional focus navigation (MP-4/§3.3),
  scrollback paging keys (MP-8), selection/copy/paste (MP-9), layout and
  history actions — tracked in [task list](../task-list-2026-12-26-r2.md).
