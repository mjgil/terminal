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

`terminal-core` is original code in this repository and is 0BSD.

Third-party source must keep its copyright and license notice. See
`docs/architecture.md` for the dependency license policy.
