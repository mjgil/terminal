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
| `ESC ]` | OSC introducer — payload currently skipped until BEL or `ESC \` | ignored (bounded OSC dispatch is required before OSC 0/2/8/52/133) |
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
| `n` | DSR device status report | — | ignored |
| `h` `l` | SM / RM modes, incl. private `?` modes | — | ignored |
| `r` | DECSTBM scroll region | — | ignored |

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

## Not handled yet

Wide/CJK/grapheme cells, alternate screen (`?1049`), scroll regions
(`CSI r`), application cursor keys, bracketed paste, mouse reporting,
Kitty keyboard and graphics protocols, OSC 8 hyperlinks, OSC 9/99/777
notifications, synchronized output, and reflow on resize. These are consumed
(ignored) today so they never leak onto the screen, and are on the roadmap in
[docs/architecture.md](architecture.md).
