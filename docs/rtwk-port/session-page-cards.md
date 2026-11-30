# Session Page: node cards

Intended path: `docs/rtwk-port/session-page-cards.md` in the sp-page worktree. The tm area hook refused that path: it is outside sp-page's area, which lists only `docs/rtwk-port/session-page-acceptance.md` under docs. The orchestrator or the writer can copy this file in, or widen the area.

Input: `git show codex/sp-tree:docs/rtwk-port/session-page-tree.md`. Its §8 overrides §2/§7.
Base: `codex/sp-page` at 4bad4a586 (Footer r4, Transcript, Composer are merged).
The writer codes from these cards only. Paths:

- `P/` = `codex-rs/tui-rtwk/src/pages/session/`
- `W/` = `codex-rs/tui-rtwk/src/widgets/`
- `S/` = `codex-rs/tui-rtwk/src/`
- `core::` = `codex_tui_core::`
- rtwk paths are relative to `/Users/admin/Documents/dev_projects/rtwk/crates/`
- Oracle tests are named `shard: fn`, file `codex-rs/tui-rtwk/tests/oracle/<shard>.rs`.
- Run a shard: `python3 -I tests/oracle/tools/summary.py --run <shard>`.

Slice status at the base:

| Node | Status |
|---|---|
| Footer | done |
| Transcript | done (`transcript_pane.rs` and `transcript/sheet.rs` are already gone) |
| Composer | done |
| StatusArea / BottomPane | NOT done |
| ModeKeys | NOT done |
| ComposerSlot | NOT done |
| BottomOverlay | NOT done |
| SessionPage | NOT done |
| Dock | out of scope (slice 9) |

---

## §0 Ground truth

### 0.1 Page entry point

`P/mod.rs` (module root). Its pieces:

- Private `enum Presentation { Solo, Focused, Passive }`, with `fn focused(self) -> bool`.
- `fn thread_address(&ThreadModel) -> Option<ThreadId>`.
- A placeholder `Screen` / `route()` / `open_empty()`, which stays.

`session_page::Chat { pub ui: Rc<ThreadUi>, pub(super) presentation: Presentation }` (PartialEq by `Rc::ptr_eq`). It is constructed in 4 places, and the new `SessionPage` must replace all four:

1. `P/mod.rs` `debug_entries()`: `EntryOpen::Route` with `seeded.thread_ui.get(seeded.core.session().active.as_ref())`, Solo.
2. `P/mod.rs` `seeded(&Seeded)`: Solo.
3. `P/mod.rs` `home(app: &UiApp)`: `side_pane::Dock::of(app)`, else `Chat { ui: app.ui.thread_ui.get(app.core.session().active.as_ref()), presentation: Solo }`.
4. `P/side_pane.rs:532` `DockState::pane`: Focused/Passive, wrapped in `Provider::value_shared(pane.model)` and `Provider::value(Commands(..))`. `side_pane.rs:49` imports `Chat`.

Target shape: `SessionPage { ui: Rc<ThreadUi>, presentation: Presentation }`. The same props mean the 4 sites change only the type name. `Presentation` moves with it.

### 0.2 ThreadUi (`W/thread_ui.rs`, 1110 lines)

`#[derive(Clone, PartialEq)] pub struct ThreadUi`:

| field | type | home file |
|---|---|---|
| composer | `TextEditingController` (rtwk) | |
| composer_node | `FocusNode` | |
| draft | `ComposerDraft` | P/composer |
| follow | `Follow` | thread_ui.rs |
| modes | `Modes` | thread_ui.rs |
| sparkle | `SparkleController` | footer |
| selection | `TextSelection` | thread_ui.rs |
| find | `Finder` | W/finder.rs |
| disclosed | `Disclosed` | |
| activity | `Activity` | W/transcript_ui.rs (logic in P/transcript/activity_focus) |
| select | `Select` | W/transcript_ui.rs (logic in P/transcript/select) |
| copy | `CopyMode` | W/transcript_ui.rs (logic in P/transcript/copy) |
| marks | `Marks` | W/transcript_ui.rs |
| inline_history | `InlineHistory` | W/transcript_ui.rs |
| first_prompt | `FirstPrompt` | W/transcript_ui.rs |
| refusal | `DismissedRefusal` | W/transcript_ui.rs |
| questions | `QuestionsHold` | W/transcript_ui.rs |
| held_find | `HeldFind` | W/transcript_ui.rs |
| selected_tool | `SelectedTool` | W/transcript_ui.rs |
| selected_revision | `SelectedRevision` | W/transcript_ui.rs |

Readers:

- `ThreadUi::disclosed()`.
- `ThreadUi::input() -> Input`: `Find` if `find.active()`, else `modes.input()`.
- `enum Input { Plain, Select, Copy, Find }`.

`Modes`:

- `input`, `hold(Input)`, `primed`, `detailed`, `toggle_detailed`, `open`, `close`, `chat_esc`, `note_visible`
- `switch_details(follow, find_active, close_only)`, `remember_browsing`, `cancel_browsing`, `take_restore`
- `interrupt`, `browsing`, `selected`, `esc`, `leave_browsing`, `older`, `newer`, `confirm`, `reset`
- `listenable() -> Rc<ValueNotifier<u32>>`

`Follow`:

- `scroll() -> ListController`, `moves`, `moves_listenable`, `scroll_gen`, `on_scroll_notification`
- `pixels`, `restore_pixels`, `at_tail`, `away`, `show_latest`
- `holding_selection`, `hold_selection`, `release_selection`, `reading`
- `beginning`, `begin`, `cancel_beginning`, `finish_beginning`
- `unseen`, `note_activity`, `clear_unseen`
- `jump_to_latest`, `jump_to_first`, `half_page`, `scroll_by`, `page(i64)`, `listenable`

`TextSelection`:

- `controller() -> SelectionAreaController`, `held`, `range_started_at`, `listenable`
- `set_copy_surface`, `copy_identity`
- `hold_pointer_point`, `owns_pointer_point`, `clear_pointer_point`

`ThreadUiMap { blank, threads }`: `get(Option<&ThreadId>) -> Rc<ThreadUi>`, `ensure(thread, vim_default)`.

`QuestionsHold(pub(crate) Rc<QuestionsInner { open: Cell<bool>, answered: Cell<bool>, saved: Rc<RefCell<Kept>>, ended: AppliedQuestionEnds }>)` lives in `W/transcript_ui.rs`. Per §8.2 it is the ONLY page-ish state that stays in ThreadUi (it is the questions controller).

### 0.3 `held<T>` users

None. `rg 'held<'` finds nothing in `S/`. The generic is already gone.

### 0.4 The pattern: how finished nodes are mounted

Finished nodes take `ui: Rc<ThreadUi>` (or a clone) plus plain props. They select their own core data in build. No node writes state in build.

- Composer: `Composer::new(ui, node)` plus builders, inside `ComposerBox { .. }.slot()`.
- Footer: `FooterSlot::new(ui).shortcuts(b).hint_override(..).search_hooks(node, on_changed)`.
- Composer takes callbacks as `Handler<T>` (`cx.map(..)` / `cx.callback(..)` in the parent's build).
- Key layers are wrapper fns: `fn layer(cfg, child: AnyWidget) -> AnyWidget`.
- New nodes follow this pattern. They are StatelessWidget unless they own a timer, an animation or local UI state. The page passes `ui` and the presentation flags and nothing else.

### 0.5 Code outside the page typed on `Chat` / `ChatState` / `ChatMsg`

All of these must be re-pointed when `session_page.rs` and `session/*.rs` are deleted.

| file | what it uses | re-point to |
|---|---|---|
| `P/actions.rs` (HUB budget 471) | `use super::session_page::*`. `run_line(line, w:&Chat, cx:&mut Cx<ChatState>, hs, Delivery)`, `run(..)` (reads `w.ui`, `w.presentation`), `open_warnings`, `refuses_parent_owned`, `reasoning_shortcut`. `:318` sends `cx.local_sender()(ChatMsg::Presets(Step::Open))` for `/presets` | generic `<S>` with `&ThreadUi` + `focused: bool`. `/presets` → `Actions::maybe_invoke(cx, &OpenPresets)` (§6) |
| `P/composer/queue.rs` | `run_due` etc. on `Cx<ChatState>`, `&Chat` | generic `<S>` + `&ThreadUi` |
| `P/rename.rs` | ChatState | generic |
| `P/external_writer.rs` | `notice`/`footer` on `Cx<ChatState>`, emits `ChatMsg::RetryWriter` etc. | `ReadOnlyNotice` node (§5.2), its own intents |
| `P/live/provider_error.rs` | `keys(keymap, can_continue) -> Vec<(KeyPress, ChatMsg)>`, `notice`, `footer`, `Lock` | `ProviderLock` node (§5.3) |
| `P/footer/safety.rs` | mounted by `#[path="footer/safety.rs"] mod safety` inside session_page.rs. `slot(w:&Chat, state:&ChatState, cx:&mut Cx<ChatState>, child)` (:152) calls `state.close_editor()`, `state.sync_draft(&w)`, reads `state.node` | declare in `footer/mod.rs`. Props `ui` + `composer_focus: FocusNode` + `on_stop: Handler<()>` |
| `P/activity.rs:381` | `session_page::safety::WAITING` | `footer::safety::WAITING` |
| `P/side_pane.rs:49,532` | `Chat` | `SessionPage` |
| `P/mod.rs` | 3 constructions | `SessionPage` |
| `P/key_actions/*.rs` + `P/keys.rs` | `KeyAction::run(cx:&mut Cx<ChatState>, &Keyed{hs, ui})` | §1.6 |

### 0.6 rtwk API index (verified in source)

| API | location |
|---|---|
| `EditingKeys::new(handler: impl Fn(&TextEditingController,&KeyPress,KeyCx)->bool, child)`, `.controller(c)` | rtwk-editing/src/key_hook.rs:151 |
| `KeysHook::took`: NEAREST EditingKeys first, then outer. Order: Autocomplete → EditingKeys (nearest→outer) → field keys | key_hook.rs:200 |
| `TextArea` (`focus_node` :303; builds `Focus::new(..).focus_node(node).takes_text(..).on_key(..)` ~:966) | rtwk-editing/src/text_area.rs |
| `TextField` | rtwk-editing/src/text_field.rs:166 |
| `FocusManager::route_node_code`: per node, the layer keys → `node.on_key_event()` → the Focus widget's bindings/on_key | rtwk-framework/src/focus/manager.rs ~1004 |
| `FocusNode::{set_on_key_event :256, holds_keys :520, hold_keys :532, release_keys :543, keys_changed :1237}`. `hold_keys` sends keys to the holder, then to nodes ABOVE it (not to the field) | rtwk-framework/src/focus/node.rs |
| `KeyEventResult` | focus/node.rs:28 |
| `CallbackAction<T>::new(handler).enabled(bool)` | rtwk-framework/src/focus/shortcuts.rs:207–245 |
| `Actions::new(child).action(A)` :267; `Actions::maybe_find`, `Actions::maybe_invoke<S>(cx,&AnyIntent)->bool` :301 (searches from `cx.me` UP) | shortcuts.rs |
| `UnmatchedKeys { Drop, Replay }` | shortcuts.rs:419 |
| `KeyBindings::new((name, Handler<()>)…)`, `.combos .hints .sequence_timeout .unmatched .debug_label` (timeout 1 s) | shortcuts.rs:1367 |
| `Shortcuts::new((name, intent)…)`, `.hints :1616`, `.sequence_timeout(Option<Duration>) :1639`, `.unmatched`, `.debug_label` | shortcuts.rs:1558 |
| `Focus`, `FocusScope`, `ExcludeFocus` | rtwk-framework/src/focus/widgets.rs:85/614/862 |
| `ListenableBuilder`, `ValueListenableBuilder` | rtwk-framework/src/foundation/listenable_builder.rs:131/248 |
| `LayoutBuilder` | rtwk-framework/src/layout_builder.rs:56 |
| `AnimatedBuilder` | rtwk-animation/src/builder.rs:31 |
| `select::<T,R,_>(cx, f)` | rtwk-provider/src/inherited_provider.rs:1915 |
| `SelectionArea` | rtwk-widgets/src/gestures/selection.rs:704 |
| `IgnorePointer` | rtwk-widgets/src/gestures/ignore.rs:37 |
| `TerminalTitle::new(text, child)` | rtwk-widgets/src/binding/terminal_status.rs:494 |
| `Timer` | rtwk-widgets/src/binding/app_binding.rs:1494 |
| `Stack` | rtwk-widgets/src/layout/stack.rs:36 |
| `ListView` (always-reverse, §8.5) | rtwk-scroll/src/list_view.rs:493 |

### 0.7 Rules, build and ratchets that name page files

| file | what it says | action |
|---|---|---|
| `tests/rules/ui_registry.rs` | Registry 1 `KEY_ACTIONS` const :161 + orphans check; `key_hubs_match_on_no_action` asserts `keys.rs` contains `key_actions::action_list!(action_enum);`; registries list :576 `(KEY_ACTIONS, "/key_actions.rs", "action_list")`; HUBS budgets :665–671 (open.rs 78, keys.rs 90, actions.rs 471, cells/dispatch.rs 93, transcript/mod.rs 108, session_page.rs 431) | lower/drop the `session_page.rs` budget; key_actions fate §1.6 |
| `codex-rs/tui-rtwk/build.rs:29–42` | generates OUT_DIR `key_actions.rs` from `P/key_actions/` | keep or delete with the registry |
| `tests/rules/adr013.rs:1555–1600` | `adr013_directives_read_in_one_place`; fixture paths name `session_page.rs` | re-point to the new `Listener` owner(s) |
| `tests/rules/adr013_ratchets.txt:40` | exempts banners.rs ticket | lower when BannerGate goes |
| `tests/rules/build_purity_ratchets.txt:31` | `banners.rs 1` (`BackendBanners` writes `gate.keys` in build) | drop to 0 (§4.8) |
| `#[ignore]` text naming `session_page.rs` | tests/pages/composer_suggest.rs:156,218; composer_mouse.rs:80; popovers.rs:189,222 | update the reason text |

No test under `tests/` constructs `Chat`, `ChatState`, `ChatMsg`, `Frame` or `keys::*` directly. Page tests go through the app harness (`tests/kit`). Renames break only rules, never test sources.

---

## §1 SessionPage

Files: new `P/session_page.rs` (rewritten whole; was 383 lines). `P/session/` (2590 lines, 16 files) is deleted whole.

### 1.1 Behaviour

1. Layout. The order matches today's `overlay::view` (`P/session/overlay.rs:34`) and `page()` (:95):
   - `Stack[ ambient::cover(Pet, Stack[ images::page_room(ChatColumn), ChordReveal, TooSmall ]) ]`
   - `ChatColumn`, by mode:
     - Inline: `Column(MainAxisSize::Min)[ Flexible(Transcript), BottomPane ]`;
     - else `Column[ Expanded(Transcript), BottomPane ]`;
     - `inline_draft` → raw (no flex).
   - `footer::Effort::over(cx, child)` (`P/footer/effort.rs`) wraps the body.
   - `slash_options::dismiss_scope(ui, child)` (`P/composer/slash_options.rs:49`) wraps the page.
2. TooSmall:
   - `const HIDDEN_BELOW_ROWS: i32 = 4` (`P/session/overlay.rs:32`) moves to `P/session_page.rs::HIDDEN_BELOW_ROWS`.
   - A `LayoutBuilder` paints a blank `BoxWidget` over everything when `constraints.max_height < 4` (overlay.rs:107).
   - Oracle: `chat_status_1: ui_snapshots_small_heights_idle`, `ui_small_heights_hide_running_state`.
3. WindowTitle (focused presentation only):
   - `RequestQueue` non-empty → `action_required`.
   - `title = Frame::context().title(facts, TitleInputs { spinner, action_required })`.
   - Spinning → `window_title::WindowTitle { title }` (`P/window_title.rs`, stateful, `AnimationController` + `AnimatedBuilder` + `TerminalTitle`, `SpinnerFrames::DOTS`).
   - Else `TerminalTitle::new(text, window_title::empty())`.
   - `title_interests` / `raise` decide the rebuild set (`P/session/title.rs:18`).
   - Make this a `PageTitle { ui }` stateless leaf that selects its own facts. The page mounts it only when focused.
   - Oracle: `chat_status_3: terminal_title_shows_action_required_while_exec_approval_is_pending`; `chat_status_2: terminal_title_thread_usage_fetches_and_renders_without_status_line`, `terminal_title_model_updates_on_model_change_without_manual_refresh`, `status_line_and_terminal_title_reasoning_render_only_effort`.
4. Leader layer:
   - `chords::leader_layer(LeaderGates { ui, keymap, control, voice_controls: VoiceMute::enabled(cx), workspace, focused, provisional: send::provisional(cx), composer_active }, Handler<LeaderTarget>, child)`.
   - It wraps `page()` (`P/composer/chords.rs`).
   - `LeaderTarget` mapping:
     - `ChangeHost` → open the host picker;
     - `SelectTranscript` → Select enter (§3.2);
     - `OpenPresets` → presets open (§6.2);
     - `VoiceMute` → `key_actions/voice_mute`;
     - `CloseTranscript` / `OpenTranscript` → `ui.modes.switch_details(&ui.follow, ui.find.active(), close_only)`;
     - `Workspace(side_pane::Msg)` → `side_pane::take`.
5. Page keys. Today these are `input::focus` (`P/session/input.rs:223`), a `Focus` with `on_key_event`; rewrite as page `Shortcuts` + `Actions` with `CallbackAction::enabled`.
   - The ids and their actions:

     | id | action |
     |---|---|
     | `core::keymap::fixed::INTERRUPT_OR_QUIT` | CtrlC |
     | `QUIT_ON_EMPTY` | CtrlD |
     | `ESCAPE` | Escape |
     | `DEBUG_KEY` | DebugMenu, skipped while a chord prefix is pending (`chords::is_any_chord_prefix`) |
     | `TRANSCRIPT_PAGE_UP` / `TRANSCRIPT_PAGE_DOWN` | `Page(∓1)` |
     | `TRANSCRIPT_TOP` / `_ALT` | Beginning |
     | `TRANSCRIPT_LATEST` / `_ALT` | Latest |

   - Skip a key when, in workspace, `side_pane::claims_key` claims it.
   - Skip a key when it collides with `core::keymap::actions::CHAT_INTERRUPT_TURN` while `can_interrupt`.
   - Tab → QueueDraft when `(task_running || !shell) && !draft_empty && !searching`.
   - Read-only: `can_request_focus + autofocus`, `RETRY_WRITER`, `FORK_WRITER`, `QUIT_READ_ONLY` (moved to §5.2).
   - Provider: `provider_error::keys(keymap, can_continue)` (moved to §5.3).
   - `keys::presses(keymap)` loop (§1.6):
     - skip `CloseTranscript`;
     - skip voice when it collides with the permission keys;
     - `VoiceMute` only when `voice_controls`.
   - Today the Focus is keyed by `(read_only, provider)`. With `enabled` gates, that key is not needed.
6. Hint bindings (`input::hints`, input.rs:338), a `KeyBindings`:
   - `CHAT_EDIT_QUEUED_MESSAGE`;
   - `"left"` → Agents;
   - `pages.key_shortcuts` → Shortcuts;
   - `CHAT_DECREASE_REASONING_EFFORT` / `CHAT_INCREASE_REASONING_EFFORT` → `actions::reasoning_shortcut`;
   - `CHAT_INTERRUPT_TURN` (excluding Esc) when `can_interrupt`;
   - `.hints([("left", pages.hint_agents), (pages.key_shortcuts, pages.hint_shortcuts)])`.
   - Oracle `chat_popups_4: reasoning_shortcut_clears_armed_quit_shortcut`.
7. Esc ladder (`P/session/escape.rs:26`), first match wins. Steps marked → move to the named node; the page keeps the rest as one `EscapeAction`, which must be the OUTERMOST owner of Esc.

   | # | step | owner after |
   |---|---|---|
   | 1 | shortcut overlay open → close | → BottomOverlay (§6.1) |
   | 2 | `ui.draft.clear_confirmed()` | page |
   | 3 | questions editor open → `close_editor` | → QuestionsEditor (§5.4) |
   | 4 | provider lock → `ui.modes.close()` + `open(Target::Resume)` | → ProviderLock (§5.3) |
   | 5 | read_only → `open(Target::Agents)` | → ReadOnlyNotice (§5.2) |
   | 6 | `modes.browsing()` → `modes.cancel_browsing` | → Browse layer (§3.6) |
   | 7 | `modes.detailed() && draft_empty` → `modes.remember_browsing` + `modes.esc(..)`. `NoPrevious` → `modes.close()` + `ThreadIntent::NoPreviousMessage` | page |
   | 8 | `may_close_transcript(ui)` (input.rs:40) && Esc bound to `PAGER_CLOSE_TRANSCRIPT` → `switch_details(.., true)` | → detailed-close (§3.9) |
   | 9 | `follow.away() && (!draft_empty \|\| can_interrupt \|\| editing)` → `follow.jump_to_latest()` | page |
   | 10 | `can_interrupt` && Esc bound to `CHAT_INTERRUPT_TURN` → `interrupt()` | page |
   | 11 | `Navigator::maybe_pop` | page |
   | 12 | not editing → `modes.chat_esc(..)` → `Primed` / `NoPrevious` / other | page |

   - `interrupt()` (escape.rs:144): steers waiting (or review mode with rejected steers) → `ThreadIntent::InterruptForSteers`; else `hs.interrupt`.
   - Oracle tests:
     - chat_live_5: `esc_interrupt_sends_all_pending_steers_immediately_and_keeps_existing_draft`, `esc_with_review_queued_steers_shows_warning_and_does_not_interrupt`, `esc_with_pending_steers_overrides_agent_command_interrupt_behavior`, `manual_interrupt_restores_pending_steers_to_composer`.
     - chat_commands_1: `output_free_esc_interrupt_keeps_prompt_and_opens_blank_composer`, `pending_steer_esc_does_not_steal_vim_insert_escape`.
     - pane_footer_2: `esc_dismisses_slash_command_popup_without_interrupting_task`, `esc_with_skill_popup_does_not_interrupt_task`, `esc_with_agent_command_without_popup_does_not_interrupt_task`, `esc_release_after_dismissing_agent_picker_does_not_interrupt_task`, `escape_closes_shortcut_help_before_inline_banner`.
     - transcript_view_1: `escape_returns_to_latest_without_changing_the_composer_draft`, `escape_closes_selection_and_search_before_returning_to_latest`.
8. Ctrl+C / Ctrl+D (`P/session/leave.rs:18,31`):
   - `ctrl_c`: empty draft && `side_pane::interrupt_side` → done. Otherwise `taken(PageKey, ..)` via `features::run_key` → `Intent::Feature`. Otherwise interrupt. Otherwise quit.
   - CtrlD: quit on an empty draft, not while a modal is open.
   - Oracle:
     - chat_live_5: `ctrl_c_interrupts_without_arming_quit_when_double_press_disabled`, `ctrl_c_shutdown_works_with_caps_lock`.
     - chat_commands_1: `output_free_ctrl_c_interrupt_keeps_prompt_and_opens_blank_composer`.
     - chat_commands_2: `ctrl_d_quits_without_prompt`, `ctrl_d_with_modal_open_does_not_quit`.
     - pane_footer_2: `ctrl_c_cancels_history_search_without_clearing_draft_or_showing_quit_hint`.
     - transcript_view_1: `offline_find_closes_before_the_next_ctrl_c_quits`.
     - resume_2: `ctrl_c_exits_even_when_cancel_is_remapped_to_ctrl_c`.
9. Any key other than Escape calls `ui.modes.interrupt()` (today at the top of `update`). Put it in the outermost `mode_keys` layer as a side effect that returns `false`. Not in a dispatcher.
10. A fork in flight takes no key: ReadOnlyNotice shows Forking, and the page Actions are `enabled(false)` while forking.
11. When `ui` changes (`did_update_widget`):
    - today: re-install the node (non-Solo), `close_editor`, `old.ui.modes.close()`, `quick_menu = false`, `forking = None`, and refocus when becoming focused;
    - new: the overlay, ReadOnlyNotice and QuestionsEditor are keyed by `Key::object(&ui)`, so they reset by remount. The page's `did_update_widget` keeps only `old.ui.modes.close()`, plus `request_focus` on the node when `presentation` turns focused.
12. Directive listeners. `W/directives.rs` `Listener { pub on_edge: Handler<Edge> }` has ONE handler, mounted only by the page today.

    | Edge | today (`P/session/edges.rs:66`) | owner after |
    |---|---|---|
    | `Submitted` | `clear_sent` unless `answer_sent`; `follow.jump_to_latest` | Composer edges |
    | `Restore{thread, restore, rejected_start}` | `restore_draft`: `edit_stored`, `burst::flush_pending`, `prepend_rejected_message` / `restore::put_back` | Composer edges |
    | `TurnEnded(ThreadId, LiveTurnEnd)` | `ui.questions.0.ended.take`, `recover_questions`, `features::verb(QuestionIntent::TurnEnded)` | QuestionsEditor |
    | `Replayed` | `restore::seed_history` | Composer edges |
    | `Recorded(UserMessage)` | `ui.draft.replayed` | Composer edges |
    | `Draft(UserMessage)` | `restore::put_back` | Composer edges |
    | `Due(DueCommand)` | `queue::run_due` → `QueueEvent(due.report(ran))`; sets `resume` if modal | page (needs `run_line`) |
    | `Front` | `QueueResume` if `resume`; then `startup_ready` | page |
    | `Ready` | `send::startup_ready` | page |
    | `Plan` | `plan_mode::ask` (copy the selection first if held) | page |
    | `Removed` | `open(Target::Agents)` | page |
    | `ForkFailed` | clear forking | ReadOnlyNotice |

    Keep ONE page `Listener` that fans out to node-owned fns (`composer::edges::*`, `questions::turn_ended`, ...). Splitting into several `Listener`s collides with `adr013_directives_read_in_one_place` (risk R6).
13. Startup submission (`P/session/send.rs:70`):
    - `startup_ready`: `confirm_ready` → `Route::is_current_of` → `take_confirmed` → `actions::run_line`.
    - Oracle chat_commands_3: `startup_submission_waits_for_session_and_sends_exactly_once`, `startup_submission_escape_restores_editing_without_submitting`, `startup_submission_edit_or_disconnect_cancels_without_losing_draft`, `startup_submission_waits_for_protected_view_and_preserves_paste_provenance`.
14. Pointer gate:
    - The bottom is wrapped in `IgnorePointer` when `sheets::approvals::patch_route_active(cx) || sheets::select::plan_route_thread(cx).is_some()`.
    - Oracle transcript_view: `plan_menu_allows_transcript_wheel_scrolling_and_keeps_keyboard_ownership`, `plan_menu_allows_transcript_selection_and_copy_but_respects_popup_bounds`.

### 1.2 State and selectors

```rust
pub(crate) struct SessionPage { pub ui: Rc<ThreadUi>, pub(super) presentation: Presentation }
struct SessionPageState { resume: bool }    // Due-modal → Front resume (edges.rs)
```

Fields of today's `ChatState` and where each goes:

| field | after |
|---|---|
| `edges` | `cx.map` in build |
| `asking` | `ui.questions.0` |
| `forking` | ReadOnlyNotice |
| `shortcuts` | BottomOverlay |
| `draft_empty` / `search_rev` / `draft_shell` / `draft_vim` | leaves, through a `ListenableBuilder` on `ui.composer` / `ui.draft` |
| `node` | `ui.composer_node` (Solo) or `side_pane::composer_node(&ui)` |
| `banner: BannerGate` | gone (§4.8) |
| `keymap` / `ui` RefCells | `select` |
| `hooks: hook_reveal::Reveal` | StatusRow (§4.1) |

Selectors (today `Frame::read`, `P/session/frame.rs:67`). Each moves to the leaf that uses it:

| selector | reads | used by |
|---|---|---|
| `tokens` | Tokens | many |
| `thread` | `Rc<ThreadModel>` | many |
| `session` | `SessionSlice` (watch) | many |
| `strings` / `chat_strings` | `&'static P/strings.rs::Strings` via `strings::of(cx)` | many |
| `keymap` | `Rc<Keymap>` | many |
| `drawn` | `slice::drawn` | BackendControl |
| `searching` | `ui.draft.search_state()` | FooterSlot, BackendControl, pet |
| `run` | `activity::Run::of(thread).asking(count).hooked(hook)` | StatusRow, AmbientPet |
| `reconnecting` | — | StatusRow |
| `forking` | — | ReadOnlyNotice |
| `provider` | `live::provider_error::Lock::of(serde_json(thread.provider_error()))` | ProviderLock |
| `can_continue` | `screen_slots().chat.path.is_some()` | ProviderLock |
| `setting_up` | `FeatureStates.windows_sandbox.setting_up()` | ComposerSlot placeholder |
| `cost` | `thread_usage.figure_of` | StatusRows |
| `plan` | `ScreenStates.status.account` | StatusRows |
| `daybreak` | `popup::daybreak_row` | BottomPane |

- `Frame::context() -> StatusContext` (:133) → PageTitle, StatusRows.
- `Frame::commands() -> (CommandFlags, tiers)` (:159) → ComposerBox.
- `thread_shape` (:175) → ComposerSlot.

Intents the page sends, through `read::<Hs,_>(cx)` (`S/app/view.rs`: submit, dismiss, dismiss_banner, pick_banner, intent, screen, thread_screen, open_thread, load_history, interrupt, quit, cycle, copy):

- `ThreadIntent::{NoPreviousMessage, InterruptForSteers, CycleMode, EditQueued}`
- `ScreenIntent`, `chat::Intent::{RawOutput, ControlVoice, Quick, Session}`
- `Intent::Feature`, `QueueEvent`, `QueueResume`
- `open(Target::{Resume, Agents})`

### 1.3 rtwk

- `Shortcuts` shortcuts.rs:1558; `Actions` :267; `CallbackAction::enabled` :207
- `LayoutBuilder` layout_builder.rs:56; `Stack` stack.rs:36; `IgnorePointer` ignore.rs:37
- `TerminalTitle` terminal_status.rs:494; `AnimatedBuilder` builder.rs:31
- `EditingKeys` key_hook.rs:151

### 1.4 Reusable non-UI helpers

- `P/actions.rs::{run_line, run, refuses_parent_owned, reasoning_shortcut, open_warnings}` (re-typed, §0.5)
- `P/composer/queue.rs::run_due`
- `P/live/restore.rs::{put_back, recalled_entry, seed_history}`
- `P/live/plan_mode.rs::ask`
- `P/transcript_header.rs::startup_draft(session)`
- `P/features::{run_key, run_action, actions, verb}`
- `P/status/strings.rs`

### 1.5 Delete whole

- `P/session_page.rs` (rewrite)
- `P/session/`: msg, frame, overlay, bottom, slot, input, escape, send, leave, lock, edges, presets, questions, title, cloud_wait, reader

Re-point every caller in §0.5. HUB `session_page.rs 431` in ui_registry.rs: set it to the new size.

### 1.6 key_actions registry: DECIDE

`P/keys.rs` (`action_enum!` from `key_actions::action_list!`, build.rs OUT_DIR) and `P/key_actions/*.rs` implement `trait KeyAction { ID, ALSO, enabled(cx), run(cx:&mut Cx<ChatState>, &Keyed{hs, ui}) }`:

| file | ID | run |
|---|---|---|
| close_transcript | `PAGER_CLOSE_TRANSCRIPT` | `modes.switch_details(.., true)` |
| cycle_mode | `fixed::CYCLE_COLLABORATION_MODE` | `ThreadIntent::CycleMode` unless read-only or `refuses_parent_owned` |
| find | `GLOBAL_FIND_TRANSCRIPT` | `activity.leave()` + `find.begin(follow, selection)` |
| focus_activity | `GLOBAL_FOCUS_ACTIVITY` | not when detailed; clear selection, `activity.begin()` |
| open_transcript | `GLOBAL_OPEN_TRANSCRIPT` | `switch_details(.., false)` |
| permission_next / permission_previous | — | `ScreenThreadIntent::ApplyAdjacentPermissions{forward}` |
| raw_output | `GLOBAL_TOGGLE_RAW_OUTPUT` | `chat::Intent::RawOutput(!raw)` |
| select | `GLOBAL_SELECT_TRANSCRIPT` | not when find is active; `select.begin(follow)` + `modes.hold(Input::Select)` |
| side | `GLOBAL_TOGGLE_SIDE_CONVERSATION`, ALSO `SIDE_CONVERSATION_BYTES` | `hs.open_thread(counterpart)` |
| voice | `CHAT_TOGGLE_VOICE` | `chat::Intent::ControlVoice{thread, control: VoiceControl::Toggle}` |
| voice_mute | `VOICE_TOGGLE_VOICE_MUTE` | `VoiceMute::enabled(cx)` |
| warnings | — | `actions::open_warnings` |

The ids are in `codex-rs/core/src/keymap/actions.rs` (e.g. `GLOBAL_SELECT_TRANSCRIPT` :12, `CHAT_INTERRUPT_TURN` :49, `PAGER_CLOSE_TRANSCRIPT` :202).

Two options; both pass the oracle:

- (a) Keep the registry. Re-type `run<S>(cx:&mut Cx<S>, ui:&ThreadUi, hs:&Hs)` and `enabled(&ThreadUi, cx)`. The page builds one `CallbackAction` per entry from `keys::presses`. No rule change beyond the HUB budget.
- (b) Delete `keys.rs` + `key_actions/` + the build.rs gen, and write 12 page `CallbackAction`s. This edits `ui_registry.rs` (Registry 1, :161, :576, `key_hubs_match_on_no_action`) and build.rs:29–42, which is a rules change needing the person's ok.

Recommend (a).

Oracle:

- `collab_mode_shift_tab_cycles_only_when_idle`, `permission_shortcuts_cycle_builtin_modes`
- `parent_owned_thread_blocks_settings_shortcuts`, `parent_owned_thread_blocks_all_direct_input_entry_points`
- pager: `transcript_overlay_*`

### 1.7 Tests constructing old types

None. Run the page tests `tests/pages/chat.rs`, `chat_status.rs` and `chat_provider_error.rs`, plus `tests/app/navigation.rs` (`pets_is_a_sheet_over_the_session_page`, `the_session_page_footer_is_the_oracle_idle_footer`).

Run these oracle shards:

- chat_live_1, chat_live_5
- chat_commands_1, chat_commands_2, chat_commands_3
- chat_status_1, chat_status_2, chat_status_3
- pane_footer_2, resume_2, transcript_view_1, pager

---

## §2 Transcript (§1a), finished: what the page mounts

`P/transcript/view.rs` (2674 lines). Contents:

- `enum TranscriptChrome { Live { inline_draft, allow_blossom }, Fixed { detailed } }`
- `Transcript { ui: ThreadUi, inline_history, chrome }`
- `Transcript::live(ui: ThreadUi, inline_draft: bool, allow_blossom: bool)`
- `Transcript::standalone(ui, detailed)`
- One always-reverse `ListView` inside `SelectionArea` (SelectionHost), plus `PinnedPromptHeader`, `StartupHeader` and `Blossom`.

Mount it as today `reader::pane` (`P/session/reader.rs:80`) did:

- `Transcript::live((*ui).clone(), inline_draft, allow_blossom)` inside a `Stack`.
- `allow_blossom = draft_empty && !overlay.shortcuts && !searching`.
  - `draft_empty` and `searching`: `ListenableBuilder` on `ui.composer` / `ui.draft`.
  - `overlay.shortcuts`: from `OverlayFlags` (§6.0).
  - Oracle `tests/pages/blossom.rs`.
- `inline_draft`: from the `ScreenStates` inline mode, as in overlay.rs.

The Transcript needs no edges. Copy and browse outputs go through the Mode layers (§3).

Transcript helpers used by the other nodes:

| module | API |
|---|---|
| `transcript::follow` | `gap<S>(cx, follow:Follow, selection:TextSelection, status_above:bool, notice:Option<AnyWidget>) -> AnyWidget` (:50), `gap_hint(cx, width, spans)` (:124), `footer<S>(cx, follow, selection, enter:bool, keys:AnyWidget)` (:338), `pager_key` |
| `transcript::find_footer` | `slot`, `slot_in`, `status_row`, `query_row`, `candidates`, `unseen_query` |
| `transcript::find` | `finder`, `reading`, `repeat` |
| `transcript::browsing` | `details_label`, `row`, `footer` |
| `transcript::selection` | `enum Key`, `key(&KeyPress) -> Option<Key>` |
| `transcript::copy` | `CopyOrigin::capture`; `CopyJob::{selected, primary, plain, following}`; `CopyMode::{active, begin, end, leave, key -> Option<Step>, copying, kept, shape, reader}`; `enum Step { Moved, Copy, Exit, Page(i8) }`; `enter(ui, cutter)` |
| `transcript::select` | `Select::{active, begin, end, leave, key, take(keymap, key, selection, finder, cb) -> bool, reader}`; `enum Step { Copy, CopyAndFollow, Exit, Moved, Find }`; `select/keyboard.rs::{extending, extend(key, selection), end_extension}` |
| `transcript::activity_focus` | `Activity::{focused, begin, leave, key(keymap, press) -> Option<Step{Taken, Left}>, hints}` |
| `transcript::history` | `to_beginning(cx, follow)` |

Delete: nothing. `transcript/sheet.rs` and `transcript_pane.rs` are already gone (§8.4 satisfied).

Oracle: transcript_view_1..5 (57/61/50/65/87 fns) and pager (25) are the regression set for every Mode layer.

---

## §3 ModeKeys

§8.1: each mode is one `EditingKeys` layer, plus composition. There is NO central dispatcher. The source today is `P/session/input.rs:51 install()`: one closure on `composer_node.set_on_key_event`, which runs before the TextArea and before every EditingKeys. That closure is deleted whole.

### 3.0 Placement: read this before coding

- `KeysHook::took` (key_hook.rs:200) asks the NEAREST `EditingKeys` first. Today's nesting in `Composer::build` (`P/composer/mod.rs` ~1305) is:

  `editor_layer(Shortcuts chords) → EditingKeys(editing::take_key) → draft_keys::install(EditingKeys + InputListener::with_raw_key_repeats) → TextArea`

  So DraftKeys is nearest, then codex editing.
- A ModeKeys mounted at page level, ABOVE the Composer, is asked AFTER DraftKeys and codex editing. Those layers would then steal:
  - Up/Down (history) from Select/Browse;
  - Esc (banner dismiss) from Find/Select;
  - `←` (Agents) and digits (banner pick) from Copy/Presets.
- This breaks `owned_search_and_selection_consume_input_before_composer_and_backtrack`, `browsing_arrows_and_vim_keys_navigate_without_editing_the_draft` and `cancelling_owned_backtrack_returns_arrow_keys_to_the_composer`.
- Required:
  - Add a Composer builder `Composer::mode_layers(f: Rc<dyn Fn(AnyWidget) -> AnyWidget>)`, applied innermost (between `draft_keys::install` and `TextArea`).
  - The page passes `|child| mode_keys(ui, keymap, out, child)`, which nests the layers in §3.2–3.10. Order, outer→inner: workspace, detailed-close, Presets, Activity, Browse, Range, Select, Find, Copy. Copy is nearest; it takes every key.
  - EVERY layer is always mounted and gates itself in its handler (`if !ui.select.active() { return false }`). Conditional mounting changes the tree shape and remounts Composer State (risk R2).
- The handler is `Fn(&TextEditingController, &KeyPress, KeyCx) -> bool`; it has no `Cx`.
  - Capture `ui: Rc<ThreadUi>`, `keymap: Rc<Keymap>` and a `Handler<ModeOut>` built in the page's build, as `DraftKeysConfig` does.
  - Read the ThreadUi controllers live inside the handler; that is not a write in build.
- Keys that reach no text field never pass an `EditingKeys`. Examples: the composer is replaced (read-only, provider lock, questions editor), or the Find field has focus. For these:
  - FindBar wraps its `TextField` in its own Find `EditingKeys` (§3.4).
  - In read-only and provider lock, the Select/Copy/Range keys must also be reachable from the page `Shortcuts` (§1.1.5). Share each layer's pure `fn take(ui, keymap, press) -> Option<Step>` between its EditingKeys handler and the page action; do not duplicate it.
- `PaneActivationGuard` (`S/keymap/press.rs`) was step 1 of `install`. Today it sits in DraftKeys, which is OUTSIDE the mode layers once they are innermost. Check the guard at the top of `mode_keys`.

### 3.1 Shared state, selectors, edges

- All mode state is in ThreadUi: `select`, `copy`, `find`, `activity`, `modes`, `selection`, `follow`.
- No Edge is listened to.
- Outputs that need `Hs` (copy, intents) go through `Handler<ModeOut>` (`cx.map` in the page's build).
  - Each layer has its own enum (`select::Step`, `copy::Step`, `Browse`, `hud::Step`). `ModeOut` only wraps them; this is not a key dispatcher.
  - Move today's handlers into `P/transcript/`: `fn on_select<S>(cx, ui, step)` and `fn on_browse<S>(cx, ui, step)`.

Today's `reader::selected` (`P/session/reader.rs:24`):

- copy → `CopyJob::selected(..)`, `CopyOrigin::capture`, `copy.shape`; `following` → `hs.copy(job)`.
- Clear → `ui.select.end_extension()` + `ui.selection.clear()`.

Today's `reader::browsed` (:57): `browse::take(step, &ui.modes, &ui.follow, prompts)`; `Confirm` → `modes.confirm` + `backtrack::edit_intent(cx, thread, chosen)` (`P/backtrack/mod.rs`).

### 3.2 Select

1. Gate: `ui.select.active() && !ui.find.active()`.
2. Keys: `ui.select.take(&keymap, press, &ui.selection, &ui.find, cb) -> bool`. Steps `select::Step::{Copy, CopyAndFollow, Exit, Moved, Find}` go to `on_select`.
3. If `take` declines and `extending()`: `select::keyboard::extend(press, &ui.selection)` (old step 9).
4. Enter:
   - `key_actions/select.rs` (`GLOBAL_SELECT_TRANSCRIPT`): `select.begin(&follow)` + `modes.hold(Input::Select)`; disabled when `find.active()`.
   - Leader `LeaderTarget::SelectTranscript`.
5. Absorb the Enter repeat after the copy.
6. Oracle:
   - transcript_view_1: `keyboard_select_mode_preserves_the_draft_and_absorbs_enter_repeat`, `markdown_chord_and_remapped_find_work_in_transcript_selection`.
   - transcript_view_4: `select_mode_renders_cursor_and_scannable_footer_hints`, `confirmed_copy_keeps_the_select_mode_caret_on_the_active_grapheme`, `accepted_find_pins_an_expanded_match_before_select_mode_exits`.
   - pager: `empty_pending_select_mode_closes_instead_of_retaining_overlay_focus`.
   - Pages: `tests/pages/select_mode.rs`, `selection_keys.rs`, `selection_units.rs`.

### 3.3 Copy

1. Gate: `ui.copy.active() && !ui.find.active()`. The layer takes every key while on, so return `true` for unmatched keys.
2. `ui.copy.key(press) -> Option<copy::Step>`:
   - `Moved` → nothing (the controller notifies);
   - `Copy` → `on_select` copy path;
   - `Exit` → `ui.copy.leave()`;
   - `Page(n)` → `ui.follow.page(n as i64)`.
3. Enter: `transcript::copy::enter(ui, cutter)` (from `/copy` and its picker).
4. Oracle:
   - chat_commands_2: `slash_copy_picker_*`.
   - chat_commands_3: `transcript_copy_feedback_stays_in_the_footer_without_history_or_interrupts`.
   - transcript_view: `begin_copy_mode`, `copy_shortcuts_clear_selection_only_after_confirmed_delivery`, `enter_on_an_empty_selection_does_not_copy_or_reach_the_composer`.
   - Pages: `tests/pages/copy_mode.rs`, `selection_copy.rs`.

### 3.4 Find

1. Two mounts of one handler:
   - (a) in `mode_keys` (composer focused), gate `ui.find.reading()`;
   - (b) an `EditingKeys` around FindBar's `TextField` (`ui.find.node()`, `ui.find.query()`), gate `ui.find.active()`.
2. Keys: `W/finder.rs:966 key(mode: finder::Mode, press) -> Option<finder::Key>` → `ui.find.take(key)`.
3. While find is paused and select is not active: `transcript::selection::key(press)` → the Range path (today `find_selection_key`, input.rs:212).
4. While Find is editing, swallow `PAGER_CLOSE_TRANSCRIPT`, so it does not close the detailed view (today: the page Focus on_key_event, input.rs:223).
5. Enter:
   - `key_actions/find.rs` (`GLOBAL_FIND_TRANSCRIPT`): `ui.activity.leave()` + `ui.find.begin(&follow, &selection)`;
   - repeat via `transcript::find::repeat`.
6. Finder API: `listenable`, `mode()`, `active`, `reading`, `query`, `node`, `status`, `begin`, `accept`, `step(Direction)`, `cancel`, `paused`, `take(Key)`.
7. Oracle:
   - transcript_view_1: `inline_transcript_search_draws_and_escape_precedes_backtrack`, `owned_search_and_selection_consume_input_before_composer_and_backtrack`, `escape_closes_selection_and_search_before_returning_to_latest`, `accepted_find_defers_paste_rendering_but_keeps_enter`, `find_owns_editor_chords_without_changing_the_composer_draft`.
   - transcript_view: `find_expands_only_the_match_and_preserves_manual_disclosures`.
   - Pages: `tests/pages/find.rs`, `find_footer.rs`, `find_kit.rs`, `find_live_kit.rs`. Kit: `tests/kit/find.rs`.

### 3.5 Activity (F4 focus)

1. Gate: `ui.activity.focused() && !ui.modes.detailed()` and not editing.
2. `ui.activity.key(&keymap, press) -> Option<activity_focus::Step>`:
   - `Taken` → true;
   - `Left` → `ui.activity.leave()`, true.
3. Enter: `key_actions/focus_activity.rs` (`GLOBAL_FOCUS_ACTIVITY`), not when detailed; clear the selection, then `activity.begin()`. Hints come from `Activity::hints`.
4. Oracle:
   - transcript_view: `terminal_output_disclosure_follows_live_history_and_keymap`.
   - pager: `activity_hint_uses_the_configured_pager_jump_binding`.
   - Pages: `tests/pages/activity_focus.rs`.

### 3.6 Browse (backtrack)

1. Gate: `ui.modes.browsing()`, and not while an open-transcript chord prefix is pending (`chords::is_any_chord_prefix`).
2. `P/live/browse.rs key(&keymap, press) -> Option<Browse>`. Bindings: DISMISS, ENTER, BROWSE_OLDER(_VIM), BROWSE_NEWER(_VIM), pager bindings, OpenTranscript.
   - `Some(step)` → `on_browse(step)`.
   - `None` → `on_browse(Browse::Leave)`, return false (the key goes on to the composer).
3. `enum Browse { Pager(pager::Msg), Older, Newer, Confirm, Details, Cancel, Leave }`. `browse::take(step, modes, follow, prompts)`.
4. Esc ladder step 6 moves here (`Browse::Cancel` → `modes.cancel_browsing`).
5. Enter: ladder steps 7 and 12 (`modes.esc` / `chat_esc` → Primed → browse).
6. Oracle transcript_view_1:
   - `browsing_search_and_selection_consume_escape_before_mode_exit`, `browsing_footer_adapts_to_width`
   - `browsing_arrows_and_vim_keys_navigate_without_editing_the_draft`
   - `escape_restores_reading_origin_after_details_navigation_and_resize`
   - `cancelling_owned_backtrack_returns_arrow_keys_to_the_composer`
   - `enter_preserves_search_backtrack_and_modal_ownership_while_scrolled`
   - `browsing_details_use_the_remapped_chord_without_cancelling_preview`
7. Pages: `tests/pages/backtrack.rs`.

### 3.7 Range (held mouse/keyboard selection)

1. Gate: `ui.selection.held()` (old step 10).
2. `transcript::selection::key(press) -> Option<selection::Key>` → `on_select` (today `ChatMsg::Selection` → `reader::selected`).
3. Mouse:
   - `ui.selection.owns_pointer_point(..)` swallows the pointer key (old step 11);
   - `hold_pointer_point` / `clear_pointer_point` come from the transcript's SelectionArea.
4. `Edge::Plan` copies a held selection before `plan_mode::ask`.
5. Oracle transcript_view:
   - `right_click_retains_selection_until_confirmed_and_preserves_reading_position`
   - `right_click_requires_a_nonempty_selection_and_a_press_inside_the_transcript`
   - `find_and_shift_click_release_copy_payload`
   - `copy_on_select_*`
   - `selection_mouse_does_not_open_links`
   - `composer_paste_releases_selection_and_retains_normal_cursor_movement`
   - `configured_ctrl_space_submit_wins_over_transcript_selection`
6. Pages: `tests/pages/selection_keys.rs`.

### 3.8 Presets (HUD keys)

1. Gate: the presets HUD is open. Today that is `BannerGate.quick_menu: Rc<Cell<bool>>`. After the change it is BottomOverlay's `presets` flag (§6.2), read through the `OverlayFlags` handle passed to `mode_keys` (risk R4).
2. `sheets::select::hud::Step::of(press)` (hud.rs:55):
   - DISMISS → Close;
   - ENTER → Hold;
   - QUICK_NEW / QUICK_SETTINGS / QUICK_EDIT / QUICK_DELETE;
   - QUICK_SLOT digits → `Slot(u8)`;
   - otherwise Other.
   - Helpers: `is_taken()` :82, `wants_composer()` :87, `wants_settings()` :92.
3. Handling (`P/session/presets.rs:29 key`):
   - `Open`: `gate_of` (:90) → emit `chat::Intent::Quick { gate, open: Open::Menu }`; set the menu only when `gate == Ready`.
   - `gate_of`: side or parent-owned → Blocked; session not Ready → Starting.
   - Else `hud::recalled(step, &quick) -> Option<String>` (:132) → `recall` (:127): queue, or `actions::run(.., DeferredLine::Preset)`.
   - Or `hud::opening(..)` (:101) → `Intent::Quick` / `OpenQueueDialog(QueueOpen { dialog: QueueDialog::Preset })`.
   - `settings_of` (:103) and `composer_of` (:115) are pure. Move the file to `P/presets_keys.rs` (or `sheets/select/quick/keys.rs`), typed `<S>`.
4. Oracle:
   - chat_commands_3: `queued_behind_presets`, `the_presets_hud_does_not_hold_the_queue`, `nested_presets_editor_holds_the_queue_until_the_last_escape`.
   - chat_popups_4: `saved_quick_dials_save_and_clear_picker_snapshots`.
   - Pages: `tests/pages/presets_menu.rs`, `quick_dials.rs`.

### 3.9 detailed-close

1. Gate: `may_close_transcript(&ui)` (input.rs:40):

   ```rust
   ui.modes.detailed() && !ui.modes.browsing() && ui.input()==Input::Plain
     && !ui.selection.held() && !ui.select.extending() && !ui.activity.focused()
   ```

2. A press matching `PAGER_CLOSE_TRANSCRIPT`, other than Esc (Esc is ladder step 8, same gate), → `ui.modes.switch_details(&ui.follow, ui.find.active(), true)`.
3. Move `may_close_transcript` to `W/thread_ui.rs` as `ThreadUi::may_close_transcript(&self)`; it is a pure reader.
4. Oracle: pager `transcript_overlay_*`; transcript_view `owned_details_keep_the_composer_cursor_and_screen`.

### 3.10 Workspace single keys (stays until the Dock slice)

Old install step 13: `side_pane::single`. It becomes the outermost layer in `mode_keys` (gate `workspace`), unchanged.

### 3.11 Delete / tests

- Delete: `P/session/input.rs` (install, focus and hints move to §1.1.5/6 and §3) and `P/session/reader.rs` (moves to transcript `on_select` / `on_browse`).
- Tests constructing them: none. Run the `tests/pages/*` files above and the shards transcript_view_1..5 and pager.

---

## §4 BottomPane

Today: `P/session/bottom.rs:42 body()`. New: `P/bottom_pane.rs`, `BottomPane { ui, focused: bool, passive: bool }`, stateless.

### 4.0 Layout (order matters; oracle snapshots)

- Passive presentation: `Column[ StatusRow, Padding(ComposerSlot), SizedBox(h=1) ]`.
- Focused presentation, a `Column`:
  1. presets HUD `sheets::select::hud::view(cx)` (hud.rs:145) when open (§6.2)
  2. `StatusRow`
  3. `QuestionSummary` when `asking > 0 && !editing`
  4. `NoticeLine`
  5. `EditWatch`
  6. `ShortcutOverlay` panel when open && !searching (§6.1)
  7. `BackendControl`
  8. `PendingThreads`
  9. `Banners`
  10. `ComposerGap`
  11. `ComposerSlot` inside `ComposerBox{..}.slot()` (§5)
  12. `StatusRows { spans, composer, footer }` when not startup / read-only / provider / editing
- Then `footer::safety::slot(.., child)`; `raise(line_interests)` for the rebuild set.
- `with_titles` (bottom.rs:302): `banners::reserve_of(..)` → `ReserveSelector` replaces the pane. Oracle `chat_live_2: luna_reserve_selector_supports_arrows_enter_shortcuts_and_escape_without_losing_draft`.
- `sheets::dialogs::Panel { running, agents, queue: startup, esc_primed, enhanced, modes, voice }.with_flags(cx)`, then `shortcut_panel(cx, Panel) -> (AnyWidget, &str)`; this feeds the ShortcutOverlay.

### 4.1 StatusRow

- `P/activity.rs` `StatusSlot { hook: Option<String> }` (build :225; selects `Run` itself). `status::PendingInput { questions: bool }` (`P/status/pending.rs:74`) is mounted inside it (activity.rs:472).
- Hook reveal:
  - `P/hook_reveal.rs`: `REVEAL_DELAY` 300 ms; `Reveal::{shown(runs, cx, msg), dispose}`. Today it is page State and sends `ChatMsg::HookRevealed`.
  - Make a stateful `StatusRow { ui }` that owns `Reveal` (Timer, app_binding.rs:1494) and passes `hook` to `StatusSlot`.
- `Run` (activity.rs): `of`, `hooked`, `asking`, `running`, `wait_only`, `has_activity_rows`, `compacting`, `failure`, `word`.
- Oracle:
  - chat_status_2: `quiet_hook_cleanup_starts_when_the_hook_is_revealed`, `overlapping_hook_live_cell_tracks_parallel_quiet_hooks`, `interrupted_turn_clears_visible_running_hook`.
  - chat_status_3: `hook_status_reflows_without_displacing_controls_or_details`.
  - pane_footer_2: `status_and_queued_messages_snapshot`, `queued_messages_visible_when_status_hidden_snapshot`, `render_pending_steers_above_queued_messages`, `pending_input_preview_desired_height_empty`.

### 4.2 QuestionSummary

- `P/status/questions.rs` `QuestionSummary { count, countdown }`. Count and countdown come from today's `P/session/questions.rs:50,58` (`waiting(cx)` = `FeatureStates.async_questions.of → Vec<AQuestion>`). The leaf selects them itself.
- Strings: `P/status/strings.rs::{questions(n), countdown(s)}`.
- Hidden while the questions editor is open (`ui.questions` is_open).

### 4.3 NoticeLine

- `P/banners.rs` `NoticeLine` (selects `ScreenStates.chat.notes`). Unchanged.

### 4.4 EditWatch

- `P/backtrack/mod.rs` `EditWatch` (stateful). Unchanged.

### 4.5 PendingInput

- Lives inside StatusRow (§4.1). Its doc entry is `P/status/entries.rs:106`.
- Oracle:
  - chat_commands_1: `default_shortcuts_edit_most_recent_queued_message`, `unbound_queued_message_edit_does_not_fall_back_to_alt_up`, `queued_message_edit_hint_displays_configured_chords`.
  - chat_approvals_2: `questions_and_queued_messages_share_the_resolved_shortcut`.

### 4.6 PendingThreads

- `S/sheets/approvals/banner.rs:84` `PendingThreadsBanner`. Unchanged.

### 4.7 BackendControl

- Text: `session.cycle_label(thread, drawn.offer)` → `Strings::backend(label)` + `Strings::backend_key` ("\u{2303}x b", `P/strings.rs:404`) + `Strings::backend_cycle` (" to cycle", :474).
- Hidden while searching, while the shortcut overlay is open, and while the presets menu is open.
- New leaf `BackendControl { ui, hidden: bool }`. It selects `drawn` / `session` / `thread` itself.

### 4.8 Banners (slice-2 debt lives here)

`P/banners.rs` (725 lines) today:

- `BannerId { Backend(BackendId, Ticket), Security(u64) }`, `pick<S>(row, hs, cx)`, `dismiss<S>(gate, hs, cx)`.
- `BannerKeys { backend, actions, dismissible }`.
- `BannerGate { keys: Rc<Cell<BannerKeys>>, options, dismissed: Rc<Cell<u64>>, quick_menu: Rc<Cell<bool>> }`.
- `BackendBanners { gate, dismissed }`: its build WRITES `gate.keys.set(..)` (ratchet `banners.rs 1`). It is hidden while running.

The Composer reads `BannerGate` through `DraftKeysConfig { banner: BannerGate, .. }` (`P/composer/draft_keys.rs`): digits → `DraftAction::BannerPick(usize)`, Esc → `BannerDismiss`, and it reads `banner.quick_menu`.

Target:

1. Add a pure `fn shown_banner(session:&SessionSlice, thread:&ThreadModel, dismissed:u64, running:bool) -> Option<BannerKeys>` in banners.rs, called by both `Banners` (build) and the page. The page passes `banner_keys: Option<BannerKeys>` into `DraftKeysConfig` in place of `BannerGate`. With no write in build, the ratchet goes to 0.
2. `dismissed` lives in BottomPane-owned local State or in ThreadUi (UI-only, per thread).
   - Oracle `banner_hidden_during_task_waits_for_redraw_before_accepting_dismissal` needs "keys are live only after the banner was drawn". That is what the build write models today.
   - Check this test FIRST (risk R7).
3. `quick_menu` moves to BottomOverlay (§6.2).
4. `reserve_of`, `ReserveSelector` and `web_spans` stay.

Oracle:

- pane_footer_2: `inline_banner_snapshot`, `backend_banner_snapshots_and_numbered_actions`, `promoted_banner_uses_picker_hints_and_preserves_the_draft`, `hidden_banner_preserves_input_before_render_and_after_resize`, `partially_clipped_banner_preserves_hidden_action_shortcuts`, `banner_hidden_during_task_waits_for_redraw_before_accepting_dismissal`, `information_banner_preserves_input_and_honors_dismissal`.
- chat_live_2: `backend_banner_*`.

Re-point callers: `DraftKeysConfig.banner`, and the deleted slot.rs / bottom.rs. Ratchets: `build_purity_ratchets.txt:31` and `adr013_ratchets.txt:40`.

### 4.9 ComposerGap

Order of choice:

1. `live::limits::notice_of(session, backend, model) -> Option<UsageNotice>` (`P/live/limits.rs:36`).
2. Startup launching → `Strings::resuming_session` ("  Resuming session…", :422) or `Strings::forking_session` ("  Forking session…", :435). Use `transcript_header::startup_draft(session)`.
3. Else `transcript::follow::gap(cx, ui.follow.clone(), ui.selection.clone(), status_above, notice)`.

- Hidden while the questions editor is open and while the mention / slash popups are open.
- Oracle transcript_view: `follow_control_click_preserves_draft_caret_and_composer_geometry`, `default_page_up_still_scrolls_the_transcript`, `empty_enter_returns_to_latest_with_contextual_hints`.

### 4.10 Delete / tests

- Delete: `P/session/bottom.rs`, `P/session/frame.rs` (its selectors spread over the leaves), `BannerGate`.
- Tests constructing them: none. `tests/pages/chat_status.rs`, `footer_native.rs`.
- Shards: pane_footer_2, chat_status_1/2/3, chat_live_2, chat_approvals_2.

---

## §5 ComposerSlot

Today: `P/session/slot.rs:44 slot()` → `Slot { composer, footer, placeholder, editing }`. New: `P/composer_slot.rs` `ComposerSlot { ui, focus: FocusNode, focused: bool, workspace: bool }`, stateless.

The first match wins:

1. ForkWait (inside ReadOnlyNotice, §5.2).
2. ProviderLock (§5.3).
3. ReadOnlyNotice (§5.2).
4. QuestionsEditor (§5.4).
5. Composer (§10) plus FooterSlot (§11). Each of 1–4 brings its own footer through `FooterSlot::replaced(ui, footer)`.

### 5.1 Composer path

```rust
Composer::new(ui, node)                     // .passive().workspace() when non-Solo
  .draft_keys(DraftKeysConfig { banner, running, overlay, edit_queued, on_action: Handler<DraftAction> })
  .on_changed(..).on_submitted(..).on_picked(..).on_queue(..).queueing(task_running)
  .with_history_field(..)
  .mode_layers(..)                           // NEW, §3.0
```

`on_action: Handler<DraftAction>` mapping:

| variant | action |
|---|---|
| `Page(i8)` | `follow.page` |
| `Beginning` | `history::to_beginning` |
| `Latest` | `jump_to_latest` |
| `BannerPick(usize)` | `banners::BannerId::pick` |
| `BannerDismiss` | `banners::BannerId::dismiss` |
| `EditQueued` | `ThreadIntent::EditQueued` |
| `CtrlD` | quit-on-empty |
| `Shortcuts` | toggle the overlay (§6.1) |
| `Agents` | `open(Target::Agents)` |

Restrictions follow `composer_state(thread, closing)`:

- `ParentOwned` → `.worded(Placeholder::ParentOwned)`
- `ShuttingDown` → `.disabled()`
- `Unavailable` → `.restricted(Restricted::UnavailableThread)`
- `SetupRunning` placeholder when `setting_up`
- `Side` placeholder

Cloud wait (`P/session/cloud_wait.rs:12`): `session.cloud_switch == Some(CloudSwitch::Connecting)` → `.restricted(Restricted::DraftHandoff)`. Inline it.

Submit (`P/session/send.rs:97`): `composer_sends` (questions), `confirm_startup`, or `actions::run_line`. Empty draft and not primed → `jump_to_latest`.

Other handlers:

- `queue_draft` (:131): busy → `Delivery::Queue`.
- `picked` (:157): a `/cmd` runs; `/clear` clears first.
- `edit_queued` (:173).
- `provisional(cx)` (:22): `Provider::<ProvisionalDraft>`. `provisional_input` (:29).

Footer:

```rust
FooterSlot::new(ui).shortcuts(flags.shortcuts)
  .hint_override(if flags.presets { Some(vec![]) } else if startup_waiting { Some(vec![
      (s.startup_waiting.into(), String::new()), (s.startup_cancel_key.into(), s.startup_cancel.into())]) } else { None })
  .search_hooks(node, on_changed)
```

- `Strings::startup_waiting` = "Waiting for startup" (:423); `startup_cancel_key` = "esc"; `startup_cancel` = "cancel".
- Non-Solo: `thread_scope` wraps it.
- Oracle: chat_commands_3 startup_*; chat_live_1 `owned_bottom_pane_preserves_draft_cursor_and_read_only_notice`.

### 5.2 ReadOnlyNotice (with ForkWait)

1. Read-only (external writer):
   - `P/external_writer.rs` `notice(..)` + `footer(..)` with `with_warning_notice`.
   - Keys: `RETRY_WRITER` → `hs.open_thread` (`lock.rs:20`); `FORK_WRITER` → `agents::Intent::Fork(id)` + set forking (`lock.rs:74`); `QUIT_READ_ONLY`.
   - Esc → `open(Target::Agents)`.
   - It needs its own `Focus(can_request_focus, autofocus)` + `Shortcuts`, because the composer is not mounted.
2. ForkWait:
   - while forking, `Padding` + `Strings::forking` ("Forking conversation…", :421) and `FooterSlot::replaced(ui, empty)`;
   - it takes no key;
   - cleared by `Edge::ForkFailed`, by a thread switch (remount), or by the fork landing.
3. State:
   - `ReadOnlyNoticeState { forking: Option<ThreadId> }`, keyed `Key::object(&ui)`.
   - §8.3 says to re-derive it from core, but core has NO fork-in-flight record (only `Edge::ForkFailed`). Either add one in core, or accept local State plus the edge (risk R9).
4. Re-type `external_writer.rs` from `Cx<ChatState>` / `ChatMsg::*` to `<S>` + `Handler<ReadOnlyKey>`.
5. Oracle:
   - chat_live_1: `external_writer_view_shows_notice_instead_of_composer`, `external_writer_fork_progress_restores_the_previous_view`, `external_writer_notice_uses_current_transcript_shortcut`, `external_writer_notice_offers_command_center`, `owned_bottom_pane_preserves_draft_cursor_and_read_only_notice`.
   - transcript_view_1: `external_writer_escape_returns_to_command_center_without_editing`.

### 5.3 ProviderLock

1. `live::provider_error::Lock::of(..)`, `notice(..)` + `footer(..)`.
2. Keys: `provider_error::keys(keymap, can_continue)` re-typed to `Vec<(KeyPress, LockKey)>`, `enum LockKey { Continue, New, Others }`:
   - Continue → `ScreenIntent::from(chat::Intent::Session { command: SlashCommand::New, intent: SessionIntent::ContinueChat { message } })`. `message = Strings::provider_continue_message(name, path)` (`P/strings.rs:687`, pub(super)).
   - New → `SessionIntent::New { name: None }`.
   - Others → `open(Target::Resume)`.
   - Sources: `P/session/lock.rs:29,48,63`.
3. Esc: `ui.modes.close()` + `open(Target::Resume)`.
4. `can_continue = screen_slots().chat.path.is_some()`.
5. Its own `Focus` + `Shortcuts`.
6. Oracle:
   - chat_live_1: `provider_error_preserves_draft_and_survives_thread_navigation`.
   - transcript_view_1: `provider_error_escape_opens_resume_picker`.
   - Pages: `tests/pages/chat_provider_error.rs`.

### 5.4 QuestionsEditor

1. Builds `AsyncQuestions { questions, seed, queued, options_only: false, fit: true, saved, host: Some(Host(ui)), on_outcome }`, keyed "questions" (today `P/session/questions.rs` `editor()`).
2. Open / close:
   - `ui.questions.0.open`, set by `edit_key` and cleared by `close_editor`;
   - Esc closes it (ladder step 3).
3. `on_outcome(Outcome)`:
   - `Submit`: queue or `hs.submit`, then `answered = true` + Resolve;
   - `Skip`;
   - `Edge { forward }`;
   - `Seen` → Snooze;
   - `Interrupt`.
4. TurnEnded: `ui.questions.0.ended.take(..)` → `recover_questions` → `features::verb(QuestionIntent::TurnEnded)`.
5. `composer_sends` / `answer_sent` decide whether `Edge::Submitted` clears the main draft.
6. State:
   - `QuestionsHold` stays in ThreadUi (§8.2).
   - The tree wants `answered` in editor State, but the Composer's Submitted edge reads it (`answer_sent`). It stays unless that edge moves here (risk R8).
   - Give it methods (`open/close/is_open/answered/mark_answered/ended`) instead of raw `Cell`s.
7. Oracle chat_approvals_2: `question_turn_end_*` (5), `accepted_question_answer_uses_existing_delivery_and_keeps_main_draft`, `question_editor_keeps_working_status_and_queued_messages_visible`, `questions_and_queued_messages_share_the_resolved_shortcut`, `live_async_question_notifies_once_and_takes_priority_over_turn_completion`.
8. Pages: `tests/pages/async_questions_input.rs`, `async_questions_turn_end.rs`.

### 5.5 Delete / tests

- Delete: `P/session/{slot,lock,questions,send,cloud_wait}.rs`.
- Tests constructing them: none.
- Shards: chat_live_1, chat_approvals_2, chat_commands_3.

---

## §6 BottomOverlay

### 6.0 Ownership (§8.2: local State)

- New `P/bottom_overlay.rs`: `BottomOverlay { ui, child }`, stateful. `BottomOverlayState { shortcuts: bool, presets: bool }`.
- Readers outside the overlay:

  | reader | reads |
  |---|---|
  | ComposerSlot footer | `shortcuts`, `presets` |
  | BackendControl | hidden by either |
  | Transcript | `allow_blossom` |
  | AmbientPet | hidden |
  | DraftKeys | `overlay` |
  | Presets layer | gate |
  | Esc ladder step 1 | `shortcuts` |

  So the overlay must wrap the WHOLE page column (Transcript + BottomPane + pet).
- It publishes `Provider::value(OverlayFlags { shortcuts, presets })` and `Actions` (`ToggleShortcuts`, `OpenPresets`, `CloseOverlay`).
- The Presets EditingKeys handler has no cx. Hand it an `Rc<Cell<bool>>` mirror updated in the overlay's `update`, not in build.
- `/presets` (`P/actions.rs:318`) and `LeaderTarget::OpenPresets` call `Actions::maybe_invoke(cx, &OpenPresets)`. That searches UP from the caller's cx; `run_line` runs on the page's cx, which is ABOVE the overlay. Either the overlay State lives in the page (`SessionPageState { overlay }`) or `run_line` gets a handler (risk R4).
- Keyed by `Key::object(&ui)`, so it resets on a thread switch.

### 6.1 ShortcutOverlay

1. Toggle:
   - `?` on an empty draft (`DraftAction::Shortcuts`);
   - `pages.key_shortcuts` (page hints).
2. It persists while a task runs.
3. Esc closes it before anything else, including the inline banner.
4. Panel: `sheets::dialogs::shortcut_panel(cx, Panel{..}.with_flags(cx))`, `shortcut_panel_fixed`. It is BottomPane item 6, hidden while searching.
5. While open:
   - BackendControl is hidden;
   - the footer gets `.shortcuts(true)`;
   - the pet is hidden;
   - blossom is off.
6. Oracle:
   - composer_1: `shift_question_mark_toggles_shortcut_overlay_when_empty`.
   - composer_2: `shortcut_overlay_persists_while_task_running`.
   - small_dialogs_2: `shortcut_overlay_*` (4).
   - pane_footer_2: `escape_closes_shortcut_help_before_inline_banner`.

### 6.2 PresetsMenu (HUD)

1. Open: leader or `/presets` → `hud::Step::Open` (§3.8.3). `presets = true` only when `gate == Ready`.
2. View: `hud::view(cx)` at the top of the BottomPane column.
3. Keys: §3.8.
4. Close: Close / Esc / a recalled preset.
5. Footer `hint_override(Some(vec![]))` while open.

### 6.3 Delete / tests

- Delete: `BannerGate.quick_menu` and `ChatState.shortcuts`.
- Tests: `tests/pages/presets_menu.rs`, `quick_dials.rs`.
- Shards: composer_1, composer_2, small_dialogs_2, chat_commands_3, chat_popups_4.

---

## §7 FooterSlot / FindBar

- FooterSlot is finished (§11). It already picks the Find footer through `transcript::find_footer::slot`.
- New: Find field key ownership. The field is `ui.find.query()` with node `ui.find.node()`.
  - Wrap its `TextField` (text_field.rs:166) in the Find `EditingKeys` (§3.4b), where `find_footer::query_row` builds the field.
  - The page Focus duties for this field move into that EditingKeys: find-selection keys, and swallowing `PAGER_CLOSE_TRANSCRIPT` (input.rs:223).
- `.search_hooks(node, on_changed)` (Ctrl+R history search) is unchanged.
- Oracle:
  - transcript_view_1: `find_owns_editor_chords_without_changing_the_composer_draft`, `inline_transcript_search_draws_and_escape_precedes_backtrack`.
  - Pages: `tests/pages/find_footer.rs`, `find_kit.rs`.
- Delete: nothing.

---

## §8 AmbientPet

- `S/sheets/pets/ambient.rs`:
  - `pub(crate) struct Pet { pub thread: ThreadId, pub hidden: bool, pub motion: Motion, pub ui: Rc<ThreadUi> }` (:31), PartialEq uses `ptr_eq` on ui;
  - `cover(pet: Pet, child: AnyWidget) -> AnyWidget` (:47);
  - `reserve(child)` (:169), used by ComposerBox.
- Motion (`P/session/overlay.rs:160 pet()`):
  - `run.asking > 0` → Waiting;
  - `run.running()` → Running;
  - `run.failure(&session).is_some()` → Failed;
  - else Idle.
- `hidden` when any of these hold:
  - the shortcut overlay is open;
  - the presentation is not focused;
  - the presets menu is open;
  - searching (`ui.draft.search_state().is_some()`);
  - the questions editor is open.
- Make it `AmbientPet { ui, focused, child }`, stateless. It selects `Run`, reads `OverlayFlags` and `ui.questions`, and calls `ambient::cover`.
- Oracle:
  - chat_status_1: `ambient_pet_stays_hidden_until_a_pet_is_selected`, `ambient_pet_screen_bottom_anchor_uses_terminal_bottom`, `ambient_pet_reduces_stream_width_and_composer_text_width`, `ambient_pet_draw_uses_terminal_screen_area_not_short_inline_viewport`, `ambient_pet_hides_notification_text_overlay`.
  - transcript_view_1: `owned_transcript_keeps_text_out_of_the_pet_columns`.
  - Pages: `tests/pages/ambient_pet.rs`, `tests/app/navigation.rs: pets_is_a_sheet_over_the_session_page`.
- Delete: `overlay::pet`.

---

## §9 ChordGuide (finished; mount only)

`P/composer/chord_guide.rs`:

- `ChordReveal` (stateful): a 350 ms `CHORD_REVEAL_DELAY` Timer on `FocusNode::keys_changed` (node.rs:1237).
- `ChordGuide` (stateless): reads `cx.active_keys()`; compact below 7 rows.
- Mount: keep `ChordReveal` as a child of the inner Stack (§1.1.1), under the TooSmall cover and inside the leader layer.
- Oracle:
  - composer_4: `shortcut_footer_displays_configured_chords`.
  - transcript_view_1: `browsing_details_use_the_remapped_chord_without_cancelling_preview`.
  - Pages: `tests/pages/composer_chords.rs`.

---

## §10 Composer (finished; short card)

`P/composer/`:

- `Composer::new(ui: Rc<ThreadUi>, node: FocusNode)`. Builders:
  - `with_history_field`, `passive` (pub(super)), `on_changed(Handler<Rc<str>>)`
  - `restricted(Restricted)`, `worded(Placeholder)`, `disabled()`
  - `on_submitted(Handler<Rc<str>>)`, `on_picked(Handler<Rc<str>>)`, `on_queue(Handler<()>)`, `queueing(bool)`
  - `draft_keys(DraftKeysConfig)` (pub(crate)), `workspace()`
- `enum Placeholder { ParentOwned, Side, ShuttingDown, Disabled, SetupRunning }`, `.text(strings)`.
- `submission(ui)`, `clear_cancelled`, `clear_sent`.
- `ComposerBox { ui, focus, flags, tiers, shell, eligible, hidden, placeholder, passive, composer: AnyWidget }.slot()` (`box_widget.rs`):
  - a `Flexible`, flex 0 or 1000 depending on whether a popup is open;
  - build: `Column[ mention::slot, slash_options::slot, VoiceStrip, Sparkle(BoxWidget prompt surface(ambient::reserve(composer))) ]`;
  - `flags` / `tiers` come from `Frame::commands()`, which moves into ComposerSlot.
- `draft_keys.rs`:
  - `enum DraftAction { Page(i8), Beginning, Latest, BannerPick(usize), BannerDismiss, EditQueued, CtrlD, Shortcuts, Agents }`;
  - `DraftKeysConfig { banner: BannerGate, running, overlay, edit_queued, on_action: Handler<DraftAction> }`. `banner` changes to `Option<BannerKeys>` (§4.8).
- `chords.rs`:
  - `enum LeaderTarget { ChangeHost, SelectTranscript, OpenPresets, VoiceMute, CloseTranscript, OpenTranscript, Workspace(side_pane::Msg) }`;
  - `LeaderGates { ui, keymap, control, voice_controls, workspace, focused, provisional, composer_active }`;
  - `leader_layer(gates, Handler<LeaderTarget>, child)` (`sequence_timeout(None)`, `Replay`);
  - `editor_layer` (internal, `KEY_CHORD_TIMEOUT`);
  - `is_any_chord_prefix`.

Edges it needs: Submitted, Restore, Replayed, Recorded, Draft (§1.1.12). Put the handlers in `P/composer/edges.rs` and call them from the page Listener.

Needed change: `.mode_layers(..)` (§3.0). Known debt (not this slice): Composer build calls `cx.local_sender()(..)` in build.

---

## §11 Footer (finished; short card)

`P/footer/mod.rs` exports `Aura, Effort, Prompt, Flash, Tone, FooterSlot, Sparkle, StatusRows, entries`.

- `FooterSlot::new(ui)`, `FooterSlot::replaced(ui, footer: AnyWidget)`, `quit`, `esc_idle`, `esc_primed`.
- Builders: `.agents`, `.shortcuts(bool)`, `.hint_override(Option<Vec<(String,String)>>)`, `.flash`, `.search_hooks(FocusNode, Handler<Rc<str>>)`.
- Build: a `ListenableBuilder` over modes, draft and composer. Inside `transcript::find_footer::slot` it picks one of: the Ctrl+R search footer, the query footer, the close hint, the esc-primed line, or `transcript::follow::footer(..)` wrapped by `transcript::browsing::footer`.
- `StatusRows { spans: Vec<Span>, composer: AnyWidget, footer: Option<AnyWidget> }` (`footer/status_rows.rs`). spans = `status_spans(..)` + agent label; it needs context, cost and plan.
- `Effort::over(cx, child)` (`footer/effort.rs`).
- `safety`:
  - declare it in `footer/mod.rs` (today it is `#[path]`-mounted by session_page);
  - re-type `slot` to `(ui, composer_focus: FocusNode, on_stop: Handler<()>, child)`. `on_stop` = `ui.draft.discard(&ui.composer)` + close the questions editor.

Edges it needs: none.

---

## §12 Surprises and risks

- **R1** EditingKeys order is nearest-first. ModeKeys above the Composer runs AFTER DraftKeys and codex editing. It needs a new innermost Composer slot `mode_layers` (§3.0).
- **R2** Mounting an EditingKeys wrapper conditionally remounts the Composer State. Layers must be always mounted and gate themselves.
- **R3** No EditingKeys sees keys when the composer is not mounted (read-only, provider lock, questions editor) or when the Find field has focus. Fix: a FindBar EditingKeys plus page Shortcuts sharing the pure `take` fns.
- **R4** The overlay flags have 7 readers, and `/presets` is invoked from `actions::run_line` on the page's cx, which sits ABOVE a local BottomOverlay. `maybe_invoke` only searches upward. Decide: overlay State in SessionPageState, or a handler into run_line.
- **R5** `key_actions` + `keys.rs` are a rules-enforced registry (ui_registry Registry 1, build.rs, HUB budgets). Deleting them is a rules change. Recommend keeping them with a re-typed `run`.
- **R6** `directives::Listener` has one handler and one sanctioned reader (`adr013_directives_read_in_one_place`). Keep one page Listener that fans out to node fns. `Due` needs `run_line`.
- **R7** `BackendBanners` writes `gate.keys` in build (ratchet `banners.rs 1`), and DraftKeys reads it. A pure `shown_banner` must keep "keys live only after draw" (`banner_hidden_during_task_waits_for_redraw_before_accepting_dismissal`).
- **R8** `QuestionsHold.answered` is read by the Composer Submitted edge (`answer_sent`). It cannot move to editor State without moving that edge.
- **R9** Forking has no core record. §8.3 "re-derive from core" needs a core field, or accept local State + `Edge::ForkFailed`.
- **R10** Code outside the page (`actions.rs` at its HUB budget 471, `composer/queue.rs`, `rename.rs`, `external_writer.rs`, `live/provider_error.rs`, `footer/safety.rs`, `activity.rs:381`, `side_pane.rs`) is typed on `Cx<ChatState>` / `&Chat` / `ChatMsg`. It all has to be re-typed in the same slice.

---

## §13 Composer review r1 (REDO for shape) and person's decisions, 2026-11-30

Full review: `~/.cache/codexcli/reviews/sp-composer-r1.md`. The writer does the redo in run (b), right after run (a); there is no second writer.

1. EffortScope stays at the common ancestor of ComposerBox and StatusLine, because they share the animation clock. This overrides tree §1b, where EffortScope sits inside ComposerBox.
2. Slash suggestions go the rtwk way:
   - build derives the suggestions from the text;
   - the highlight and the dismissed text live in ComposerBox `State`, never in ThreadUi or ComposerDraft;
   - the rows come from `widgets/options.rs`;
   - if rtwk `Autocomplete` cannot hand its highlight and keys to a list drawn elsewhere, write a minimal example and a gap row G68 in rtwk-gaps.md, and keep today's behaviour.
3. Findings for run (a). These live in hub files being deleted. Rebuild them in the composer node; do not carry them over:
   - F3: startup-confirm (send.rs, session_page.rs);
   - F4: DraftAction→ChatMsg and the BannerGate Cell;
   - F5: LeaderTarget and LeaderGates.
4. Other findings:
   - D1: ChordGuide reads only the keys of its own focus scope, or the Dock draws the guide in both panes.
   - F2: remove DismissScope and MouseTracker; the oracle has no such behaviour.
   - F6: build sends and writes nothing. Extend build_purity to cover messages sent from build.
