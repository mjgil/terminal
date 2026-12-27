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
covers printable UTF-8 text, CR/LF/BS/TAB, SGR attributes (bold, dim, italic,
underline, blink, reverse, hidden, strike) and 16/256/24-bit colours, cursor
movement (`H f A B C a D E F G d e`), erase (`J K X`), insert/delete
(`@ P L M`), scroll (`S T`), OSC skipping, vertical scrolling, PTY shell
spawning, window-resize plumbing (grid + PTY `TIOCSWINSZ`), and an egui cell
view that paints colours and attributes. The full sequence matrix is in
[docs/protocol-coverage.md](docs/protocol-coverage.md); see
[docs/architecture.md](docs/architecture.md) for the roadmap (wide characters,
alternate screen, Kitty protocols, GPU renderer,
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
  `TERMINAL_CODESIGN_IDENTITY` signed) with `Terminal.icns` generated from
  `apps/terminal/assets/terminal.png` (built by `scripts/make-icon.py`).
- Linux: `./scripts/install-linux.sh` builds and installs
  `~/.local/bin/terminal` plus a `.desktop` entry.

Release/packaging (SBOM, macOS signing/notarization, Linux install, rollback and
reset): [docs/release-and-packaging.md](docs/release-and-packaging.md).

## Usage

| Action | How |
| --- | --- |
| Launch | `terminal` |
| Run a headless core smoke check | `terminal --check` |
| Print version | `terminal --version` |
| Print help | `terminal --help` |
| Launch a saved layout | `terminal --layout NAME` (or `--tabs`/`--multipane`) |
| List saved layouts | `terminal --list-layouts` |
| Show one layout TOML | `terminal --show-layout NAME` |
| Memory report | `terminal --memory-report [--json]` |
| Clear local history | `terminal --clear-history --yes` |
| Optional hard cap | `terminal --memory-max 512M` (Linux systemd user scope) |

Full flag, exit-code and environment reference: [docs/cli-reference.md](docs/cli-reference.md).

### Environment

| Variable | Meaning |
| --- | --- |
| `SHELL` | Shell to spawn (default `/bin/sh`) |
| `TERMINAL_CODESIGN_IDENTITY` | macOS installer signing identity (default ad-hoc) |

User guide: [layouts](docs/user-guide/layouts.md),
[keybindings](docs/user-guide/keybindings.md),
[history search](docs/user-guide/history-search.md),
[recipes](docs/user-guide/recipes.md).

## How it works

See [docs/architecture.md](docs/architecture.md) and the [documentation index](docs/README.md)
(including plans for multi-pane, history indexing, saved layouts and the memory
budget).

## License

0BSD — see [LICENSE](LICENSE).

Every source file carries an SPDX header; `REUSE.toml` + `LICENSES/0BSD.txt`
make the tree [REUSE](https://reuse.software)-compliant (`reuse lint`).
Third-party components and their licenses are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). All dependencies must be
permissive — `deny.toml` is the allow-list checked by
`cargo deny check licenses bans sources`; see the policy in
[docs/architecture.md](docs/architecture.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) (DCO sign-off, SPDX headers, no CLA,
no GPL/AGPL/BUSL code). CI in `.github/workflows/ci.yml` runs the same
checks as the contributing guide.
