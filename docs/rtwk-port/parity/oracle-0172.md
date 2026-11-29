# Oracle re-pin: rust-v0.170.0 to rust-v0.172.0 (oracle-0172)

`codex-rs/tui` (the oracle) is the upstream tree of `rust-v0.172.0`
(`3d86e43b075adeba2193ec5c22ac92f55afd82e6`); `docs/rtwk-port/ORACLE_REF` names it. The port is not carried: no
feature work. What the oracle added or changed enters the gate as `kit::pending` (or, in a test that reads the
oracle's source, as an allowlist entry with its cause) and is worked off by the feature tasks. These pendings
stand under the heading "oracle-0172 repin", not under a row of `rtwk-gaps.md`: each carries its own cause.

## Baseline at the 0.170 pin (so the denominator change is not read as a regression)

Worktree base `863d9be18` (`claude/tui-rtwk`, ORACLE_REF `29eb79e9866b3262a777fdf8195c1b9e63684c91`), oracle
gate (`--profile oracle`), kinds as `tests/oracle/tools/summary.py` counts them:

| | pass | n/a | pending | red | delta | total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0.170, `863d9be18` | 1991 | 354 | 305 | 0 | 25 | 2675 |
| 0.172, this branch | 1967 | 354 | 401 | 0 | 24 | 2746 |
| difference | -24 | 0 | +96 | 0 | -1 | +71 |

The task named the baseline as "1991 pass / 354 n/a / 305 pending / 0 red = 86.7%". The three counts are exact; the
percentage could not be reproduced from them, and no definition of it is in the tree. By pass + n/a over all tests
the figure is 87.7% (2345 of 2675) at 0.170 and 84.5% (2321 of 2746) at 0.172; delta tests counted as pass:
88.6% and 85.4%. The delta column of the 0.170 row is inferred (2675 tests = 2671 shard tests + the 4 guards, minus
the 2650 in the three kinds); the other columns were measured. A lower percentage after the re-pin is the 71 new
tests and the 25 changed ones entering as pending: no test that passed at 0.170 fails at 0.172 (0 red).

Where the +96 pending come from: 71 tests the oracle gained (after the moves and renames below), and 25 tests
whose oracle body or snapshot changed and that the port does not draw yet (24 passed and 1 was a delta at 0.170).
The renamed `experimental_features_cancel_discards_toggle` is a 26th marker; it was pending at 0.170 already.
The stand-alone copy of the baseline is `~/.cache/codexcli/oracle-baseline-0.170.txt`.

## What changed upstream (the scan, `shards.py scan/classify`)

- `git diff --name-status -M` of `codex-rs/tui`: 617 files (176 test files, 124 `.snap`).
- Screen-level tests in the shard scope: 2606 to 2670 (+93 / -29): 25 moved to another file, 4 renamed, about 64
  new, 2 changed kind, 7 backend-banner tests that the 0.170 scope had dropped and the scan now keeps. Shard
  manifests (`// ORACLE` lines): 2601 to 2672, 100 keys added and 29 removed by (file, fn), i.e. 71 net new.
- Snapshots: 1529 to 1558 (32 added, 3 removed, 90 changed). 180 screen-level tests changed in body or snapshot.
  133 of them stay green (121 body only, 12 with a changed snapshot); 47 are pending (the 25 of this re-pin and
  22 that were pending before; matched by test name). The 12 green ones with a changed snapshot pass as they are
  (the part of the frame the shard compares is the same, or the port already draws the new one; not read one by
  one):
  `owned_transcript_input_tests::escape_returns_to_latest_without_changing_the_composer_draft`,
  `owned_transcript_tests::fullscreen_composer_mouse_copy_and_input_ownership`,
  `snapshot_tests::shortcut_footer_displays_configured_chords`,
  `sparkle_tests::shortcut_help_hides_visible_sparkles_without_restarting_their_deadline`,
  `sparkle_tests::shortcut_help_preserves_an_unused_sparkle_but_literal_question_marks_do_not`,
  `render_tests::halfwidth_sound_marks_are_truncated_and_rendered_at_a_grapheme_boundary`,
  `mcp_startup::app_server_mcp_startup_failure_renders_warning_history`,
  `web_link_labels_have_a_visible_underline_snapshot`,
  `status_snapshot_uses_default_reasoning_when_config_empty`,
  `incremental_file_citations_preserve_metadata_unicode_and_markdown`,
  `fullscreen_image_previews_follow_layout_without_entering_text_surfaces`,
  `select_mode_renders_cursor_and_scannable_footer_hints`.
- Moves keep their tests (the shard line gets the new file and line), the four renames
  (`RENAMES` in `tools/rtwk-port/oracle-0172/sync.py`) keep theirs:
  `left_respects_editor_and_vim_history_remaps` to `..._edit_history_remaps`,
  `startup_draft_handoff_preserves_literal_and_shell_bang` to `draft_handoffs_preserve_literal_and_shell_bang`,
  `prepared_tree_uses_its_natural_width_and_paints_only_the_footer_viewport` to `prepared_tree_paints_only_the_footer_viewport`,
  and `experimental_features_toggle_saves_on_exit` to `experimental_features_cancel_discards_toggle` (the behaviour
  changed with the name, so it is pending with that cause).
- 0.172 also brings: `/rc` (manage remote control for the local background server), the `/mcp` description with
  `--environment <id>`, cloud task markers (`☁︎`) in the agents command center and the resume picker, group keys
  (next / previous group) in the agents help, ordinary-composer undo and redo, five new keymap actions (composer
  undo and redo, navigation mark_markdown, agents next_group and previous_group), table-cell copy in the transcript
  select mode, `TuiWorkspace` (Stable, enabled by default; S22 is the follow-up task).

## Integrity

- Tree equality at sync: `git diff 3d86e43b0 HEAD -- codex-rs ':(exclude)codex-rs/tui-rtwk'` is empty (checked at
  the head of this branch, after the shard work). The upstream merge is `41a3d5d0f`.
- `BACKEND_REF`, `RTWK_REF` and the port's `Cargo.toml`/`Cargo.lock` are not touched (a diff against `863d9be18`
  of those four paths is empty). The port builds against the backend pin
  (`~/.cache/codexcli/backend-pin-e8ddca3f`: 0.170-780 plus BP-1) and the rtwk pin, not against `codex-rs` of this
  tree; `tests/rules/pin.rs` runs in the rules call of this task.
- Read-path `../tui/src`: the tests that read the oracle's source or snapshots were all run (the broad filter of
  `core/tests/{commands,settings}.rs`, `tests/pages/{commands,cells,agents,resume,usage}.rs`,
  `tests/rules/carried.rs`, `tests/kit_proof.rs`, `tests/services/shell_agents.rs`); the ones the 0.172 oracle
  changed are listed below.
- Generated statistics: `docs/rtwk-port/test-shards.md` is regenerated by `sync.py` (it runs `shards.py`). The
  files the landing regenerates (`map-full` outputs: pending-tests.tsv, unpend/, port-map.md) are not edited here.
- The 0.172 binary: `~/.cache/codexcli/oracle-bin-0172/codex` (`codex-cli 0.172.0`, sha256
  `f30a99714dc984876864239ef60563949b1e21421a7c9180422f51fd39186bc6`, the release binary of the tag). It is not
  swapped into `oracle-bin`: the shared 0.170 binary stays live until a person says so. The `--version` text in
  `cli_help` (`version.txt` x2 and the comments) and `cells_2.rs` (`>_ OpenAI Codex (v0.172.0)`) say 0.172.0.
- PTY: not run here (no pty run in this task). The preflight (`/private/tmp/codex-0172-review.8WlO0Y`) ran the
  mock-model PTY scenarios `markdown`, `multi-turn`, `text-1000` on the 0.172 oracle with `--no-daemon`: all PASS
  (`release-pty-embedded.json`). The packaged binary with the default daemon did not finish `markdown` in that
  environment (`ps` answered `Operation not permitted` while the app server started: a limit of the checking
  environment, `pty-package-default/markdown/oracle/early-exit-1.ansi`); a daemon launched elsewhere is unchecked.

## What entered as pending, with its cause

Shards (`tests/oracle/*.rs`), written by `tools/rtwk-port/oracle-0172/sync.py` (new tests; the cause is per oracle
file, `CAUSES`) and `pend.py` (the 25 tests whose oracle changed and whose frame the port fails: the cause names the
changed body or snapshot and the first line of the failure). Each marker reads `oracle 0.172 ...` and names the
slice that owns the test.

- 26 changed tests (25 by `pend.py`, the renamed one by `sync.py`): the elicitation and question forms (clipped width, boolean form, generic URL), the MCP inventory
  and the active MCP call, the three cyber-policy error frames (the Learn more link is the Daybreak article of
  0.172), image generation history, provider errors, the experimental features popup (six tests: layout, loading,
  available, discovery, empty/error, wrap boundary; cancel now discards the toggle), quick dials (empty), the status
  line setup, the shortcut overlay and footer snapshots (five tests), the agents navigation help, the resume table
  (cloud marker).
- 71 new tests, by area: composer (undo and redo, slash arguments, reconnect, status surface), the shortcut overlay
  keyboard diagram, transcript select mode and table copy, document links, markdown tables, async questions,
  archived views, backend banners, startup drafts, `/rc`, the status indicator, status-line resources.
- Remaining by owner: chat-live 280, dialogs-pane 57, ui-pane 30, chat-nav-pane 21, routes-lists 9, mouse 1,
  onboarding 1, startup-flow 1, startup-prompts 1 (`summary.py --junit`, total 401).

Tests that read the oracle outside the shards (the cause stays in the test, next to the entry):

- `core/tests/commands.rs` and `tests/pages/commands.rs`: `/rc` is `NOT_CARRIED_FROM_0_172` (the registry is
  compared without it; `the_commands_the_repin_left_out_are_absent` fails once the port has it), and the `/mcp`
  description is `DESCRIPTIONS_AHEAD_OF_THE_PORT` (the 0.172 text and the text the port draws, both asserted).
- `tests/rules/carried.rs`, `KNOWN_DRIFT`: the carried `matches_query` and `is_overview_thread` of
  `agents_overview_discovery.rs` (the oracle matches the id and the branch too and split the predicate in
  `is_visible_in_agents_overview` and `is_overview_root`). An entry fails when the carried item equals the oracle
  again or its marker went, so it cannot outlive the carry.
- `#[ignore = "oracle 0.172 changed ..."]` (the snapshot the oracle changed, and why): `core/tests/settings.rs`
  `picker_content_snapshot` (the keymap picker counts), `tests/pages/cells.rs` `the_astra_form_names_astra` (the
  Learn more link), `tests/pages/agents.rs` `live_center_columns`, `live_center_navigation_and_complete_hints`,
  `live_center_hints_follow_configured_bindings`, `tests/pages/resume.rs` and `tests/kit_proof.rs`
  `mixed_backend_resume_table_snapshot`, `tests/kit_proof.rs`
  `the_agents_help_equals_the_oracle_with_the_delete_label` (cloud marker, group keys, `backspace` label).
- A stale `#[ignore = "not in oracle 0.170.0 ..."]` in `tests/sheets/dialogs.rs` is removed: the test it guarded
  is in the 0.172 oracle.
- `tests/services/shell_agents.rs::enter_shows_the_session_page_before_the_resume_reply` failed once in a loaded
  run of the broad filter ("never saw loading page in 30 s") and passed alone five times and again in the second
  broad run. It does not read the oracle; it is a timing flake of the live harness under load (the screen showed
  the command center, the Enter was not yet acted on), not an effect of the re-pin.

## Dependency migration: the exact blocker (not done here)

The task keeps `BACKEND_REF` and `RTWK_REF`. The 0.172 oracle cannot be carried verbatim onto the backend pin
(`e8ddca3f`, 0.170-780 plus BP-1) in the places the agents overview touches:

- `Thread.cwd` is `AbsolutePathBuf` in the pin's `app-server-protocol` (`v2/thread_data.rs:268`) and
  `LegacyAppPathString` (`codex_utils_path_uri`) in the 0.172 protocol (`v2/thread_data.rs:207`). The oracle's new
  `matches_query` formats `let cwd = &thread.cwd;` with `{cwd}`: `AbsolutePathBuf` has no `Display`, the carried
  copy writes `thread.cwd.display()`. A verbatim carry needs the migration of the protocol crates.
- `ThreadListParams.included_thread_ids` (0.172, `v2/thread.rs:1493`) is not in the pin: the oracle's list calls
  and the port's cannot stay one text.
- `attached_to_thread_id` exists in the pin, so `is_visible_in_agents_overview` could be carried; it is not, because
  its caller (the root predicate with the new discovery pages) is the agents slice's feature work.

- The patch tables: `[patch.crates-io]` and the tungstenite table of the 0.172 `codex-rs/Cargo.toml` pin other
  revisions than the pin's (crossterm `ed1cdab3` against `37ca4a27`, tokio-tungstenite `7447c427` against
  `7a920470`, tungstenite `bc589d68` against `e19950ef`); the port's `Cargo.toml` keeps the pin's, so it resolves as
  the backend does. `tests/rules/pin.rs` compared the port's tables with `codex-rs/Cargo.toml` of this tree, which is
  now the oracle's tag: it compares them with the backend pin's (`the_patch_tables_are_the_backend_pins_verbatim`,
  green), and `the_oracle_trees_patch_tables_still_differ_from_the_pin_until_the_migration` records the difference
  and fails when it is gone (the migration done), so the entry cannot outlive it. The audit table `reviews/adr-audit.md`
  (row 001) still names the old test.

The preflight's trial (`migrationTrial172`: the backend patch series cherry-picked onto 0.172, source and tests clean)
says the migration itself is possible; it is a separate task with its own area.

**Done (backend-0172, 2026-11-29).** `BACKEND_REF` is `5ac295bf0499a87e90bbef079332b0e73d16469a` (the series on
`rust-v0.172.0`, branch `codex/backend-runtime-metrics-0.172`), the pin `backend-pin-5ac295bf`. The port follows the
0.172 protocol: `Thread.cwd` is `LegacyAppPathString` everywhere (`.to_string()`/`.as_str()` for the text, the host's
`task_folder` converts with `AbsolutePathBuf::try_from`), `ThreadListParams.included_thread_ids` is `None` as the
oracle's lists set it, `matches_query` is carried verbatim, `ListMcpServerStatusParams.environment_id` and the Bedrock
`provider_id` are `None`, `SandboxPolicy::try_to_core`, `ServerRequest::CurrentTimeRead` is gone from the protocol,
the host's status profile reads the canonical profile's legacy projection, and `format_network_constraints` carries
`transparent_tcp`. The patch tables of `Cargo.toml` are the pin's and the oracle tree's. The test
`the_oracle_trees_patch_tables_still_differ_from_the_pin_until_the_migration` is deleted as designed; only
`is_overview_thread` stays in `KNOWN_DRIFT` (the agents slice's discovery pages are feature work).

## Re-running

From the repository root: `python3 -I tools/rtwk-port/oracle-0172/sync.py --check` (the shards are in step with the
oracle), `python3 -I tools/rtwk-port/oracle-0172/pend.py JUNIT` after `acargo nextest run --profile oracle` (a red
nothing explains is listed; at the end of this task: 0 pended, 0 unexplained). The result of the last run:
`summary.py --junit` gives 1967 pass / 354 n/a / 401 pending / 0 todo / 0 red / 0 stale / 24 delta of 2746.
