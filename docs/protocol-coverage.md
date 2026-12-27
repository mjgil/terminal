# Protocol coverage

`terminal-core` is the only place that parses terminal output. This file tracks
what the parser understands today and what is still on the roadmap
(`docs/architecture.md`).

Status legend: **yes** = handled and tested, **ignored** = consumed and
discarded without side effects, **todo** = not handled yet.

## Controls (ground state)

| Byte | Name | Status |
| --- | --- | --- |
| `0x07` BEL, `0x00` NUL | bell / NUL | ignored |
| `0x08` BS | backspace | yes |
| `0x09` HT | tab, 8-column stops | yes |
| `0x0A` LF | line feed, scrolls at bottom row | yes |
| `0x0D` CR | carriage return | yes |
| `0x1B` ESC | escape sequence introducer | yes |
| `0x20..=0x7E` | printable ASCII | yes |
| `>= 0x80` | UTF-8 decode across `feed_bytes` calls (single-cell width) | yes |

## ESC sequences

| Sequence | Name | Status |
| --- | --- | --- |
| `ESC [` | CSI introducer — enter CSI parameter state | yes |
| `ESC ]` | OSC introducer — bounded payload buffered until BEL or `ESC \`, dispatched per class | yes (MEM-1 caps + dispatch) |
| `ESC 7` / `ESC 8` | DECSC / DECRC — cursor + pen | yes |
| `ESC c` | RIS — full reset | yes |

## CSI sequences

Final byte with `CSI Ps... <final>`:

| Final | Name | Parameters | Status |
| --- | --- | --- | --- |
| `H` `f` | CUP / HVP | row;col (1-based) | yes |
| `A` | CUU cursor up | n | yes |
| `B` | CUD cursor down | n | yes |
| `C` `a` | CUF / HPR cursor forward | n | yes |
| `D` | CUB cursor back | n | yes |
| `E` | CNL cursor next line | n | yes |
| `F` | CPL cursor previous line | n | yes |
| `G` `` ` `` | CHA / HPA column absolute | n | yes |
| `d` | VPA row absolute | n | yes |
| `e` | VPR row relative | n | yes |
| `J` | ED erase display (0/1/2/3) | mode | yes |
| `K` | EL erase line (0/1/2) | mode | yes |
| `X` | ECH erase characters | n | yes |
| `@` | ICH insert characters | n | yes |
| `P` | DCH delete characters | n | yes |
| `L` | IL insert lines | n | yes |
| `M` | DL delete lines | n | yes |
| `S` | SU scroll up | n | yes |
| `T` | SD scroll down | n | yes |
| `m` | SGR select graphic rendition | see below | yes |
| `s` | SCOSC save cursor (and pen) | — | yes |
| `u` | SCORC restore cursor | — | yes |
| `n` | DSR: `5n` -> `ESC[0n`, `6n` -> `ESC[<row>;<col>R` queued in `take_replies()` | — | yes (task 4) |
| `h` `l` | SM / RM modes: `?1` DECCKM, `?7` DECAWM, `?25` DECTCEM, `?47`/`?1047`/`?1049` alt screen; unknown counted | — | yes (task 4) |
| `r` | DECSTBM scroll region: `top;bottom` (region-relative index/SU/SD); no params resets + homes | — | yes (task 4) |

## SGR (`CSI ... m`)

| Code | Effect | Status |
| --- | --- | --- |
| `0` | reset pen (attributes + colours) | yes |
| `1` `2` `3` `4` `5`/`6` `7` `8` `9` | bold, dim, italic, underline, blink, reverse, hidden, strike | yes |
| `22` `23` `24` `25` `27` `28` `29` | reset the matching attribute | yes |
| `30..=37` | foreground, ANSI 0-7 | yes |
| `39` | default foreground | yes |
| `40..=47` | background, ANSI 0-7 | yes |
| `49` | default background | yes |
| `90..=97` | bright foreground (8-15) | yes |
| `100..=107` | bright background (8-15) | yes |
| `38;5;n` / `48;5;n` | 256-colour foreground/background | yes |
| `38;2;r;g;b` / `48;2;r;g;b` | 24-bit foreground/background | yes |

Palette indices 0-15, the 6x6x6 cube (16-231) and the 24-step grayscale ramp
(232-255) are resolved by the egui front-end (`apps/terminal/src/app.rs`).

## Input bounds (MEM-1)

Every parser buffer is capped so a malformed stream cannot grow memory without
bound (`crates/terminal-core/src/bounds.rs`; cross-ref
[spec-memory-budget.md](spec-memory-budget.md) MEM-1):

| Class | Cap | Over-cap behaviour |
| --- | --- | --- |
| CSI parameter/prefix bytes | 256 B (`CSI_MAX_BYTES`) | sequence discarded, `discarded().csi_over_cap` incremented, parsing continues |
| UTF-8 partial sequence | 4 B (`UTF8_MAX_BYTES`) | invalid prefix dropped and retried, `discarded().utf8_invalid` incremented |
| Small OSC (0/2/4/8/10/11/12/104/110/111/112/133) | 8 KiB (`OSC_SMALL_MAX_BYTES`) | payload discarded, `discarded().osc_over_cap` incremented |
| OSC 52 clipboard write | `clipboard_max_bytes` (default 1 MiB, `OSC52_CLIPBOARD_MAX_BYTES`) | 1 MiB accepted, 1 MiB + 1 refused, `discarded().osc_refused` incremented |
| OSC 52 clipboard read (`?`) | n/a | denied by default (`allow_clipboard_read = false`), `discarded().osc_refused` incremented |
| Unknown OSC class | discarded | `discarded().osc_unknown` incremented |
| History command line | 16 KiB (`HISTORY_COMMAND_MAX_BYTES`) | truncated with `…` marker (history entries only) |
| History output line | 64 KiB (`HISTORY_OUTPUT_LINE_MAX_BYTES`) | truncated with `…` marker (history entries only; display grid never truncated) |

Accepted OSC payloads are exposed through `Terminal::take_osc()` as a bounded
`OscPayload { selector, body, terminated_by_st }` (single-slot inbox; replaced
payloads increment `osc_superseded()`). OSC 52 read queries are never answered
by the parser.

## OSC dispatch (task 6 / MP-10)

`crates/terminal-core/src/osc.rs` dispatches each accepted payload:

| OSC | Handling | API |
| --- | --- | --- |
| `0;title` / `2;title` | Control chars stripped, trimmed, bounded by the 8 KiB small-OSC cap | `title()` |
| `8;params;uri` | Interned in `HyperlinkTable`: `id u32`, URI ≤ 2 KiB, params ≤ 256 B (only `id` kept; unknown params counted), max 4096 entries or 1 MiB (oldest unreferenced evicted, drops counted); identical URI+params reuse the entry; per-row spans `(start_col,end_col,hyperlink_id)` follow wrapped lines and wide cells; cleared on screen clear (`CSI 2J`), reset (`ESC c`) and alternate-screen switch; empty URI closes the link | `hyperlinks()`, `take_hyperlink_event()`/`take_hyperlink_events()` |
| `133;A|B|C|D[;exit[;duration_ms]]` | Shell-integration marks parsed; `terminal-history` `CommandCapture` turns `A/C/D` windows into bounded command entries (task 21) | `last_prompt_mark()`, `take_prompt_mark()`; `capture::CommandCapture` |
| `52;sel;base64` | Write surfaced as `ClipboardEvent::Write` (payload bounded by `clipboard_max_bytes`) | `take_clipboard_event()` |
| `52;sel;?` | Read query denied by default (`osc_refused` counter); surfaced as `ClipboardEvent::ReadQuery` only when `allow_clipboard_read` is set | `take_clipboard_event()` |
| other | Ignored, `discarded().osc_unknown` incremented | — |

Over-cap OSC payloads are discarded before dispatch (`osc_over_cap` /
`osc_refused` counters) and never touch title, hyperlink table, marks or
clipboard state.

**App-level bindings (task 13, `apps/terminal/src/osc_bind.rs`):** OSC 0/2
titles go through `TitleBinding` (sanitized, truncated to 256 chars,
user-pinned override); OSC 8 opens go through `classify_uri`/`may_open_uri`
(`http`/`https`/`mailto` allowlist, unknown-scheme rejection, credential
confirmation, never auto-open; see [security-privacy.md](security-privacy.md));
OSC 133 marks are drained by `PromptHook` for history capture; OSC 52 writes
go through `Osc52Policy` (allow default, deny configurable). Paste into a pane
is framed with bracketed-paste markers when `?2004` is active; IME preedit is
never sent to the PTY and commits to the focused pane.

## Alternate screen, scroll regions and modes (task 4)

- `?47` / `?1047` / `?1049` switch to a cleared alternate grid; the main
  screen (grid, cursor, saved cursor/pen) is stashed and restored on leave.
  `?1049` also restores the cursor position; `?47`/`?1047` leave it where the
  app put it. Re-entering while active is a no-op.
- DECSTBM (`CSI r`) sets zero-based inclusive scroll margins
  `(scroll_top, scroll_bottom)`; line feeds at the bottom margin, `CSI S/T`
  and index/scroll operations move content only inside the region and leave
  rows outside it untouched. An invalid region (`top >= bottom`) resets to the
  full screen.
- SM/RM track `?1` application cursor keys (DECCKM), `?7` autowrap, `?25`
  cursor visibility; `Terminal::modes()` exposes them and
  `Terminal::arrow_key()` encodes `ESC O A/B/C/D` vs `ESC [ A/B/C/D`.
- DSR replies are queued (`Terminal::take_replies()`), never written directly:
  `CSI 5n` -> `ESC[0n`, `CSI 6n` -> `ESC[<row>;<col>R` (1-based).

## Wide/CJK/grapheme cells, bracketed paste, mouse and synchronized output (task 5)

- Cell width comes from `crates/terminal-core/src/width.rs` (`char_width`):
  0 for combining/zero-width, 2 for East Asian Wide/Fullwidth and wide
  emoji, 1 otherwise. A wide character writes its cell plus a
  `CONTINUATION` (`\u{0}`) cell; `line_text`/`screen_text` skip continuation
  cells. A wide character that would straddle the right margin wraps first.
  Erase (`J/K/X`) clears both halves of a wide pair; resize copies the
  top-left overlap and clears combining marks.
- Combining marks attach to the previous cell (bounded to
  `MAX_COMBINING_PER_CELL = 4`; extras discarded) and are cleared on
  scroll/insert/delete/reset.
- Bracketed paste (`?2004`): `Modes.bracketed_paste`; `frame_paste()` wraps
  pasted text in `ESC[200~`/`ESC[201~` only when active.
- Mouse reporting modes `?9` X10, `?1000` normal, `?1002` button-drag,
  `?1003` any-event, with encodings `?1006` SGR (`ESC[<b;x;yM/m`) and `?1015`
  urxvt (`ESC[b;x;yM`), legacy X10 bytes otherwise
  (`crates/terminal-core/src/input.rs`: `encode_mouse`,
  `mouse_reporting_enabled`). `Modes.mouse_mode`/`mouse_encoding` expose
  state; events are filtered by mode.
- Synchronized output (`?2026`): `Modes.synchronized_output` flag; the app may
  coalesce redraws while active.
- Formatter: continued lines skip continuation cells so plain/styled text has
  one glyph per wide character.

## Daily-driver cross-check (task 44)

`crates/terminal-core/tests/daily_driver.rs` exercises the protocol matrix
rows used by common TUIs: alternate screen (`?1049`), DSR/CPR (`5n`/`6n`),
DECSTBM scroll regions with a fixed header, wide/CJK/emoji cells, reverse
video SGR, mouse modes `?1003`/`?1006`, OSC 0/2 titles, OSC 52 writable
clipboard, OSC 133 marks, bracketed paste `?2004`, and resize under load. The
protocol matrix rows above remain the source of truth for status.

## Not handled yet

Kitty keyboard and graphics protocols,
Kitty keyboard and graphics protocols, OSC 8 hyperlinks, OSC 9/99/777
notifications, synchronized output, and reflow on resize. These are consumed
(ignored) today so they never leak onto the screen, and are on the roadmap in
[docs/architecture.md](architecture.md).
