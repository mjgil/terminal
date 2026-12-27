# History search

Status: **Draft** (task 28 UI state; final user-guide check in task 53) ·
Last updated: 2026-12-26  
Related: [history index](../spec-history-index.md) · [keybindings](keybindings.md) ·
[security and privacy](../security-privacy.md)

## Opening the picker

Press `Ctrl+Shift+H` to open the history picker overlay (keyboard-only
accessible; the window can also be closed with the overlay's close button).
The picker queries the local history database off the UI thread
(`terminal_history::SearchWorker`, debounced, stale generations cancelled) and
renders results in ordered sections.

## Sections (default pane-grouped scope)

1. **This pane** — entries from the active pane, newest first.
2. **Current session** — other panes in the current tab as contiguous groups
   ordered by their latest matching entry; newest first inside each group;
   group headers use the pane title when known.
3. **Earlier** — the rest of history, most recent overall.

Pressing the scope toggle cycles **Pane-grouped → Scope-flat → Global recency**.
Searches use sanitized FTS5 terms with a `LIKE` fallback (the picker marks
partial results when the fallback ran).

## Actions (task 29)

- Selecting a result opens the **preview** overlay showing the full text
  (wrapped/truncated per display width, scrollable).
- **Copy** writes the full text to the system clipboard; **Insert** types it
  into the active pane's prompt without pressing Enter; **Jump to pane**
  focuses the live pane the entry came from; **Send** requires confirmation
  (`confirm_send = true` by default).
- Optional per-pane Up/Down navigation at an idle prompt is off by default
  (`history.pane_nav = false`); when off, Up/Down always pass through to the
  shell/readline unchanged. When enabled, `Alt+Up`/`Alt+Down` walk that pane's
  command history only at an idle prompt (never while a command is running)
  and typing resets the position.

## Display and keys

- Matched terms are highlighted (case-insensitive) in the single-line,
  truncated display text.
- `Up`/`Down` move the selection (wrapping); `Enter` opens the preview for the
  selected item (Copy / Insert into the active pane / Jump to pane).
- When history is disabled (`history.enabled = false`) the sections are
  hidden and the picker explains why.
- Up/Down at an idle prompt never hijacks the shell's own history navigation
  (`history.pane_nav` defaults off).
