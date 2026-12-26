# Contributing to terminal

`terminal` is a 0BSD-licensed cross-platform terminal emulator. Contributions
are welcome under the terms below.

## License

- Every original source file in this repository is licensed under
  `0BSD` (see [LICENSE](LICENSE) and `LICENSES/0BSD.txt`).
- Do not add a license header that conflicts with 0BSD, and do not add a
  contributor license agreement (CLA).
- Third-party dependencies must stay on the allow-list in `deny.toml`
  (`0BSD`, `MIT`, `Apache-2.0`, `ISC`, `BSD-2-Clause`, `BSD-3-Clause`, `Zlib`,
  and the other permissive licenses listed there). `GPL-*`, `AGPL-*`,
  `LGPL-*`, `MPL-*`, `BUSL-*` and unknown licenses are rejected by
  `cargo deny`.
- Do not copy code from GPL/AGPL/BUSL terminals (`kitty`, `iTerm2`, `cmux`, …).
  Implement behavior from the specifications (ECMA-48, `xterm ctlseqs`, DEC
  modes) and public conformance fixtures whose license allows reuse.

## Sign-off

Every commit must be signed off under the
[Developer Certificate of Origin](https://developercertificate.org/):

```sh
git commit -s -m "your message"
```

That adds a `Signed-off-by: Name <email>` line, which certifies you wrote the
code or that it can be contributed under the project's license.

## Headers and SPDX

- Rust sources start with:

  ```rust
  // SPDX-FileCopyrightText: <year> <name>
  //
  // SPDX-License-Identifier: 0BSD
  ```

- Shell and Python sources use `#` comments with the same two tags.
- Files that cannot carry a comment header (JSON, PNG, Markdown, TOML) are
  listed in `REUSE.toml`.

## Checks

Run these before sending a change; CI runs the same set:

```sh
cargo fmt --all --check
cargo clippy --release --workspace --all-targets -- -D warnings
cargo test --release --workspace
cargo deny check licenses bans sources
reuse lint
bash scripts/check-docs.sh
```

The `cargo test` job also runs the repository docs-link integration test
(`apps/terminal/tests/docs_links.rs`).

Builds are release-only (`cargo test --release --workspace`).

## Structure

- `crates/terminal-core` — dependency-free VT parser, screen grid, and
  formatter. Keep it free of UI, PTY, and third-party crates.
- `apps/terminal` — the egui/eframe front-end and the `portable-pty` session.
- `docs/protocol-coverage.md` — the sequence coverage matrix; update it with
  every parser change.
- `docs/architecture.md` — pipeline, license policy, roadmap.
- `docs/README.md` — documentation index; `docs/documentation-plan.md` lists the
  doc map and update triggers. Feature specs (`spec-multipane.md`,
  `spec-history-index.md`, `spec-layouts-and-profiles.md`,
  `spec-memory-budget.md`) carry requirement IDs referenced by tests.

## Commit messages

Short imperative subject line, then a body explaining the "why" when it is not
obvious. One logical change per commit. Do not force-push `main`.
