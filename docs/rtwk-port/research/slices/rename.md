# Slice S1: `/rename` on rtwk (tm `slice-rename`)

Assignment: rewrite `/rename` (name prompt with a model-suggested title, the `thread/name/set`
RPC, the queue hold, the cut-off of stale answers) as natively on rtwk as it goes, and measure it
against the oracle and against the port as it was. Hypothesis: loc `rename` <= 350.

**Update (tm `rename-native`, section 7): the second experiment, without `impl Feature`, is built.
Sections 1 to 6 are the first slice as it was handed in (the `Feature` version) and are kept as the
record; sections 4 and 5 are superseded by section 7.**

**Result of the first slice: 520 production lines, not <= 350. The hypothesis is not confirmed. The review's target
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

## 7. Native: `/rename` without `impl Feature` (tm `rename-native`)

What was built, from the rules up. The rules first: `hub_enums_only_shrink` is
`hub_enums_stay_decomposed` (a hub enum that must carry one verb says which deleted path pays for it,
`grew 1 by core/src/features/rename`; no unlisted enum over 30 variants) and the registry accepts a core
module that is not a `Feature`. Then the feature:

- **Domain, `core/src/threads/naming.rs` (120):** the thread's name and what naming keeps of it are a fact
  of the conversation: `ThreadCore.naming` (`name`, open `prompts`, newest `epoch`, the title `suggestion`,
  the `awaited` rename, the `requests` count), next to `compaction` and `safety`. One writer, `threads::apply`:
  its `ScreenIntent` arm offers the intent to `naming::take` (the same shape as `queue::apply`: it returns what
  is not its own) and `naming::observe` reads the server's name from the chat's events (`Metadata`, `Name`)
  before the screen sees them. One typed intent, `chat::ThreadIntent::Naming(Step)` with
  `Step::{Open, Close, Rename(String), Suggested{epoch, title}}`. The RPC is `chat::Command::Rename` -> the
  existing `ThreadRpc::Rename`, correlated by `ThreadFx::request` and `chat::Ctx::Rename{request, name}`; its
  reply is read in `apply_ev`'s `Reply` arm (`naming::answered`).
- **App, `core/src/app/naming.rs` (87):** the title run only (it needs the transcript and the account): `open`
  begins a structured turn with `Owner::Title{thread, epoch}` (`structured::Runs`, the `Owner` enum replaces the
  feature-only context), `title_done` tells the thread `Step::Suggested`; `rename` is the typed intent for
  `/rename <name>` and the session-start name.
- **UI, `src/pages/session/rename.rs` (96):** the dialog and its draft are UI state (ADR-013): `RenameDialog` is
  a `StatefulWidget` over the shared `TextPrompt`; `did_change_dependencies` tells the thread `Open`,
  `update` tells it `Rename(name)`, `dispose_with` tells it `Close` (the thread counts open prompts, so an
  unmount from any cause lets the queue go); `build` only reads the thread's `suggestion` with
  `select::<ThreadModel, Suggest, _>`. No `Wish`, no `Interest`, no feature registration. The page intercepts
  a bare `/rename` like `/vim` (8 lines in `actions.rs`, the opener returns `queue::opened_by`).
- **Dispatch:** `SessionIntent::Rename{name: Option<String>}` and `Notice::RenameInSide` (`Side conversations
  cannot be renamed.`) in the command dispatch; `/rename x` before the session exists names it at start.
- **Gone:** `core/src/features/rename/`, `src/features/rename/`, the `FeatureInterest::Rename` owner, `Wish`,
  `publish_name`/`published_name`, `resume_after_rename`, `ThreadPart.name` (the chat screen no longer owns
  the name), `thread_name_empty`.

### The four columns

`python3 -I tools/rtwk-port/loc/loc.py --files rename` from the worktree root (comments stripped). The port
side of the `rename` boundary in `features.spec` is now the files the rename owns; what it added to shared
files is counted by `git diff -U0 6ce766995 HEAD` over production files (code lines, comments and blanks left
out), because a native feature has no directory.

| | Original (oracle) | Port before (first port) | First slice (`Feature`) | Native (`rename-native`) |
|---|---|---|---|---|
| production LOC, own files | 300 (188 `thread_title.rs`) | 637 | 520 | **435** (title 132, naming 120, UI 96, app 87) |
| plus what it added in shared files | -- (in the same widgets) | not counted | 78 lines of plumbing in shared files (the lines this task replaced) | **121** (threads.rs 33, structured.rs 18, chat.rs 16, dispatch.rs 9, actions.rs 8, session.rs 7, app.rs 7, strings 7, rest 16) |
| total, everything the rename needs | 300 | 637+ | ~598 | **~556** (without the title generator: oracle 112, native 424) |
| types of the feature | 1 struct + 2 variants + 1 field | 16 | 15 | **5** new (`Step`, `Suggestion`, `Naming`, `RenameDialog`, `RenameState`) + `Owner` + 5 variants of hub enums (`ThreadIntent::Naming`, `Command::Rename`, `Ctx::Rename`, `SessionIntent::Rename`, `Notice::RenameInSide`); no `Wish`, `Interest`, `Intent`, `Reply`, `Note` entry |
| routing steps, Enter to RPC | 5 | 11 | 9 | **6**: `TextPrompt` submit, `RenameState::update`, `apply_ev` -> `naming::take`, `naming::apply`, `ThreadFx::request` + `chat::thread_ask`, RPC |
| state owners | 3 | 5 | 5 | **3**: the dialog (UI, its draft in `TextPrompt`), `ThreadCore.naming` (the one writer is `threads::apply`), the app's structured `Runs` (the title turn) |
| files touched (production) | 5 files of 4 modules | 5 | 4 | 4 own (`threads/naming.rs`, `threads/naming/title.rs`, `app/naming.rs`, `pages/session/rename.rs`) + 22 shared files with a few lines each (14 core, 8 UI), 3 files deleted |
| entries in the `Feature` hubs (`FeatureIntent`, `FeatureWish`, `FeatureInterest`, `FeatureCtx`, `FeatureCommand`, `FeatureNote`, ...) | -- | 8 | 8 | **0** (no `impl Feature`) |
| guarantees kept | -- | 7 acceptance tests | 7 + 82 core | 7 acceptance + 21 `rename_prompt` core + `slash_door`, `adr003`, `queue`; same behaviour, see below |

### Why 556 and not 350

The hypothesis is not confirmed (and the original's 300 is itself 188 of title generation that the port
needs unchanged: 132 in `title.rs`). Without the title generator the native version is 424 against 112
(the oracle writes the closure of the prompt, an `AppEvent` and a `thread_set_name`, and mutates widget fields
directly). The 424 are four pieces:

- **The typed door instead of a closure (121, in shared files):** `Step`'s door in `apply_ev`, the `Owner` of
  structured turns (18), `Command::Rename`, `Ctx::Rename`, `ThreadIntent::Naming`, the `thread_ask` arm (16 in
  `chat.rs`), the dispatch arms and `Notice::RenameInSide` (9), the strings (7), the UI interception (8): the
  port's layers (UI crate, serializable core events, one writer) need a type at each border; the oracle has
  none.
- **The thread's facts (120, `threads/naming.rs`):** `Naming` with `prompts`, `epoch`, `awaited`, `requests` and
  its `observe`/`take`/`apply`/`answered`/`connection_lost`: the guarantees that the oracle gets from a single
  thread of control (the queue waits while a prompt is open or the rename is unconfirmed; only the newest title
  and the newest rename count; a lost connection forgets the wait; a refused rename is the thread's failure).
- **The title run (87, `app/naming.rs`):** the run reads the transcript and the account, so it cannot be the
  thread's; it is begun, answered and cut off by the epoch.
- **The dialog (96, `pages/session/rename.rs`):** a stateful widget that tells the thread when it opened,
  submitted and went (the mount/unmount edges that the oracle's view stack gives for free).

None of it is a framework: no new universal mechanism, no macro; each piece is a plain module of the layer it
belongs to. The gain is not the line count (about 7 % under the first slice, 4x the oracle's non-title
lines) but the shape: three owners and one writer instead of five, no entry in any `Feature` hub enum
(the rules that refused this in the first round now say what a hub enum may grow by), the name a fact of the
conversation instead of the chat screen's, and the UI crate holding only the dialog.

### Guarantees kept (pinned by the tests named in section 6)

The queue waits while a name prompt is open and until the server says the submitted name or answers
(`queued_bare_rename_drains_next_input_after_name_update`, six settlements: notify, acknowledge, refuse,
cancel, restore-prompt, restore-submitted); only the newest title and the newest rename count (`epoch`,
`requests`); a connection loss ends the wait; the refusal of a rename is the thread's error; `/rename x`
renames at once, in a side conversation it says `Side conversations cannot be renamed.`; a bare `/rename`
before the session exists says so; the footer and the window title follow the name
(`chat_live_1::live_app_server_manual_thread_name_*`, `chat_status_2::renamed_thread_footer_title_snapshot`).

### Known debt, outside this task

`name` is now in `ThreadCore.naming` (a property of the conversation, as the review asked). `cwd`, `model`,
`provider`, `forked_from`, `path`, `daybreak` are the same kind of fact and still sit in `chat::ThreadPart`
(the chat screen's slot); moving them is the same change as `name` was (an `observe` in `ThreadCore` over the
chat's `Metadata`/`Settings` events, and the readers in the UI and the status card) and is not done here.
A second oddity found on the way: `thread_shape` in `pages/session/session/frame.rs` lists by hand the
parts of the thread the page rebuilds on (a 12-tuple, the limit of tuple equality); the name had to be added to
it. A page that read the thread through `select` at each use would not need the list.
