# Pilot: `/rename` simplified inside ADR-002/003/013 (tm `pilot-rename-simplify`)

Pilot of `core-session-simplification-plan-2026-11-29.md` section 9 step 1: items 6.1 (the queue hold by
the ADR-003 protocol instead of `naming.prompts`), 3.2/6.3 (the title suggestion is a request record),
2.1-2.3 (one decision place, one reader of the reply, the words in the UI). Foundation unchanged: no
rtwk edit, no new trait/registry/macro, no universal `update`, no ticket with a handler, no new
intermediary type, no new hub variant.

Result in one line: the behaviour is the oracle's (and closer to it than before), seven entities and
four hooks are gone, production code is +16 diff lines (not less), the doors went 9 -> 8 by the
section-C.1 list (the target of 5 is not reached, see 3).

## 1. Design (written before the first edit; the one change is marked)

How I would write `/rename` from scratch on rtwk:

- **One decision place: the page** (`pages/session/rename.rs::run`, called from the one `actions.rs`
  arm). A name given -> `Naming(Step::Rename(name))` to the thread. None -> the page shows the dialog.
  `S::Rename` in `app/session.rs` and the two `Rename` arms of `commands/dispatch.rs` are gone (the
  page owns the command like `/vim`); `Notice::RenameInSide` is gone, the string table words
  `UnavailableInSide(Rename)` (2.3).
- **The dialog** is a `StatefulWidget` over the shared `TextPrompt`, with the title read by
  `select::<ThreadModel, Suggest, _>` from the thread's request record `naming().title()`
  (`Remote<Option<String>>`: `Loading(None)` waiting, `Ready(Some)` suggested, `Ready(None)` nothing to
  say). Its `State::update` tells the thread the name submitted. The prompt closes itself.
  *Changed from the first design:* the design had a `StatelessWidget` and a `DialogResult` read by a
  spawn on `ChatState`. Rule R1 (`r1_spawn_paths_are_the_shells`) forbids a spawn in a page, so the
  dialog got a `State` whose `dispose_with` says the dialog is gone (one `ModalFinished`).
- **The hold is the ADR-003 protocol of every queued modal** (M1): the queue issues the operation
  (`DueCommand::rename_hold()` -> `ModalOperation::Rename`, `ModalKind::Rename`), the page says it opens
  (`QueueEvent::opening_modal`), the dialog says it is finished (`ModalFinished`, from `dispose_with`);
  a thread switch is `ModalOwnerLeft` and a late `ModalFinished` still releases. A typed `/rename`
  holds nothing (oracle: only the queue's drain looks at an open popup).
- **The title is a record under its ask number.** `Step::Suggest` (was `Open`) does `epoch += 1` and
  `title = Remote::loading()`; the structured turn answers `Suggested{epoch, title}`, taken only when
  the epoch is current (the stale-answer guard stays ticket + epoch). `Suggestion`, `prompts`,
  `awaited`, `holds_queue`, `Step::Open/Close` are gone.
- **The RPC reply is read in one place**: `threads.rs` -> `naming::answered`. The dead `Ctx::Rename`
  exclusion in `chat::apply_reply` is gone.

## 2. What the oracle says (behaviour only)

- `show_rename_prompt` (`chatwidget/interaction.rs`), `thread_title.rs`: unchanged behaviour of the
  dialog and the suggestion.
- The hold: `on_modal_or_popup_closed` (`chatwidget/input_flow.rs:133`) drains the queue when the
  popup closes; `on_thread_name_updated` (`session_flow.rs:449`) drains too. The oracle does not wait
  for the server to say the name. The old port held until the reply (`naming.awaited`): that was not
  the oracle (see 5, test 1).

## 3. Doors (queue section C.1)

The list: UI -> `Hs` -> `cx.emit` -> `Intent` -> `AppEv::Intent` -> `apply_intent` ->
`FeatureIntent`/`ThreadIntent` -> `Command`+`Ctx` -> `Reply` -> reply parse (nine arrows).

| form | before | after |
|---|---|---|
| `/rename <name>` | 9, plus a second function between `apply_intent` and the thread step (`session_intent` arm -> `naming::rename`) | 8 (`rename::run` -> `Hs.thread_screen` -> `emit` -> `Intent::ThreadScreen` -> `AppEv::Intent` -> `apply_intent` -> thread step -> `Command`+`Ctx` -> `Reply` -> `answered`; the app arm is gone) |
| bare `/rename`, typed | the page, then three round trips to the app (`Open`, `Rename`, `Close`) | the page opens the dialog with no door; two round trips (`Suggest`, `Rename`) |
| bare `/rename`, queued | as typed, plus `prompts` and `awaited` read by `send_next` | as typed, plus two (`opening_modal`, `ModalFinished`) which the queue protocol needs |

**The target "9 -> <= 5" is not met.** The five arrows `Hs` -> `emit` -> `Intent` -> `AppEv::Intent` ->
`apply_intent` are the ADR-003 ingress (`app/view.rs:86-89`: one closure, `app.send(AppEv::Intent(..))`),
which the plan keeps ("foundation unchanged"). Counted as one door (the closure), the named form is
5; counted by the list, 8. I report the list number. What the pilot removed is the decision and the
hold living in several places, not the ingress; if the measure stays "<= 5 by the list", it needs the
ingress to change (an ADR question, not a pilot one).

## 4. Entities

Removed (15): `Step::Open`, `Step::Close`, `Suggestion`, `Naming.prompts`, `Naming.awaited`,
`Naming::holds_queue`, `naming::connection_lost`, the hook in `threads::apply_with_receipt`
(`naming_held`), the line in `queue::send_next`, `observe`'s release, `Notice::RenameInSide`, the two
`Rename if cx.side_conversation` arms of `dispatch`, the app arm `S::Rename`, the `Ctx::Rename`
exclusion in `chat::apply_reply`. (`Step::Open` is renamed `Suggest`, `suggestion()` is `title()`.)

Added: the three variants the M1 enums need for a kind (`ModalKind::Rename`, `ModalOperation::Rename`,
`ModalReceipt::Rename`, the last two are the one-per-kind arms of `queue/modal.rs`), `DueCommand::
rename_hold` (one fn), and `RenameState` (the dialog's state: the `Hs` door and the hold, for
`dispose_with`). The brief said "added 0 except the `ModalKind` variant": **three variants and one
state struct were added**, not one. The state struct exists because of R1 (no page spawn); the two
extra variants are how `ModalOperation`/`ModalReceipt` carry a kind.

Weakened: `QueueEvent::opening_modal` was `pub(crate)` ("issued only by the queue owner") and took the
address; it is `pub` and takes no address (it is `fx.address()` in the apply arm, the same value). The
page, not the queue, says the dialog opens. The type of the hold (`ModalOperation`) can only be made
by `DueCommand::rename_hold`, so a page cannot invent one.

No new hub variant: `Intent`, `ThreadIntent`, `AppEv`, `ThreadEv`, `Command`, `Ctx` unchanged (variants
removed: `Step::Open/Close`, `Notice::RenameInSide`). `actions.rs` is not larger (budget 471),
`app.rs` and `threads.rs` are not larger (`threads.rs` -7 lines).

## 5. Tests: origin of every changed or deleted test

Oracle tests (`codex-rs/tui`) checked against the port's:

1. **Changed: `tests/oracle/chat_commands_2.rs::queued_bare_rename_drains_next_input_after_name_update`**
   (oracle `chatwidget/tests/slash_commands.rs:529`). The oracle test asserts: after Enter the
   `SetThreadName` op is sent; after the name notification the queued turn is submitted. It does *not*
   assert that no turn is sent between. The port's script added `assert_no_turn()` after Enter and
   after an unrelated name notification, which **pins the port's own behaviour (hold until the reply),
   not the oracle's**. Both removed; after Enter the turn is asserted (the oracle drains at popup close).
   The oracle's assertions (set name sent, turn after the notification, queue empty) all still hold.
2. Not changed, green: the `slash_rename_*` oracle ports (prefill, suggestion arrives, manual edits kept, empty start) and the inline-rename half of the test of 1.

Port-authored tests (no oracle original; they pinned the old model):

3. **Deleted `a_late_answer_after_the_prompt_closed_goes_nowhere`** (`core/tests/rename_prompt.rs`):
   pinned `Step::Close` and `prompts`. The remaining `a_prompt_opened_again_does_not_take_the_earlier_answer`
   pins the same guard (stale answer by epoch).
4. **Deleted `closing_an_earlier_prompt_does_not_cancel_its_replacement`**: pinned the `prompts`
   counter. The equivalent for the queue is the token of the thread (`a_modal_result_only_settles_the_queue_of_its_original_thread`).
5. **Deleted `a_direct_ack_preserves_a_prompts_queue_hold`** (and its helper `is_start_turn`): pinned
   `naming_held`/`awaited` (hold until the server's reply, not the oracle).
6. **Changed (mechanical)**: the other tests of `rename_prompt.rs`: `Suggestion::Said/Waiting` -> the
   `Remote` record, `Step::Open` -> `Suggest`, `submit` -> `rename`, `RenameInSide` ->
   `UnavailableInSide(Rename)`; `rename()` tells the thread `Step::Rename` (the page's act). Each
   assertion is kept; the assertions on `holds_queue()` are deleted with the method.

New tests:

- `core/tests/queue.rs`: `a_queued_bare_rename_holds_the_queue_until_its_dialog_closes` (oracle
  `queued_bare_rename_drains_next_input_after_name_update`: the queue waits while the dialog is open
  and goes on when it closes), `a_rename_dialog_left_open_by_a_thread_switch_still_releases_its_queue`.
- `tests/pages/rename_queue.rs` (`// test root: pages`): `a_name_dialog_left_by_a_thread_switch_still_releases_the_queue_when_it_is_gone`
  (a dialog that is not unmounted by a conversation switch still releases its hold; the oracle has
  no such switch).

Fixed on the way: `features/copy/mod.rs::supersede_status_copy` now lists `SessionIntent::Rename`
(the app's `session_intent` used to supersede the copy status for `/rename`; the page-handled
commands are in this list). Oracle `slash_copy_status_yields_to_*` were red without it.

## 6. Results and LOC

Green, scoped: rules 192/192; core `-p codex-tui-core --test all` 220; `--test screens`/`pages`
rename + queue filters 85; oracle filters (`rename`, `queue`, `pending_mcp_startup`, `slash_`,
`guards::`) 127 pass. Three oracle tests fail as before the pilot (`pending` verdicts from the base,
not touched here): `chat_commands_2::slash_rc_arguments_direct_user_to_menu`,
`chat_commands_3::failed_new_session_drains_queued_enter_before_returning_the_draft`,
`markdown_streaming_5::controller_keeps_pre_table_lines_queued_when_table_is_confirmed`. Clippy
(`--workspace --all-targets -D warnings`) clean.

LOC (`tools/rtwk-port/loc/loc.py`, feature `rename`, the files the feature owns):

| | before (6e5be574e) | after |
|---|---|---|
| `threads/naming.rs` | 120 | 101 |
| `pages/session/rename.rs` | 96 | 123 |
| `threads/naming/title.rs`, `app/naming.rs` | 132 + 87 | 132 + 87 |
| feature `rename`, port | **435** | **443** |
| oracle (same feature) | 300 | 300 |

`git diff --numstat 6e5be574e HEAD`, production files only: +186 / -170 (net +16). Tests: +121 / -129.
So the pilot is **not shorter**: `naming.rs` loses 19, the dialog gains 27 (its `State` with `Hs` and
the hold, which the stateless design with a spawn would not have needed but R1 refuses). The gain is
the shape: one decision place, the hold in the queue's protocol (the feature no longer keeps a hold of its own),
three hooks in shared files (`threads.rs` twice, `queue.rs` once) deleted and the fourth in `naming::observe`, no state counted by
`prompts`/`awaited`, a record instead of an enum.

## 7. Findings for the plan

- 6.1 holds as written; the queue protocol is enough for a UI-opened dialog *if the page may say that
  the dialog opens*. That is the weakened `opening_modal` (4). The alternative (the queue asks the UI
  to open, as for the model picker) needs a presenter and an event per kind: it is the door count the
  plan wants to reduce.
- "Doors <= 5" cannot be met inside the ingress of ADR-003; measure it as "doors the feature owns".
- A dialog that must tell the app "I am gone" needs `State::dispose_with` + the `Hs` door read once
  (`did_change_dependencies`): the pattern is general (any queued modal opened by a page). If three
  more kinds need it, it is a candidate for one helper widget; one case is not.
