# Third-party notices

`terminal` is licensed under 0BSD (see [LICENSE](LICENSE)). The following
top-level third-party components are used; transitive dependencies retain their
own licenses and are listed by `cargo tree` / `cargo deny` during release
audits.

| Component | Version | License | Use |
| --- | --- | --- | --- |
| `eframe` | 0.29.1 | MIT OR Apache-2.0 | Desktop window/event-loop bootstrap |
| `egui` | 0.29.1 | MIT OR Apache-2.0 | Immediate-mode UI and painter |
| `portable-pty` | 0.9 | MIT | PTY allocation and shell spawning |
| `rusqlite` (`terminal-history`) | 0.32.1 | MIT | SQLite WAL/FTS5 history store (bundled SQLite) |
| `sha2` (`terminal-history`) | 0.10.9 | MIT OR Apache-2.0 | History text hash for dedup (HIST-5) |
| `serde` (`terminal-config`) | 1.0 | MIT OR Apache-2.0 | Derive deserialization of `layouts.toml`/`terminal.toml` |
| `toml` (`terminal-config`) | 0.8.23 | MIT OR Apache-2.0 | TOML parsing/serialization |

`terminal-core` is original code in this repository and is 0BSD.
`terminal-history`, `terminal-config` and `apps/terminal` are original code
in this repository and are 0BSD.

**Dependency direction:** `terminal-core` (zero deps) ← `terminal-history` and
`terminal-config` ← `apps/terminal`. Core never imports history/config/UI/PTY;
the two libraries never import egui/portable-pty.

Third-party source must keep its copyright and license notice. See
`docs/architecture.md` for the dependency license policy.
