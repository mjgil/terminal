# Spec: multi-pane terminal (iTerm2 + Terminator style)

Status: **Draft** (accepted direction) · Last updated: 2026-12-26  
Related: [Architecture](architecture.md) · [History index](spec-history-index.md) ·
[Layouts and profiles](spec-layouts-and-profiles.md) ·
[Memory budget](spec-memory-budget.md)

---

## 1. Problem and non-goals

The current app owns exactly one `Terminal` + one `Session` + one full-window grid
(`apps/terminal`). Users want iTerm2/Terminator-like multi-pane usage: tabs,
horizontal/vertical splits, resizable panes, focus management, pane zoom, close
rules, and the ability to save/restore arrangements.

**Goals**
- One OS window contains one or more **tabs**; each tab contains a **pane tree**
  of one or more terminal panes rendered simultaneously.
- Every pane has its own PTY, `terminal-core` state, history stream and input
  focus context.
- Tabs and panes can be created, closed, resized, focused, zoomed, moved/swapped
  and saved as layouts (see [spec-layouts-and-profiles.md](spec-layouts-and-profiles.md)).
- Behavior familiar from iTerm2 (tabs, splits, maximize pane, profiles) and
  Terminator (horizontal/vertical splits, broadcast input, saved layouts).

**Non-goals (v1)**
- Floating/detached panes, tear-off tabs, multi-window arrangements spanning
  screens (future).
- Remote/multi-user collaborative pane control (future).
- A full tiling window manager: tiling here is within a tab's pane tree only.
- Pixel-perfect clone of iTerm2/Terminator keymaps; defaults are documented and
  configurable.

---

## 2. Model

```text
Window
  └── Tab (workspace)  ── session_scope for history ordering
        └── PaneTree (binary split tree)
              ├── Leaf(PaneId)                    one terminal pane
              └── Split { axis, ratio, [left/top, right/bottom] }
```

Terminology and identity:

| Term | Meaning |
| --- | --- |
| **Window** | OS window containing a tab bar and one active tab. |
| **Tab** | A workspace with a title, a single pane tree, and a history `session_id`. |
| **Session** (history) | The active tab/workspace; used by the history index default ordering. Configurable to window scope if needed (`history.session_scope = "tab" | "window"`, default `tab`). |
| **Pane** | Leaf of the pane tree. Owns: `PaneId` (stable, unique within the app run and persisted for history), `Terminal` + scrollback, `Session` (PTY), input focus, title, cwd, profile name, notification/bell state, history stream. |
| **PaneTree** | Binary tree of `Leaf` and `Split { axis: Horizontal | Vertical, ratio: f32 (0,1), first, second }`. |
| **Split axis** | `Horizontal` = side-by-side (vertical divider, iTerm “Split Vertically”); `Vertical` = stacked (horizontal divider, iTerm “Split Horizontally”). Define once in code and docs; label UI with familiar names. |

Requirements:

- **MP-1** Stable IDs: every pane has an opaque `PaneId` (monotonic/UUID) that
  persists for its lifetime and is recorded in history entries; closing a pane
  retires the ID and never reuses it in the same process.
- **MP-2** One PTY per pane; no two panes share a PTY, session, reader channel
  or input target.
- **MP-3** Every tab has exactly one root node; every split has exactly two
  children; ratios are clamped to `[MIN_RATIO, 1-MIN_RATIO]` with `MIN_RATIO`
  chosen so a pane can hold at least `MIN_COLS=1` column and `MIN_ROWS=1` row
  (UI minimum practical size `MIN_PANE_COLS=20`, `MIN_PANE_ROWS=3`).
- **MP-4** Focus is always exactly one pane (or "no focus" only while a modal
  dialog owns input). Closing the focused pane moves focus to its nearest
  sibling/ancestor leaf; closing the last pane closes the tab.
- **MP-5** Every leaf's grid size equals its pixel rect divided by cell metrics
  (subject to min 1×1), and any grid size change calls `Terminal::resize` and
  `Session::resize` (`TIOCSWINSZ`) for that pane only.

---

## 3. Operations and behaviour

### 3.1 Create

| Operation | Behaviour | Default |
| --- | --- | --- |
| New tab | Create tab with one pane; spawn in `$SHELL` (existing behaviour) with starting location: inherit active pane cwd when invoked from a tab, else `$HOME`; or explicit path from CLI/layout. | enabled |
| Split pane (horizontal/vertical) | Replace focused leaf with `Split { axis, ratio: 0.5 }` whose children are the existing pane (preserved state) and a new pane. New pane gets 50 % of the leaf area; focusing moves to the new pane. The new pane inherits the focused pane's cwd and profile unless configured otherwise. | split actions |
| Duplicate tab | New tab with same pane tree shape and starting locations but fresh panes; commands are not re-run unless the tab came from a saved layout that declares commands. | v1.1 |

**Spawn failure** (shell path missing, PTY error, cwd missing): do not corrupt the
tree. Insert a pane in an explicit `Failed { message, retry }` state showing the
error text; the rest of the tab keeps running. Retry re-attempts the spawn in
place. A missing starting `cwd` falls back to the parent pane’s cwd/`$HOME` with
a visible one-line warning and still spawns the shell.

### 3.2 Close

- **Close pane**: send SIGHUP/kill child (existing `Session::drop` behavior),
  remove leaf and collapse its parent split so the sibling occupies the space.
  Focus moves per MP-4.
- **Close tab**: confirm if any pane has a running child or a foreground command
  (`child` alive / exit status unknown) unless `confirm_close = false`. Closing a
  tab drops every pane (PTY, memory) and closes their history live streams.
- **Close window / quit app**: per-tab confirmation summary (count of panes with
  running children); on confirm, close all sessions and flush history/index
  within the shutdown budget (`shutdown_flush_ms`, default 500).
- **Exit of a shell process**: pane remains visible with exit status; a banner
  offers “Restart shell” / “Close pane”; no automatic respawn unless
  `restart_on_exit = true` (profile setting).

### 3.3 Focus and navigation

- **Focus by click**: clicking anywhere in a pane focuses it for input (unless
  an app is mouse-reporting and captures the click; still focus the pane).
- **Directional focus**: move to the geometrically nearest pane in the requested
  direction (left/right/up/down) using rect centers; ties break by smaller
  distance then tree order; wrap disabled by default (`focus_wrap = false`).
- **Next/previous pane**: cycle leaves in depth-first left-to-right, top-to-bottom
  order; wrap on.
- **Focus presentation**: active pane has a visible border/accent; inactive panes
  show normal border. Title bar/status shows active pane index and title.
- **Mouse hover focus**: off by default; `focus_follows_mouse = false`.

### 3.4 Resize and zoom

- **Divider drag**: dragging a split divider changes its `ratio`; the subtree
  rect is recomputed; each affected leaf gets `Terminal::resize` + PTY
  `TIOCSWINSZ`. Divider hit area ≥ 4 px, cursor changes on hover.
- **Keyboard resize**: optional resize mode/action (e.g., grow/shrink focused pane
  against the nearest divider along an axis by a step of 5 % or one cell);
  bound to configurable keys.
- **Equalize**: set all split ratios in the tab (or the targeted subtree) to 0.5.
- **Zoom/maximize pane**: temporarily render only the focused pane filling the
  tab rect (its grid resizes to the full tab size, PTY resized); toggling restores
  the tree and each pane’s previous rect and grid/PTY size. Only one zoomed pane
  per tab. Closing or moving focus while zoomed exits zoom first.
- **Minimum sizes**: clamp drags/ratios so leaves stay ≥ practical minimum; if
  the tab is too small for its tree, render clipped panes with a visible
  “pane too small” hint rather than panic or zero-sized grids.

### 3.5 Move/swap/arrange

- **Swap panes**: exchange two leaves’ positions in the tree (preserving each
  pane’s state, history, PTY; only their rects change) via drag-and-drop onto
  another pane’s edge/center or a command.
- **Move pane to new tab/window**: future/v1.1; document the placeholder action
  if shown in menus.
- **Tab reorder**: drag tabs in the tab bar; keyboard move-tab-left/right.
- **Broadcast input** (Terminator-like): optional `broadcast to all panes in tab`
  toggle (`Ctrl/Cmd+Shift+B` default); when on, keyboard input bytes are written
  to every pane in the active tab except panes marked “excluded”; a persistent
  indicator shows broadcast is active; off by default and reset on tab change.

### 3.6 Input routing

- Keyboard events go only to the focused pane; mouse wheel goes to the pane under
  the pointer (with modifier rules documented in config); clipboard paste goes to
  the focused pane.
- IME composition events are routed to the focused pane; switching focus cancels
  an in-progress composition safely.
- Text flow control (`Ctrl+S`/`Ctrl+Q`) is per-pane PTY, unchanged.

---

## 4. Data flow and thread model

```text
Tab -> PaneTree layout (rects)
        for each active pane:
          PTY reader thread -> bounded channel -> drain (per frame, capped bytes)
             -> terminal-core Terminal::feed_bytes
             -> history recorder (pane_id, lines/commands)
             -> paintable grid snapshot -> GPU/egui renderer (per pane rect)
          UI input -> focused pane Session::write (or broadcast set)
```

- **MP-6** PTY output for each pane is delivered through a **bounded** channel;
  the drain loop caps bytes processed per frame (see [spec-memory-budget.md](spec-memory-budget.md),
  MEM-3) so a noisy pane cannot starve input or grow memory.
- **MP-7** A slow/blocked pane must not block others: reading is per-pane
  (thread or shared poller); rendering iterates panes independently; history
  indexing is enqueued asynchronously and never blocks the PTY reader.

---

## 5. Keyboard/mouse defaults (configurable)

Actions are named in config; defaults are suggestions and must not conflict with
shell/editor shortcuts (`Ctrl+Shift+...` on Linux, `Cmd+...` on macOS).

| Action | macOS default | Linux default |
| --- | --- | --- |
| New tab | `Cmd+T` | `Ctrl+Shift+T` |
| Close pane | `Cmd+W` | `Ctrl+Shift+W` |
| Close tab | `Cmd+Shift+W` | `Ctrl+Shift+Q` |
| Split right (side-by-side) | `Cmd+D` | `Ctrl+Shift+D` |
| Split down (stacked) | `Cmd+Shift+D` | `Ctrl+Shift+E` |
| Focus left/right/up/down | `Cmd+Option+Arrow` | `Ctrl+Shift+Arrow` |
| Next/previous tab | `Cmd+Shift+]` / `[` | `Ctrl+PageDown` / `PageUp` |
| Next/previous pane | `Cmd+]` / `Cmd+[` | `Ctrl+Shift+]` / `[` |
| Zoom/unzoom pane | `Cmd+Shift+Enter` | `Ctrl+Shift+Enter` |
| Equalize panes | menu/palette | `Ctrl+Shift+0` |
| Broadcast input toggle | `Cmd+Shift+B` | `Ctrl+Shift+B` |
| History search | `Cmd+Shift+H` | `Ctrl+Shift+H` |

Shortcut storage and conflict rules live in the config reference (planned); the
spec fixes the action names and semantics. In-app settings/palette must expose
every action.

---

## 6. iTerm2 / Terminator parity matrix

Legend: **v1** = required for first pane release; **v1.1** = follow-up; **no** =
out of scope.

| Feature | iTerm2 | Terminator | terminal (planned) |
| --- | --- | --- | --- |
| Tabs | yes | yes (notebook/tabs) | **v1** |
| Horizontal/vertical split | yes | yes | **v1** |
| Split by dragging / menu | yes | yes | **v1** (menu + shortcuts; drag-pane v1.1) |
| Focus directional/nav | yes | yes | **v1** |
| Resize dividers by mouse | yes | yes | **v1** |
| Zoom/maximize pane | yes | yes (maximise) | **v1** |
| Equalize splits | yes (menu) | yes (layout) | **v1** |
| Broadcast input to panes | yes | yes (broadcast groups) | **v1** (tab-wide toggle) |
| Saved window/tab arrangements | yes (restore) | yes (saved layouts) | **v1** ([spec-layouts-and-profiles.md](spec-layouts-and-profiles.md)) |
| Profiles per pane | yes | yes | **v1** |
| Working-directory inheritance | yes | yes | **v1** |
| Pane title/status customization | yes | yes | **v1** (title from OSC + profile) |
| Tab colors / badges | yes | limited | **v1.1** |
| Drag tab out to new window | yes | yes | **v1.1** |
| Split pane drag/drop move | yes | yes | **v1.1** |
| Swap/move panes | partial | yes | **v1.1** |
| Synchronized panes/remote sessions | iTerm toolbar | — | out of scope |
| Floating panes | no | no (tabs + splits) | no |
| Windows/other OS | yes | yes | out of scope (macOS + Linux per project) |

---

## 7. Persistence hooks

- Pane/tab IDs and layout structure are serializable to the layout schema
  ([spec-layouts-and-profiles.md](spec-layouts-and-profiles.md)).
- Live history streams are tagged with `pane_id` and `session_id` per
  [spec-history-index.md](spec-history-index.md).
- On app quit/crash: layout state may be autosaved for restore if configured
  (`restore_last_session = false` default); crash save is best-effort and must
  not block exit.

---

## 8. Failure modes and invariants

| Situation | Required behaviour |
| --- | --- |
| PTY spawn fails | failed pane leaf with retry; tree remains valid (MP-3) |
| cwd missing | warn, fall back to parent cwd or `$HOME`, spawn shell |
| Child exits | pane shows exit status + restart/close; tree/focus unchanged |
| Resize to tiny window | clamps grid to ≥1×1; panes below minimum show hint; ratios remain valid |
| OOM/low memory | never panic; degrade per [spec-memory-budget.md](spec-memory-budget.md); closing a pane must release its PTY, thread, grid, scrollback |
| Rapid split/close cycles | no leaked threads/channels/PTY fds; focus always valid (MP-4); tests repeat 1000 cycles |
| Corrupt layout | reject layout with message; do not start a partial window unless `--allow-partial` |
| Focused pane closes during broadcast | remove it from broadcast set; keep indicator accurate |

---

## 9. Memory notes (summary)

- Per-pane state is the dominant cost; every pane obeys the per-pane scrollback
  and grid budget and a pane close must return memory to baseline.
- Thread/stack count grows with panes; budget stacks and prefer smaller stack
  sizes or a shared poller (see MEM-4 in [spec-memory-budget.md](spec-memory-budget.md)).
- Pane tree rendering must not clone per-pane grids per frame (borrow rows /
  iterate cells directly); avoid per-frame `Vec<String>` allocations.
- Broadcast input clones key bytes once, not per pane per keystroke beyond the
  small write buffers.

---

## 10. Test plan

**Layout math (unit)**
- MP-3: random split trees + random container sizes → every leaf rect ≥ min or
  clamped, sum of sibling rects equals parent rect (within rounding), ratios
  clamped.
- MP-5: after resize/zoom/unzoom, each leaf grid matches rect-derived size and
  `Session::resize` called exactly for changed panes.

**Tree operations (unit)**
- MP-1/MP-2: split preserves existing pane state/PTY; close collapses parent;
  close focused leaf updates focus; closing last pane emits tab-close; no reused IDs.
- Swap/move (when implemented) preserves state, updates rects, keeps focus valid.

**Integration**
- Spawn 8 panes in one tab, run distinct output/input per pane, verify isolation
  (typing in focused pane reaches only that PTY; broadcast reaches the set).
- PTY resize propagation: run `stty size`/`tput cols` per pane after divider drag
  and zoom.
- Spawn failure (bad `SHELL`/cwd) shows failed pane and retry works.
- Repeated 500 split/close cycles: fd/thread/memory baseline check.

**Parity smoke (manual, release checklist)**
- iTerm2/Terminator scenarios: split both directions, 4-pane grid, drag resize,
  zoom, tab switch, broadcast, save/restore layout, close confirmations.

**Requirement coverage**
- Each MP-n requirement maps to at least one automated test (except visual
  appearance items checked manually).

---

## 11. Open questions

1. **Session definition for history ordering**: default `session = active tab`;
   should window scope be the default instead? (Current default: tab, configurable.)
2. **Close-pane confirmation**: confirm only when a foreground command is running
   (process group not the shell)? Default: confirm if child alive and not idle
   prompt; implement via shell integration when available, else process check.
3. **Broadcast scope**: tab-wide toggle vs named broadcast groups (Terminator
   style). v1: tab-wide toggle + per-pane exclude flag; groups in v1.1.
4. **Minimum pane size**: exact pixel/min-col thresholds to finalise with font
   metrics; proposed `20 cols × 3 rows`.
5. **Split axis naming in UI**: use iTerm’s “Split Vertically/Horizontally”
   wording or “Split Right/Down”? Proposed: menu says “Split Right” / “Split Down”
   and config uses `axis = "horizontal" | "vertical"`.
