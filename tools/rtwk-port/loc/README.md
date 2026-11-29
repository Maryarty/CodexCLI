# loc: production and test lines, oracle beside port

`python3 -I tools/rtwk-port/loc/loc.py` (stdlib only, run from anywhere in the checkout) prints,
for each feature of `features.spec`, the oracle's (`codex-rs/tui`) and the port's
(`codex-rs/tui-rtwk`: UI, core, host) production lines, the port as a percentage of the oracle, and
the test lines of each side apart. `--json` gives the same data, `--files FEATURE` the files a
feature counted (check a boundary before quoting a number), `--rtwk PATH` adds the code rtwk took
in for the port (commits whose subject matches `rtwk-commits.txt`, a lower bound).

The rules are the same for both sides and are in the module docstring: code lines after comments
are removed; test code (test paths, `*_tests.rs`, `#[cfg(test)]` items) is counted apart, never
dropped; a feature is globs relative to `codex-rs/`, `file.rs::name` for one `fn` of a large file.
Checked against `cloc` on `transcript_pane.rs`, `interaction.rs` and `chat_composer.rs` (exact).

A boundary is the code one user-visible function needs on each side. When you change one, say why
in the comment above its `[feature]` (as `footer`, `status` and `rename` do): the session design v2
(`docs/rtwk-port/research/session-design-2026-11-29.md`) found that v1's Footer 125 % and /rename
244 % were boundary errors, not code.
