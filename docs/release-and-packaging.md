# Release and packaging

Status: **Implemented** (v1 flows documented and scripted; notarization needs
Apple credentials, task 51) · Last updated: 2026-12-26  
Related: [architecture](architecture.md) · [memory budget](spec-memory-budget.md) ·
[storage format](storage-format.md) · [security and privacy](security-privacy.md) ·
[docs index](README.md)

## Release-only test gate

Every release runs (release profile only; `cargo test --release --workspace`):

```
cargo fmt --all --check
cargo clippy --release --workspace --all-targets -- -D warnings
cargo test --release --workspace
cargo deny check licenses bans sources
reuse lint
bash scripts/check-docs.sh
```

CI runs the same commands in `.github/workflows/ci.yml` (`test` and `license`
jobs). The `ship` profile (`lto=true`, `codegen-units=1`) is **not** used for
tests: it needs ≥ 14 GiB compile memory or a serialized build (MEM-12); test
builds stay on the non-LTO `release` profile.

## Dependency and license checklist

- Original code is `0BSD` with SPDX headers on every file
  (`REUSE.toml`, `LICENSES/0BSD.txt`).
- `deny.toml` allow-list: `0BSD`, `MIT`, `Apache-2.0` (incl.
  `WITH LLVM-exception`), `ISC`, `BSD-2-Clause`, `BSD-3-Clause`, `Zlib`,
  `BSL-1.0`, `Unlicense`, `Unicode-3.0`, `OFL-1.1`, `LicenseRef-UFL-1.0`;
  GPL/AGPL/LGPL/MPL/BUSL/SSPL and unknown licenses are rejected. Unknown
  registries/git sources and wildcard dependencies are denied.
- Top-level dependencies (see [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)):
  `eframe`/`egui` 0.29.1 (MIT OR Apache-2.0), `portable-pty` 0.9 (MIT),
  `rusqlite` 0.32.1 (MIT, bundled SQLite), `sha2` 0.10 (MIT OR Apache-2.0),
  `serde` 1.0 (MIT OR Apache-2.0), `toml` 0.8.23 (MIT OR Apache-2.0).
- `terminal-core` has zero dependencies (`tests/workspace_graph.rs` asserts
  this and that libraries never depend on UI/PTY crates).
- SBOM: `scripts/generate-sbom.sh [OUT]` writes `docs/sbom.json` (SPDX 2.3
  JSON package list: name/version/license/source for all 416 resolved
  packages). Re-run it and update `THIRD_PARTY_NOTICES.md` whenever a
  dependency changes.

## macOS bundle, signing and notarization

1. `scripts/install.sh` dispatches to `scripts/install-apps.sh`, which builds
   `target/release/terminal`, assembles `Terminal.app` (Info.plist, the
   `terminal.png` icon, the binary) and copies it to
   `${TERMINAL_APPLICATIONS_DIR:-/Applications}` and runs `lsregister`.
2. Signing: `codesign --force --deep --options runtime --sign
   "${TERMINAL_CODESIGN_IDENTITY:-ad-hoc}" Terminal.app` (the installer uses
   the ad-hoc identity by default; set `TERMINAL_CODESIGN_IDENTITY` for a
   Developer ID).
3. Notarization (requires Apple credentials, not run in CI):
   `xcrun notarytool submit Terminal.app.zip --keychain-profile <profile>
   --wait` then `xcrun stapler staple Terminal.app` and verify with
   `spctl --assess --type execute Terminal.app`.

## Linux install and desktop entry

`scripts/install.sh` dispatches to `scripts/install-linux.sh`:

- builds `target/release/terminal` (release profile);
- installs the binary to `${PREFIX:-$HOME/.local}/bin/terminal` (mode 0755);
- installs the SVG icon to `${XDG_DATA_HOME:-$PREFIX/share}/icons/hicolor/scalable/apps/terminal.svg`;
- writes `${XDG_DATA_HOME:-$PREFIX/share}/applications/terminal.desktop`
  (`Exec=<prefix>/bin/terminal`, `Categories=System;TerminalEmulator;`);
- refreshes desktop/icon caches when `update-desktop-database` /
  `gtk-update-icon-cache` are present.

Both installers can be verified in a disposable prefix:
`PREFIX=$(mktemp -d) XDG_DATA_HOME=$(mktemp -d) scripts/install-linux.sh` and
`TERMINAL_APPLICATIONS_DIR=$(mktemp -d) scripts/install-apps.sh` (macOS only —
the script refuses on other platforms).

## Rollback, uninstall and reset

| Action | Procedure | Data impact |
| --- | --- | --- |
| Rollback binary | Reinstall the previous release (`scripts/install.sh` with the previous checkout, or `git checkout <prev-commit> && scripts/install.sh`); config and history stay compatible while `version = 1` / `PRAGMA user_version = 1` | none |
| Uninstall (Linux) | `rm ~/.local/bin/terminal ~/.local/share/applications/terminal.desktop ~/.local/share/icons/hicolor/scalable/apps/terminal.svg` | config/history remain unless cleared |
| Uninstall (macOS) | `rm -rf "${TERMINAL_APPLICATIONS_DIR:-/Applications}/Terminal.app"` | config/history remain under `~/Library/Application Support/terminal` |
| Reset config | Delete `$XDG_CONFIG_HOME/terminal` (Linux) or `~/Library/Application Support/terminal` (macOS) `layouts.toml`/`terminal.toml`; defaults return (built-in `default` profile, no layouts) | layouts/profiles reset; history untouched |
| Reset history | `terminal --clear-history --yes` removes `history.sqlite3`, `-wal`, `-shm`; a fresh schema-v1 DB opens next launch | history cleared; layouts untouched |
| Corrupt history | On open the DB is quarantined as `history.sqlite3.corrupt-<ts>` and a fresh DB is created (see [storage-format.md](storage-format.md)) | quarantined file kept for inspection |

A schema change that raises `PRAGMA user_version` or the config `version` is
not backward compatible: the older binary rejects a newer database/config
(`NewerSchema`/`NewerVersion`) — roll forward, or clear the affected store
after backing it up.

## Release checklist

- [ ] `cargo fmt --all --check`, `cargo clippy --release --workspace
      --all-targets -- -D warnings`, `cargo test --release --workspace`.
- [ ] `cargo deny check licenses bans sources` and `reuse lint` pass.
- [ ] `bash scripts/check-docs.sh` passes (24+ files, all links resolve).
- [ ] `scripts/generate-sbom.sh` regenerated and `THIRD_PARTY_NOTICES.md`
      matches the dependency list.
- [ ] `scripts/verify-cli-docs.sh` passes against the release binary.
- [ ] `scripts/soak.sh fast` and `scripts/daily-driver.sh` pass on the release
      runner; the manual daily-driver checklist (docs/testing-and-benchmarks.md)
      is recorded for macOS and Linux.
- [ ] Install scripts verified in a disposable prefix on both platforms.
- [ ] `git status` clean; release notes record the acceptance evidence and
      rollback/reset verification.
