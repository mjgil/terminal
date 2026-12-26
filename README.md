# terminal

A 0BSD cross-platform terminal emulator for macOS and Linux, built around a
small dependency-free terminal core (`terminal-core`) and a native desktop
front-end.

- **0BSD** license for all original code — no attribution burden, GPL-compatible.
- **Core/UI split**: `crates/terminal-core` owns the VT parser, screen grid,
  cursor, and formatter; `apps/terminal` owns the PTY session and the egui view.
- **Real PTY**: spawns `$SHELL` (default `/bin/sh`) with `TERM=xterm-256color`.
- **Release-only builds** with the workspace profile set used across recent
  projects (`cargo test --release --workspace`).

```
┌──────────────────────────────────────────────────────────────┐
│ user@host ~/project                                          │
│ $ echo hello                                                 │
│ hello                                                        │
│ $ █                                                          │
└──────────────────────────────────────────────────────────────┘
```

## Status

This is the first scaffold for the 0BSD terminal project. The current slice
covers printable UTF-8 text, CR/LF/BS/TAB, a small CSI set
(`H/f/A/B/C/D/G/d/E/F/J/K/m/s/u`), OSC skipping, vertical scrolling, PTY shell
spawning, window-resize plumbing (grid + PTY `TIOCSWINSZ`), and a minimal egui
view. See [docs/architecture.md](docs/architecture.md)
for the roadmap (attributes, wide characters, Kitty protocols, GPU renderer,
agent surface).

## Install

Builds are release-only.

```sh
git clone https://github.com/mjgil/terminal.git && cd terminal
cargo test --release --workspace
./scripts/install.sh          # dispatches to macOS or Linux installer
```

- macOS: `./scripts/install-apps.sh` builds and installs
  `/Applications/Terminal.app` (`com.mjgil.terminal`, ad-hoc or
  `TERMINAL_CODESIGN_IDENTITY` signed).
- Linux: `./scripts/install-linux.sh` builds and installs
  `~/.local/bin/terminal` plus a `.desktop` entry.

## Usage

| Action | How |
| --- | --- |
| Launch | `terminal` |
| Run a headless core smoke check | `terminal --check` |
| Print version | `terminal --version` |
| Print help | `terminal --help` |

### Environment

| Variable | Meaning |
| --- | --- |
| `SHELL` | Shell to spawn (default `/bin/sh`) |
| `TERMINAL_CODESIGN_IDENTITY` | macOS installer signing identity (default ad-hoc) |

## How it works

See [docs/architecture.md](docs/architecture.md).

## License

0BSD — see [LICENSE](LICENSE).

Third-party components and their licenses are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). All dependencies must be
permissive; see the policy in [docs/architecture.md](docs/architecture.md).
