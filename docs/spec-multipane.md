# Spec: multi-pane terminal (iTerm2 + Terminator style)

Status: **Implemented** (spec accepted; implementation complete, see status notes below) · Last updated: 2026-12-26  
Related: [Architecture](architecture.md) · [History index](spec-history-index.md) · [Security and privacy](security-privacy.md) ·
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
  retires the ID and never reuses it in the same process. *(Task 9:
  `apps/terminal/src/pane_tree.rs` `PaneId`/`IdGen`; see
  [ADR-0001](decisions/ADR-0001-pane-tree-model.md).)*
- **MP-2** One PTY per pane; no two panes share a PTY, session, reader channel
  or input target.
- **MP-3** Every tab has exactly one root node; every split has exactly two
  children. Ratios are stored weights in `(0,1)` but the **layout pass is
  minimum-size aware**: compute pixel rects from the container and ratios, then
  enforce each leaf minimum (`MIN_PANE_COLS=20`, `MIN_PANE_ROWS=3`, at least
  1×1 always) by transferring deficit from the sibling subtree’s excess; if the
  whole container cannot satisfy every leaf minimum, keep structural valid
  rects/grids ≥1×1, clip panes that do not fit, and show the “pane too small”
  hint (never panic or oscillate). The distribution algorithm is deterministic
  and must also be stable when the outer window shrinks.
- **MP-4** Focus is always exactly one pane (or "no focus" only while a modal
  dialog owns input). Closing the focused pane moves focus to its nearest
  sibling/ancestor leaf; closing the last pane closes the tab.
- **MP-5** Every leaf's grid size equals its laid-out pixel rect divided by cell
  metrics (subject to min 1×1), and any grid size change calls
  `Terminal::resize` and `Session::resize` (`TIOCSWINSZ`) for that pane only.
- **MP-6** PTY output for each pane is delivered through a **bounded** channel;
  the drain loop caps bytes processed per frame (see [spec-memory-budget.md](spec-memory-budget.md),
  MEM-3) so a noisy pane cannot starve input or grow memory.
- **MP-7** A slow/blocked pane must not block others: reading is per-pane
  (thread or shared poller); rendering iterates panes independently; history
  indexing is enqueued asynchronously and never blocks the PTY reader.
- **MP-8 Scrollback viewport:** each pane renders its scrollback ring with an
  independent scroll offset (`viewport_offset`), wheel/PageUp/PageDown/keyboard
  scrolling, and follow-tail (offset 0 when at bottom/new output depending on
  config). Scrolling never writes bytes to the PTY and never changes the pane’s
  grid/PTY size; resizing or clearing bounds the offset; exiting scrollback
  returns to the live tail.
  *(Task 11: implemented in `apps/terminal/src/scrollback_view.rs`
  (`ScrollbackView`: per-pane offset, `wheel`/`page_up`/`page_down`/
  `scroll_up`/`scroll_down`/`scroll_home`/`scroll_end`, `on_typing`/
  `on_output`/`on_resize` follow-tail rules, `indicator`, `viewport_window`,
  `viewport_rows`; `ScrollEffect` is inert — zero PTY writes, zero resizes)
  and `apps/terminal/src/scrollback_paint.rs` (`paint_scrollback` paints the
  compact ring window and the scroll indicator); tests in
  `apps/terminal/tests/scrollback_viewport.rs`.)*
- **MP-9 Selection, copy/paste and OSC 52:** support cell/word/line selection
  with mouse drag (double-click word, triple-click line) and keyboard selection
  actions; copy selected plain text to system clipboard and primary selection
  (Linux); paste goes to the focused pane and honors bracketed paste when active;
  copy buffer is bounded (≤ `clipboard_max_bytes`, default 1 MiB). OSC 52
  **write** is allowed up to `clipboard_max_bytes` (default 1 MiB) and
  **read/query (`?`) is denied by default**; both configurable
  (`clipboard.osc52_write = "allow" | "deny"`, default `allow`;
  `clipboard.osc52_read = "deny"` default). *(Task 14: selection model in
  `apps/terminal/src/selection.rs` — cell/word/line `SelectionState`,
  `selected_text` with trailing-space trim, `word_at` boundaries,
  `scrollback_selection_text`, `bound_copy` ≤ 1 MiB, `copy_selection` writing
  system + primary via `ClipboardSink`, clear on click/Escape/pane close/resize,
  `Osc52Config`/`Osc52Stats` + `osc52_write`/`osc52_read`; tests in
  `apps/terminal/tests/selection.rs`; app wiring: drag/double/triple-click
  selection, `Ctrl+Shift+C` copy, Escape clears, clipboard write via
  `Osc52Policy`.)* *(Task 13: app bindings in
  `apps/terminal/src/osc_bind.rs` — `paste_bytes` honors `?2004`,
  `Osc52Policy` enforces allow/deny, `ImeState` routes preedit/commit to the
  focused pane and cancels on focus change/pane close; tests in
  `apps/terminal/tests/osc_bind.rs`.)*
- **MP-10 OSC dispatch and window title:** `terminal-core` exposes a bounded,
  per-class OSC dispatch callback to the app for OSC 0/2 (tab/window title,
  sanitized, bounded), OSC 8 hyperlinks, OSC 133 shell-integration marks and
  OSC 52 clipboard. Unknown or over-cap OSC payloads are ignored with counters;
  per-class caps follow MEM-1 in [spec-memory-budget.md](spec-memory-budget.md).
  - **OSC 8 storage model:** each terminal interns hyperlinks in a bounded
    table (`hyperlink_id u32`, URI ≤ 2 KiB, parsed params ≤ 256 B including
    optional `id`, max 4096 entries or 1 MiB total; evict oldest unreferenced
    entries at cap and count drops). Screen/scrollback lines store compact
    spans `(start_col, end_col, hyperlink_id)` in a per-line side list — never
    a full URI per cell. A link applies to cells until an OSC 8 with empty URI
    closes it; spans follow wrapped lines and are cleared on screen clear,
    reset and alternate-screen switch. Unknown params are ignored with a
    counter.
  - **Implementation status (task 6):** the bounded intern table, per-row
    spans, wrap inheritance, clear/reset/alternate-screen clearing, unknown
    param counter and OSC 0/2/133/52 dispatch are implemented in
    `crates/terminal-core/src/osc.rs` (`HyperlinkTable`, `PromptMark`,
    `ClipboardEvent`); click/security policy (open on modified click) is an
    app-layer task.
  - **OSC 8 click/security policy:** links are never auto-opened. Hovering
    underlines the span and shows the destination in the status line; opening
    requires an explicit modified click (`Cmd+click` on macOS, `Ctrl+click` on
    Linux) or the pane context-menu “Open Link”. Only `http`, `https` and
    `mailto` URLs are opened by default; other schemes (`file:`, `javascript:`,
    `data:`, custom) are rejected with a visible message unless
    `hyperlinks.allow_unknown_schemes = true` (default false). URLs containing
    embedded credentials are opened only after an explicit confirmation; control
    characters are stripped before storage/display/opening. The handler uses
    the platform default opener without passing the URI through a shell.

---

## 3. Operations and behaviour

### 3.1 Create

*(Task 15 status: pane/tab lifecycle in `apps/terminal/src/lifecycle.rs` —
`PaneState::{Running, Exited(ShellExit), Failed { message }}`, retry/restart
spawn requests, close confirmations via `Lifecycle::close_decision`,
`ClosePaneOutcome::TabClosed` for the last pane, `fallback_cwd`/`resolve_start`
missing-cwd warnings and `split_start_cwd` inheritance; tests in
`apps/terminal/tests/lifecycle.rs`; app wiring records spawn failures, prompts
via a confirmation window, and removes records on close.)*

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
  *(Task 10: implemented in `apps/terminal/src/pane_render.rs` — tab bar, pane
  pixel rects from the layout tree, `paint_focus_border` accent vs neutral,
  `pane_header` index/title, per-pane grid painting in `app.rs`; tests in
  `apps/terminal/tests/pane_render.rs`; keybindings in
  [user-guide/keybindings.md](user-guide/keybindings.md).)*
- **Mouse hover focus**: off by default; `focus_follows_mouse = false`.
- **Status (task 12):** implemented in `apps/terminal/src/focus.rs` —
  `hit_test`, `directional` (rect centers, tie-break distance then layout
  order), `cycle` (layout order with `FocusConfig::focus_wrap`), `route_key`
  (focused pane only), `route_wheel` (pointer pane; scrollback unless the
  pane's app is mouse-reporting), `hover_focus` (`focus_follows_mouse`, off by
  default); wired into `apps/terminal/src/app.rs` with `Ctrl+Shift+Arrows`
  directional focus, `Ctrl+Shift+N/P` next/prev pane, menu buttons and wheel
  routing; tests in `apps/terminal/tests/focus.rs`.

### 3.4 Resize and zoom

*(Task 16 status: implemented in `apps/terminal/src/resize.rs` — `dividers`
geometry + `hit_divider` (4 px tolerance), `ratio_from_pointer`/`set_ratio`
(clamped 0.05..0.95 with the min-size-aware layout), `equalize`, `keyboard_resize`
(5 % steps), `ZoomState` + `effective_layout` (zoom renders only the focused
pane at full container size so the app resizes its grid and PTY, restoring on
unzoom); tests in `apps/terminal/tests/resize.rs`, including `stty size`
confirmation of zoom/unzoom PTY sizes. App actions: `Ctrl+Shift+E` equalize,
`Ctrl+Shift+Z` zoom, `Ctrl+Shift++/-` keyboard resize, menu buttons. TUI
reflow: `vim`/`less` are not installed in the CI runner, so the TUI reflow
manual check is recorded as not run; the grid/PTY resize contract is covered by
the `stty size` test.)*

- **Divider drag**: dragging a split divider changes its `ratio`; the subtree
  rect is recomputed; each affected leaf gets `Terminal::resize` + PTY
  `TIOCSWINSZ`. Divider hit area ≥ 4 px, cursor changes on hover.
- **Keyboard resize**: optional resize mode/action (e.g., grow/shrink focused pane
  against the nearest divider along an axis by a step of 5 % or one cell);
  bound to configurable keys.
- **Equalize**: set all split ratios in the tab (or the targeted subtree) to 0.5.
- **Zoom/maximize pane**: temporarily render only the focused pane filling the
  tab rect. **This deliberately resizes its grid to the full tab size and sends
  `TIOCSWINSZ` to its PTY** (matching iTerm2/Terminator maximize behaviour);
  toggling restores the tree and each pane’s previous rect and grid/PTY size.
  Consequence: running TUIs (`vim`, `less`, `tmux`, progress UIs) may reflow on
  zoom and unzoom; document this in the user guide and test both directions.
  Only one zoomed pane per tab; closing or moving focus while zoomed exits zoom
  first. (A non-resizing letterbox zoom is a future option, not v1.)
- **Minimum sizes and shrinking containers**: use the minimum-size-aware
  distribution in MP-3, not a split-time clamp alone. Ratios persist as weights;
  on every container resize recompute rects with deficit/excess redistribution
  so leaves stay at or above practical minimum where space allows; when the
  container is too small for all leaves, clip panes with the hint and keep
  grids ≥1×1. Tests must shrink the outer window across the threshold.

### 3.5 Move/swap/arrange

- **Swap panes**: exchange two leaves’ positions in the tree (preserving each
  pane’s state, history, PTY; only their rects change) via drag-and-drop onto
  another pane’s edge/center or a command.
- **Move pane to new tab/window**: future/v1.1; document the placeholder action
  if shown in menus. *(Task 18: `arrange::move_pane_to_new_tab_supported()`
  returns false and no enabled v1 menu action is offered;
  `move_pane_to_new_tab_note()` states the v1.1 plan.)*
- **Status (task 18):** `apps/terminal/src/arrange.rs` — `swap_panes` exchanges
  two leaves in place (pane ids, terminals, sessions and history stay with the
  pane; only tree positions/rects change), `move_tab`/`reorder` reorder tabs
  and return the new active index; app actions `Ctrl+Shift+O` swap focused
  pane with the next pane in layout order, `Ctrl+Shift+,`/`Ctrl+Shift+.` move
  the active tab left/right; tests in `apps/terminal/tests/arrange.rs`.
- **Tab reorder**: drag tabs in the tab bar; keyboard move-tab-left/right.
- **Broadcast input** (Terminator-like): optional `broadcast to all panes in tab`
  toggle (`Ctrl/Cmd+Shift+B` default); when on, keyboard input bytes are written
  to every pane in the active tab except panes marked “excluded”; a persistent
  indicator shows broadcast is active; off by default and reset on tab change.
  *(Task 17: implemented in `apps/terminal/src/broadcast.rs` — `BroadcastSet`
  with `toggle`/`enable`/`disable`, `set_excluded`/`is_excluded`,
  `reset_on_tab_change`, `on_pane_closed`, `targets(tab_panes, focused)`,
  `indicator()`, and `plan_delivery`/`deliver` (bytes borrowed once, cloned
  once per recipient); app wiring: `Ctrl+Shift+B` toggle, `Ctrl+Shift+X`
  exclude focused pane, tab switch resets, closed panes removed; tests in
  `apps/terminal/tests/broadcast.rs`. Named broadcast groups remain v1.1.)*

### 3.6 Input routing

- Keyboard events go only to the focused pane; mouse wheel scrolls the pane
  under the pointer (scrollback viewport when not mouse-reporting; with
  modifier/shift rules documented in config); clipboard paste goes to the
  focused pane.
- IME composition events are routed to the focused pane; switching focus cancels
  an in-progress composition safely.
- Text flow control (`Ctrl+S`/`Ctrl+Q`) is per-pane PTY, unchanged.

### 3.7 Scrollback viewport, selection, clipboard, OSC dispatch

- **Scrollback viewport**: wheel or `PageUp`/`PageDown` (configurable) scrolls
  the focused pane’s ring; a visible scroll indicator shows offset; typing or
  reaching the bottom resumes follow-tail (`scroll_on_output` configurable).
  The live grid/PTY is untouched; only rendering chooses rows from the ring.
- **Selection**: drag selection inside one pane only (cross-pane selection is
  out of scope v1); selection clears on click/escape/pane close; selected text
  is plain UTF-8 with trailing spaces trimmed; copy action writes to system
  clipboard and, on Linux, primary selection; paste honors bracketed paste
  (`?2004`, implemented in `terminal-core` `frame_paste`) and inserts
  newline-confirming behavior if configured.
- **OSC 52 clipboard**: bounded writes (`clipboard_max_bytes`, default 1 MiB)
  allowed by default; reads/queries denied by default; both configurable and
  logged/counted; denied/oversized payloads are dropped without blocking output.
- **OSC 0/2 title**: updates tab title and window title if no user-pinned title;
  control characters and over-cap text are sanitized/truncated; OSC 8 hyperlinks
  are stored per cell for hover/open; OSC 133 marks forward to history capture.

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

- MP-6 and MP-7 apply to this pipeline: bounded per-pane channels, per-frame
  byte caps, and independent pane progress with async history indexing.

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

**Action → axis mapping (normative):** use one enum/helper in code
(`SplitAxis::{Horizontal, Vertical}`) and the same names in `layouts.toml`; UI
labels must state the direction so they cannot drift from the data model.

| Action / UI label | `axis` value | Layout meaning |
| --- | --- | --- |
| Split Right (side-by-side) | `"horizontal"` | `first` left, `second` right; divider is vertical |
| Split Down (stacked) | `"vertical"` | `first` top, `second` bottom; divider is horizontal |
| iTerm2 “Split Vertically” | maps to **Split Right** / `"horizontal"` | iTerm names the divider orientation; use direction labels in UI |
| iTerm2 “Split Horizontally” | maps to **Split Down** / `"vertical"` | same note |

Add scrollback/selection/clipboard actions to the shortcut table as defaults
(e.g., `Cmd/Ctrl+Shift+C` copy, `Cmd/Ctrl+Shift+V` paste, `Shift+PageUp/PageDown`
scrollback page, `Cmd/Ctrl+F` find in scrollback when implemented).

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
| Pane title/status customization | yes | yes | **v1** (title from OSC 0/2 + profile) |
| Scrollback viewport + page scrolling | yes | yes | **v1** (MP-8) |
| Selection, copy/paste, OSC 52 | yes | yes | **v1** (MP-9) |
| Scrollback search | yes | yes | **v1** (history picker) / **v1.1** in-scrollback find |
| Window title from OSC 0/2 | yes | yes | **v1** (MP-10) |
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
  and grid budget and a pane close must return memory to baseline. Scrollback
  uses the compact text+style-run representation frozen in
  [spec-memory-budget.md](spec-memory-budget.md) B3 (not a dense cell grid per
  line), with the 2 MiB byte cap enforced against encoded bytes.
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

**Scrollback / selection / clipboard / OSC (unit + integration)**
- MP-8: scroll offset independent per pane; wheel/PageUp/PageDown moves viewport
  without writing to PTY or resizing; typing/follow-tail returns to live; resize
  bounds offset; ring display uses compact representation.
- MP-9: mouse drag word/line selection copies bounded plain text; paste honors
  bracketed paste; OSC 52 write allowed ≤1 MiB, oversize denied, read/query
  denied by default; clipboard/selection cleared on focus/pane close; config
  toggles verified.
- MP-10: OSC 0/2 updates tab/window title (sanitized/truncated); OSC 8 records
  link per cell; OSC 133 forwards marks; unknown/oversize OSC ignored with
  counters; per-class caps (MEM-1) tested.

**Layout algorithm (unit)**
- MP-3: random trees and **shrinking containers** → minimum-size deficit
  redistribution, deterministic rects, sum equals parent, clip/hint when the
  container cannot satisfy minima; ratio weights remain valid.
- Action→axis mapping table tested (Split Right → `"horizontal"`, Split Down →
  `"vertical"`) in code/config round-trip.

**Integration**
- Spawn 8 panes in one tab, run distinct output/input per pane, verify isolation
  (typing in focused pane reaches only that PTY; broadcast reaches the set).
- PTY resize propagation: run `stty size`/`tput cols` per pane after divider drag
  and zoom; verify deliberate zoom reflow with `vim`/`less` and restore on unzoom.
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
5. **Split axis naming in UI**: resolved to direction labels “Split Right” /
   “Split Down” with explicit action→axis mapping table in §5 (iTerm2’s
   “Vertically/Horizontally” wording mapped in docs); confirm in user testing.
6. **Zoom reflow**: resolved deliberately to resize grid+PTY on zoom/unzoom,
   matching iTerm2/Terminator; note TUI reflow in user guide. Confirm users do
   not require non-resizing letterbox zoom.
7. **Scrollback search**: v1 history picker covers persisted command/output
   search; in-scrollback find bar is v1.1.
8. **OSC 52 defaults**: write allowed ≤1 MiB, read/query denied; confirm whether
   write should require a prompt on some platforms.
