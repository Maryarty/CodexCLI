# Step 2: one queue-hold mechanism under command dialogs (tm `queue-step2-impl`)

Path note: the task text names `queue-step2.md`; the parent task `arch-queue-step2` claims that path, so
this report is `queue-step2-impl.md`.

314 of 314 tests in the task filter: 289 pass / 0 n/a / 25 fail, the same 25 as at the base `2437cbf64`
(all `PENDING[chat-live|chat-nav-pane|dialogs-pane|ui-pane]`, kit::pending, two of them the known base
reds `chat_commands_3::failed_new_session_drains_queued_enter_before_returning_the_draft` and
`markdown_streaming_5::controller_keeps_pre_table_lines_queued_when_table_is_confirmed`) / 0 pending
under a gap id. `--test rules` 192 of 192; `codex-tui-core` scoped (queue, copy, doors, rename_prompt,
models, select_live, backend_switch, permission_args, side, small_cmds, status_facts, images,
safety_retry, onboarding, runtime_metrics, ide_submit, banners, voice): 394 of 394; `--test screens`
64 of 64 and `--test pages` 152 of 152 on the scoped filter (rename, queue, model, apps, picker, copy,
permission, preset, status_line); clippy `--workspace --all-targets -D warnings` clean.
key: oracle::chat_commands_2::queued_model_picker_waits_for_the_settings_acknowledgement,
oracle::chat_commands_2::queued_bare_rename_drains_next_input_after_name_update,
oracle::chat_popups_3::queued_apps_keeps_follow_up_while_the_directory_loads_or_retries,
oracle::chat_popups_3::owned_app_link_closes_on_transport_replacement, pages::rename_queue,
rules::asks (`queued_modal_results_keep_their_issued_types`), queue::* of `codex-tui-core`.

## 1. Design (written before the first edit)

How I would write "a command dialog holds the queue" from scratch on rtwk:

- **State owner: the thread.** `ThreadModel.queue_modals: BTreeMap<u64, ModalPhase>` (ADR-003, as is)
  is the one table of strong holds: `Opening(address, kind) -> Open -> Applying -> (Acknowledged |
  Finished)`, `OwnerLeft`. Nothing else holds the queue for a dialog. `send_next` asks the table
  (`!queue_modals.is_empty()`), never a per-kind predicate.
- **One token, no receipt.** `ModalToken<C>` is the issued operation plus the dialog's answer
  (`choice: Option<C>`). The dialog's close callback gives back the same token
  (`ModalOperation::X(token.answered(answer))`) and the event is `QueueEvent::ModalFinished(ModalOperation)`.
  The pairing token <-> answer type stays a compile-time fact (the `C` of the token).
- **The model picker is a kind** (`ModalKind::Model`, `ModalToken<ModelResult>`), not a second life
  cycle on `DueCommand`. Open, pick, apply, acknowledge and give-up are the same events as Copy,
  Permissions and Preset; the `Applying` phase holds until the model write is confirmed.
- **Weak by default (human decision В1).** Only the kinds whose oracle code suppresses autosend stay
  in the table (section 2). Rename, status line and apps open an ordinary page dialog; the queue
  stops after the command (`Dispatched.modal`) and the page resumes it when in front again
  (`Edge::Front -> QueueResume`, M2). No state, no event.
- **Widgets and focus:** nothing new. The presenter shows a queued dialog with the existing
  `cx.show_dialog_from` (rtwk overlay, `DialogOptions`, `close_dialog`); one `queue_dialogs.retain`
  closes a dialog whose hold is not visible (`queue_modal_visible`: the displayed thread, the
  connection, the writer). Keys and focus are the dialog's own (Focus/Shortcuts of the sheets).
- **Release is one function** (`queue::release`): `Finished` and `Acknowledged` both go through it
  and it sends only when the thread is not busy (oracle `is_user_turn_pending_or_running`).
- No closure in an effect or event, no trait, registry, framework layer; ADR-003 and rtwk untouched.

## 2. В1 per kind, against the oracle

The oracle holds the queue where it sets `suppress_queue_autosend` (explicitly, or through
`defer_input_until_settings_applied` when a popup is active), released at `SettingsSelectionSettled`.
`maybe_send_next_queued_input` (`input_flow.rs:252`) does not look at popups; it checks
`is_user_turn_pending_or_running`.

| kind | oracle | verdict | where it lives now |
|---|---|---|---|
| Copy | `copy_picker.rs:115` suppress, `input_flow.rs:127-131`, released at `event_dispatch.rs:2668` | strong | M1 `ModalKind::Copy` |
| Preset | `quick_dials.rs:319,378,454` defer, `:575` explicit suppress | strong | M1 `ModalKind::Preset` |
| Permissions | `slash_dispatch.rs:417,831`, `permission_discovery.rs:70` | strong | M1 `ModalKind::Permissions` |
| Model | `slash_dispatch.rs:377`, `model_command.rs:168` | strong | M1 `ModalKind::Model` (step 3; was M0) |
| StatusLine | `status_controls.rs:335`: no suppress | weak | left M1; M2 |
| Apps | `connectors.rs:166-212`: no suppress | weak | left M1; M2 |
| Rename | `interaction.rs:552` `show_rename_prompt`: no suppress; `on_modal_or_popup_closed` | weak | left M1; M2 |
| Export | `slash_dispatch.rs:838` suppress | strong | not an M1 kind (unchanged; not in this task) |

Two results contradict the architect's hypothesis in plan 6.1a (Copy and Preset were "weak"): the oracle
does suppress for both, so they stay in M1. Flag for the architect.

## 3. What changed

Removed: `ModalReceipt` (and its 10 places), `StatusLineChoice`, `apps::ModalChoice`,
`apps::ModalWriteOwner`, `ModalKind::{StatusLine, Apps, Rename}` and their `ModalOperation` variants,
`QueueDialog::Apps`, `Intent::OpenQueuedStatusLine`, `Intent::ActInApps{token}` (now `ActInApps(action)`),
`DueCommand::rename_hold`, `ModalOperation::cancelled`/`modal()`, `Phase::{AwaitingModelPicker,
ModelPickerOpen, ApplyingModel}`, `Report::OpeningModelPicker`, `QueueEvent::{PickerOpened, PickerClosed,
PickerAccepted, ModelApplied}`, `QueuedModelShow`, `ModelOpen`, `holds_picker`, `has_model_picker`,
`can_apply_model`, `queued_picker_event`, `begin_queued_picker`, `settle_queued_picker`,
`model_picker_gave_up`, `queue_receipt`, `RenameState`'s hold fields, the rename page's `dispose_with`.
Added: `ModalToken::answered/into_choice`, `ModalKind::Model`, `ModalOperation::Model`,
`QueueDialog::Model`, `queue::release`, `Ev::TransportReplaced`, one `finish_queue_modal` arm for Model.
Net: production `git diff --numstat 2437cbf64..HEAD` (all non-test files of `codex-rs/tui-rtwk`,
comments included) +331 / -932 = -601 lines; tests +166 / -252 = -86.

### Door metrics (plan section 9, the two metrics)

1. Full path of one queued dialog, ADR-003 entry included: typed line -> `Edge::Due` -> `run_due` ->
   `Dispatched.modal` report -> app `Out::Wish{queue_modal}` -> `register_queue_modal` (`ModalOpening`)
   -> `OpenQueueDialog` -> presenter `show_queue_modal` -> dialog -> close callback ->
   `finish_queue_modal` -> `ModalFinished`/`ModalApplying` -> `release`. The model picker used to
   have its own second path (report `OpeningModelPicker`, four `Picker*`/`ModelApplied` events, three
   phases on `DueCommand`); it now takes this one. Weak kinds (rename, status line, apps) have no
   queue path at all (dispatch -> page dialog -> `Edge::Front`).
2. Function infrastructure written for a new dialog kind (Preset counted at base and now):
   `modal.rs` 10 places -> 5 (`ModalKind`, `ModalOperation` variant, `new`, `operation`, `kind`);
   outside `modal.rs` 9 places, unchanged: core `QueueDialog` variant + its `open` arm, the
   `ModalKind` arm in `app/select.rs`, presenter `QueueDialog` variant + `retain` arm + `show_queue_modal`
   arm, `finish_queue_modal` arm, the `dialog_phase` detached rule, the sheets' `Opening` match.
   Total 19 -> 14. (The plan counted 9 -> 5 for `modal.rs`; the base has 10.) A kind that does not hold
   the queue (the weak ones) writes none of them.

## 4. Behaviour changes (all flagged)

- **Queued `/model` picker and its `Loading models` dialog close when the displayed thread changes**
  (uniform M1 rule `queue_modal_visible`: the dialog belongs to its thread). The queue is released at
  that close and the follow-up goes out on the original thread. The "Could not load models" note is
  not written in that case (nobody is waiting for it). Before, the dialog stayed on the other thread
  and its pick was discarded. The oracle has no thread switch.
- **Weak kinds do not hold against a generic settle.** A stream lag/recovery nudge (`Out::Settled`
  -> `QueueResume`) can send the follow-up while a Name thread or Apps dialog is open. The oracle does
  the same: every `maybe_send_next_queued_input` caller (MCP startup, rate limits, ...) ignores popups.
- **The Apps directory ends on a transport replacement for every apps dialog** (`Ev::TransportReplaced`
  -> `model.apps.invalidate()`, the sheet already ends on a scope change). The M1-owned apps dialog had
  this guard from the token; weak apps lost the token, and the guard moved to the screen scope, which
  also covers a typed `/apps` (it had none).
- `ThreadIntent` stayed under clippy's large-error size by boxing `ModelResult::Picked` and the
  `operation` of `Change::PlanEffort`/`Ctx::PlanEffort` (the token carries the answer now).

## 5. Test origins

Oracle-origin tests were not edited except the `ORACLE`-headed one below (comment and port-added steps
only). Everything else changed is port-authored (no `ORACLE` header in `core/tests/*`, `tests/rules`).

| test | origin | change |
|---|---|---|
| `core/tests/queue.rs::a_status_line_modal_cannot_save_ids_from_other_settings` | port (status-line M1) | deleted: the kind left M1 (weak) |
| `queue.rs::a_queued_bare_rename_holds_the_queue_until_its_dialog_closes` | port (pilot, `eaf25ecc7`) | deleted: pinned a strong rename hold the oracle lacks; oracle backing: `slash_commands.rs:529` plus `pages::rename_queue` |
| `queue.rs::a_rename_dialog_left_open_by_a_thread_switch_still_releases_its_queue` | port (pilot) | deleted; its behaviour (the queue goes on after the dialog is gone) is `pages::rename_queue` |
| `queue.rs::an_unopened_modal_releases_its_queue_without_applying_a_selection`, `a_modal_result_only_settles_the_queue_of_its_original_thread`, `returning_to_a_thread_does_not_revive_its_old_modal_choice`, `a_modal_result_cannot_apply_its_choice_after_transport_replacement` | port | vehicle StatusLine -> Copy (strong kind kept); same assertions |
| `queue.rs::only_the_matching_picker_close_releases_the_queue_in_each_event_order`, `a_picker_close_is_addressed_to_its_original_thread`, `a_picker_closed_while_detached_releases_the_hold_when_the_writer_returns`, `a_menu_command_stops_the_queue_until_the_screen_resumes_it` | port | picker events -> M1 `ModalOpened/Finished`; same properties |
| `core/tests/copy.rs`, `core/tests/doors.rs` | port | `token.answered(Some(choice))` instead of a receipt |
| `tests/rules/asks.rs::queued_modal_results_keep_their_issued_types` | port (rule) | rewritten: pairings checked by fn-pointer types, text check that every `ModalOperation` variant is a token and none holds a `FeatureIntent` |
| `tests/pages/rename_queue.rs` | port | doc header only |
| `oracle::chat_commands_2::queued_bare_rename_drains_next_input_after_name_update` | `ORACLE slash_commands.rs:529`; the settlement loop, lag and stream-recovery steps are port-added (`c6795ccde5`, `31d16c696`, `ba02820e8`) | the two `assert_no_turn` after lag/recovery removed (they pinned the strong rename hold); `assert_no_turn` right after the dialog opens added (oracle `slash_commands.rs:542`); dialog-survives-recovery asserts kept |
| `oracle::chat_popups_3::queued_apps_keeps_follow_up_while_the_directory_loads_or_retries` | port (`c6d86b1ff`) | the lag step and its two asserts removed (pinned a strong apps hold the oracle lacks); the retry/directory flow unchanged |
| `oracle::chat_commands_2::queued_model_picker_does_not_apply_to_a_newly_resumed_thread`, `a_queued_model_picker_releases_the_queue_when_loading_fails` | port (`a037f7b82`, `4a73419f6`) | follow the owner-left rule: the dialog is gone after the switch, the queue is released, nothing is applied to the other thread; the load-failure note is asserted only without a switch |
| `oracle::chat_popups_3::owned_app_link_closes_on_transport_replacement` | port | unchanged and green again through `Ev::TransportReplaced` (not matched by the `apps` filter; run by name) |

## 6. Follow-ups and open points

- A typed `/model` holds nothing in the port; the oracle (`slash_dispatch.rs:377`) defers input while
  the picker is open. Not touched here (M1 covers the queued form); a follow-up with its own oracle
  test.
- `show_queue_modal` repeats the same `show_dialog_from` arm per kind (4 arms of 8 lines); one generic
  helper would make a new kind cost 3 lines there. Not done: it needs a constructor parameter and the
  task was to remove mechanism, not to reshape the presenter.
- Decision for the architect: Copy and Preset stay strong (section 2); plan 6.1a said weak.
