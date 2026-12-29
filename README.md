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

Implemented and tested across the four specs (see the status line at the top of
each document under `docs/`):

- **Core conformance** — `terminal-core` is a dependency-free VT parser/screen:
  UTF-8 and wide characters, SGR attributes and 16/256/24-bit colour, cursor
  movement, erase/insert/delete, scroll regions, alternate screen, DSR/DA
  replies, bounded OSC dispatch (titles, hyperlinks, clipboard, 133 shell
  integration) and a byte-capped scrollback ring. Full matrix:
  [docs/protocol-coverage.md](docs/protocol-coverage.md).
- **Multi-pane** — pane/tab tree with splits, focus movement, close
  confirmation and a per-pane PTY session:
  [docs/spec-multipane.md](docs/spec-multipane.md).
- **History index** — SQLite WAL/FTS5 store with write-time dedup, tiered
  scope queries, retention, redaction and a bounded writer queue with a 500 ms
  shutdown flush: [docs/spec-history-index.md](docs/spec-history-index.md),
  [docs/storage-format.md](docs/storage-format.md).
- **Layouts and profiles** — `layouts.toml` / `terminal.toml` schema v1, saved
  layouts, CLI verbs and start-location resolution:
  [docs/spec-layouts-and-profiles.md](docs/spec-layouts-and-profiles.md).
- **Memory budget** — bounded caches, pressure monitor, `--memory-max` systemd
  scope, soak harness and baselines:
  [docs/spec-memory-budget.md](docs/spec-memory-budget.md).

Verification lives in [docs/testing-and-benchmarks.md](docs/testing-and-benchmarks.md)
(gate commands, soak/cycle suites, query-plan checks and baselines). The final
acceptance matrix (`scripts/final-acceptance.sh`) is recorded for the Linux
release runner; the macOS lane, the real `vim`/`htop`/`tmux`/`less` manual
checks and the 4 h soak / 1 M-line history runs are env-gated and still
pending real hardware. See [docs/architecture.md](docs/architecture.md) for
what remains on the roadmap (Kitty protocols, GPU renderer, agent surface).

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
  `apps/terminal/assets/terminal.png` (1024px artwork; `scripts/make-icon.py`
  is the fallback generator if the PNG is missing).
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
