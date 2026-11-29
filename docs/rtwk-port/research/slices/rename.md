# Slice S1: `/rename` on rtwk (tm `slice-rename`)

Assignment: rewrite `/rename` (name prompt with a model-suggested title, the `thread/name/set`
RPC, the queue hold, the cut-off of stale answers) as natively on rtwk as it goes, and measure it
against the oracle and against the port as it was. Hypothesis: loc `rename` <= 350.

**Result: 520 production lines, not <= 350. The hypothesis is not confirmed. The review's target
(a UI-owned dialog, `Action::RenameThread`, no `Wish`/`Interest`) was assessed and NOT built:
it needs hub doors the ratchets refuse (section 4).** What is built is a lean `Feature` slice, 18 %
smaller than the old one, with every acceptance test green.

## 1. Comparison row

`python3 -I tools/rtwk-port/loc/loc.py --files rename` (comments stripped; the boundary is the
oracle's 300-line set, see `features.spec`; the port side is `core/src/features/rename/**` +
`src/features/rename/**`).

| | oracle | port before | port now | review's target |
|---|---|---|---|---|
| production LOC | 300 (188 of it is `thread_title.rs`) | 637 | **520** (title.rs 132 + strings 20 unchanged; the rest 485 -> 368) | not built |
| LOC without the title generator | 112 | 485 | 368 | -- |
| files / modules | 5 files in 4 modules (`interaction`, `app_server_session`, `session_flow`, `chatwidget`, `thread_title`) | 5 (`core/.../rename/{mod,title}.rs`, `src/.../rename/{mod,prompt,strings}.rs`) | 4 (`prompt.rs` folded into `mod.rs`) | -- |
| state owners and sync | `ChatWidget` (`thread_name`, `thread_rename_block_message`), the prompt view, `App` (title tasks by thread); no sync, one writer per field | app `State.{titles, generation}`, `ThreadPart.{prompt, awaiting, rename_generation, pending_name}`, the Interest counter, the wish queue, `chat.name`: five owners synced by Wish/Interest/ThreadIntent | app `State.{prompts, title}`, `ThreadPart.{prompt, awaited, latest, requests}`, the Interest counter, the wish queue, `chat.name`: still five owners, fewer fields (no per-thread titles map, `pending_name` and `rename_generation` merged into `latest`/`requests`) | dialog (UI) + thread slot + `ThreadModel.name`: three |
| layers | 2 (chat widget, app dispatch) | 4 (prompt widget, app feature hub, thread reducer, RPC table) | 4 | 3 |
| framework workarounds | -- | `Intent::Command` (the slash relayed as an intent), `Submit` thread intent relaying the prompt's name to the RPC, generation check in the widget's `Msg`, `pending_name` beside `awaiting`, `Wish::Name`/`Interest::Title` one-variant enums | removed: `Intent::Command`, `ThreadIntent::Submit`, the widget's own gen check, the titles map, one-variant enums. Left: the eight hub entries (`Intent`, `ThreadIntent`, `Command`, `Reply`, `Ctx`, `Note`, `Wish`, `Interest`), `wire`/`decode`, `Interest` as the door of the suggestion ask | none of Wish/Interest/Intent; `Interest` only for the suggestion request, if at all |
| agent time | -- | (first port, not measured) | one session over two contexts, not instrumented; roughly half of it went to assessing the review's target | -- |
| parity | -- | 7 acceptance tests | 7 acceptance tests + the 82 core tests of `rename_prompt`/`slash_door`/`queue` | -- |

### The review's three counts

| | oracle | port before | port now |
|---|---|---|---|
| types (named, of the feature) | 1 struct (`GeneratedThreadTitle`) + 2 variants (`AppCommand::SetThreadName`, `AppEvent::SuggestThreadName`) + 1 field | 16 (`Rename`, `Intent`, `ThreadIntent`, `Command`, `Reply`, `Ctx`, `Wish`, `Interest`, `State`, `ThreadPart`, `Gen`, `Note`, `Said`; UI `NamePrompt`, `NamePromptState`, `Msg`) | 15 (the same minus `Msg`; `Reply` is `Ack`) |
| routing steps, Enter to RPC | 5: prompt closure, `AppEvent`, event dispatch, op routing, `thread_set_name` | 11: `TextPrompt` submit, `Msg::Submit` (gen check), `verb`, `Intent::Set`, `Feature::intent`, `AppCx::thread`, `ThreadEv::FeatureIntent`, `thread_fact`, `thread_intent`, `ThreadCx::request`, RPC | 9: `TextPrompt` submit, `NamePrompt::update`, `verb`, `Feature::intent`, `AppCx::thread`, `ThreadEv::FeatureIntent`, `thread_fact`, `thread_intent`, `ThreadCx::request` -> RPC |
| state owners | 3 | 5 | 5 |

The count is honest: the route got two steps shorter and the types one fewer, but the shape is the
same. A ceremony that is a property of the framework (`Feature` with its hub enums) cannot be
rewritten away inside the slice.

## 2. Where the 520 lines are

- `title.rs` 132 (pure schema/prompt/parse of the title, oracle's `thread_title.rs` has 188) and
  `strings.rs` 20: inherent, unchanged.
- `suggestion()` 45: reads the transcript and the account for the ask; inherent.
- RPC, queue hold, stale cut-off (`ThreadPart`, `thread_*` hooks): ~75; inherent in what
  the feature must do, though a plain reducer would hold it in about 40.
- Ceremony: the `Feature` impl's thirteen associated types, the eight hub enums' definitions and
  docs, `wire`/`decode`, `rpc_list!`: ~110; the dialog widget 82 with `Wanted<Interest>`.

## 3. What was changed (all by hand; no script: one feature, no repeated pattern)

- `Intent::Command` is gone: `Feature::slash` hands over the arguments (`slash.into_args()`), the
  `Intent` is only the prompt's answer `{thread, generation, name}`.
- `ThreadIntent` is `Prompt / Closed / Rename{name, prompt}` (was `Set / AwaitName / CancelName /
  Submit`): the thread fact decides if a prompt's rename is still wanted (`thread_fact` passes it
  on or drops it), so the `Submit` relay and the widget's gen check are gone.
- The queue hold is `ThreadPart::awaited` (the prompt's rename) and the answer cut-off is `latest`
  (the newest request names the thread); `awaited` and `latest` are separate so a later direct
  `/rename x` does not release the prompt's queue hold (`a_direct_ack_preserves_a_prompts_queue_hold`).
- `State.titles` (a map per thread) is one `Option`: a modal prompt is one at a time.
- `NamePrompt` is a `StatefulWidget` whose build selects the suggestion with
  `select::<FeatureStates, _, _>` and hands it to the shared `TextPrompt`; `Wanted` raises the
  `Interest`; `Msg = Rc<str>`; `update` sends the verb and `close_dialog`s.
- `core/src/app/features.rs:485` (`interest.thread` is a field now) and
  `core/tests/rename_prompt.rs` follow the new types.

## 4. Without `impl Feature`: not possible this round, and why

Every door into the hubs is reachable only through an `impl Feature` registration, and
two rules refuse to widen them:

- `tests/rules/hub_budget.txt` (`hub_enums_only_shrink`): the hub enums (`FeatureIntent`,
  `FeatureWish`, `FeatureInterest`, `FeatureCtx`, `FeatureCommand`, ...) may shrink, never grow.
- The registry (`build.rs`) requires an `impl Feature` in every directory of
  `core/src/features/<f>/`: a no-`Feature` `/rename` is not a feature directory, it is
  `core/src/threads/` plus `src/pages/session/`.

A rename with no `impl Feature` and the review's route (`RenameDialog` -> `Action::RenameThread
{id, name}` -> thread reducer -> `Effect::SetThreadName` -> RPC -> `Result` -> `ThreadModel`) needs
these doors, none of which exists outside a `Feature`:

| door | for | today |
|---|---|---|
| `ThreadEv` variant (`RenameRequested`) / `Action::RenameThread` | the reducer takes the user's name | only `ThreadEv::FeatureIntent` |
| `ThreadCtx` variant (`SetName(Gen)`) | the RPC's answer reaches the reducer | `ThreadCtx::Feature` |
| `Command` variant (`SetThreadName`) | the wire request | `FeatureCommand` |
| `AppCtx` variant | the title's structured turn answers | `AppCtx::Feature` |
| `NoteKey` variants (3) | `Thread name cannot be empty.` etc. | `NoteKey::Feature` |
| `Intent` | the dialog's answer, if it passes the app | `FeatureIntent` |
| hand arms in `threads.rs`, `queue.rs` | the hold and reconnect | `model.features.rename.*` |
| a structured-turn route outside `Feature` | the title suggestion | `AppCx::structured_turn` |

About eight new variants over at least six hub enums: with the ratchet it is a change to the
framework, not to the slice. It was not
done here: a hand-in that raises the hub budget would be the opposite of the architecture
objective, and a half of it (the dialog UI-owned, the RPC still in a `Feature`) leaves two writers.

## 5. Review's target: what is NOT achieved, and the next step

Not achieved: the UI-owned dialog, `Action::RenameThread`, the removal of `Wish` and `Interest`,
the 3-owner / 3-layer shape, the <= 350 hypothesis.

What is kept as the review demands: queue blocking (`holds_queue`), the stale cut-off by request
number (`latest`; the prompt's generation is a separate thing and is kept, because the title and the
rename of a re-opened prompt are different asks), reconnect (`connection_lost`), the server's
name updates (`name_updated`, `publish_name`), a single writer (`ThreadPart`, set only from the
reducer), the RPC and its errors in the core.

Next step, in order, each a hand-in of its own:

1. UI: `src/pages/session/actions.rs` intercepts `Outcome::Session{Rename}` (bare `/rename`),
   opens the dialog through the `Navigator`, and returns `queue::opened_by` so the queue waits
   while it is open (the generic modal stop is already there). `Wish` goes.
2. Core: an explicit reducer field in the chat slot (or a new `threads::rename` module) owns
   `awaited`/`latest`/`requests`, with `ThreadAsk::Rename` (or one new `Command`) and one
   `Action::RenameThread{id, name}`; `holds_queue`/`name_updated`/`connection_lost` are its
   methods, as today. `Intent` and `ThreadIntent` go.
3. The title suggestion becomes a structured turn that is not a `Feature` (the structured-turn
   door is the only open question: `AppCx::structured_turn` answers into `FeatureCtx`);
   `Interest` stays only there, if at all (a `FutureBuilder` over the ask might drop it: not tried).
4. Rewrite `core/tests/rename_prompt.rs`: it pins wishes and interests heavily today.
5. Delete `core/src/features/rename/` but `title.rs` (moved); `rename` is then ~300 lines,
   the oracle's.

## 6. Parity (verified in this worktree)

- `oracle` shards `chat_commands_2::`, `cells_1::`, `chat_status_2::`, `guards::`: 177 of 183
  pass; the six failures are pending markers outside this task (`slash_rc_arguments_direct_user_to_menu`,
  `built_in_statusline_accepts_a_second_enter` (0.172 re-pin), `chatwidget_tall`,
  `chatwidget_markdown_code_blocks_vt100_snapshot` (G73), `mcp_inventory_connection_states`,
  `cpp_module_extensions_use_cpp_highlighting` (G-syntax)).
- The seven acceptance tests pass: `chat_commands_2::slash_rename_*` (4),
  `queued_bare_rename_drains_next_input_after_name_update`,
  `cells_1::ui_snapshot_apply_update_with_rename_block`,
  `chat_status_2::renamed_thread_footer_title_snapshot`.
- `-p codex-tui-core --test all` `rename_prompt::`, `slash_door::`, `queue::`: 82 pass.
