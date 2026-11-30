# Session Page — target widget tree (sp-tree, 2026-11-30)

The design that slices of the Session Page are built from: the page as a Flutter developer would
write it on rtwk. The oracle (`codex-rs/tui`) specifies behaviour only, and its bugs are fixed,
not copied (`kit::na`). Fixed: core and ADR-003 (one `ThreadModel` per thread, changed by
`apply`; screens keep no thread state), the presenter for the dialogs core decides (plan §4.2),
no new app framework, rtwk unchanged. Base: `claude/tui-rtwk` ad69689d3.

## 0. Rules of the tree
1. **Who owns a key follows from the tree.** rtwk asks the field's `Autocomplete`, then the
   `EditingKeys` above the field (nearest first), then the field, then the `Shortcuts`/`KeyBindings`
   on the focus path. A layer that holds the first key of a sequence gets the next key first
   (`FocusNode::hold_keys`). The page writes no ordered chain of `if`s.
2. **A transcript mode is a layer, not a branch.** Select, copy, Find-reading, activity focus,
   prompt browsing and a held mouse range are each one `EditingKeys` above the composer, mounted
   only while its mode is on. Its keys come before the field's. Any other key ends the mode and
   goes on to the field (oracle: the composer keeps the caret). The modes exclude each other
   (`Input`), so there is no precedence to write.
3. **Keys the field never takes** (modifier combinations, F-keys, Tab, Esc, leader chords) are one
   `Shortcuts` + `Actions` at the page. Each `CallbackAction` has an `enabled(..)` read from a
   provider `select` in build. A disabled action passes its key on (rtwk). The footer's hints
   are the same layer's `hints`.
4. **Each leaf selects its own field** (`select` with `eq`). Animated leaves use an
   `AnimatedBuilder` over a controller in their `State`. A build writes nothing: no `Cell`, and no
   copy of a controller in the page's state.
5. **State has one owner**: core `ThreadModel` (facts, IO), the thread's controllers in `ThreadUi`
   (UI state that outlives a widget: per thread, survives a thread switch), or the `State` of the
   widget that draws it.

## 1. The tree
```
Navigator home (app/view.rs)
└ Dock?                StatefulWidget: SplitView[parent SessionPage | FocusScope(SideTabs, child SessionPage)]
  └ SessionPage        StatefulWidget(ui: Rc<ThreadUi>, presentation): keyed by thread id
    └ Actions          CallbackAction per page intent (§3 "page"), enabled(..) from select
      └ Shortcuts      keymap → intents; "leader …" sequences, sequence_timeout(None); .hints(..)
        └ Stack(fit: expand)
          ├ AmbientPet                StatelessWidget (select motion); covers the page (pets)
          ├ Column(max; inline: min)
          │ ├ Expanded  Transcript          StatefulWidget (§1a)
          │ └ IgnorePointer(patch/plan route) BottomPane   StatelessWidget
          │   └ SafetySlot | ReserveSelector | Column(min) of:
          │     ├ BottomOverlay   ListenableBuilder(ui.bottom_overlay): ShortcutOverlay | PresetsMenu
          │     ├ StatusRow       StatefulWidget: select run/hooks; hook-reveal Timer in its State
          │     ├ QuestionSummary StatelessWidget (select waiting questions, editor closed)
          │     ├ NoticeLine, EditWatch, PendingInput, PendingThreads   StatelessWidget each
          │     ├ BackendControl  StatelessWidget (select cycle label); key = page action
          │     ├ Flexible  Banners  StatefulWidget(BannerController from SessionPage)
          │     ├ ComposerGap     ListenableBuilder(follow, mentions): follow control | usage notice | copy feedback
          │     ├ ComposerSlot    StatelessWidget: one of (select thread state)
          │     │   ForkWait | ReadOnlyNotice(Focus+KeyBindings) | ProviderLock(Focus+KeyBindings)
          │     │   | QuestionsEditor(Focus; own keys) | ComposerBox (§1b)
          │     └ FooterSlot      ListenableBuilder(find): FindBar(TextField+EditingKeys) | Footer
          │                         Footer = AdaptiveRow of self-selecting indicators (rn-footer)
          ├ ChordGuide   StatelessWidget: reads FocusManagerKeys::active_keys() while a sequence is held
          ├ TooSmall     LayoutBuilder: blank BoxWidget under 4 rows
          ├ WindowTitle  StatelessWidget (select status items); spinner via AnimatedBuilder
          └ DirectiveListener per consumer (Composer, ComposerSlot, SessionPage: §2 "edges")

§1a Transcript   StatefulWidget(follow, selection, reader_mode, find, disclosed)
└ ModeKeys       ListenableBuilder(reader_mode, find, selection): mounts the EditingKeys of the active mode
                 (it is an ancestor of the composer; placed at SessionPage level, documented here)
└ Stack
  ├ SelectionArea(controller = ui.selection, on_copy → copy intent, decorations = caret)
  │ └ ListView::builder(reverse, stick_to_bottom, controller = ui.follow.list, find_index, item_text)
  │     item = Cell row (cells/*, unchanged; keyed ItemKey); detailed vs plain = reader_mode policy
  ├ PinnedPromptHeader   StatelessWidget over ViewportCx (prompt_header.rs, landed)
  ├ StartupHeader        before the first session (transcript_header)
  └ Blossom              ListenableBuilder(reader_mode): welcome on an empty chat

§1b ComposerBox  Column(min)
├ MentionOptions        options view in layout above the field (RawAutocomplete optionsViewBuilder; G68)
├ VoiceStrip
└ EffortScope           StatefulWidget: AnimationController of the effort ignition, AnimatedBuilder
  └ Sparkle             StatefulWidget(SparkleController from ThreadUi)
    └ BoxWidget(prompt surface) → Composer  StatefulWidget
        Autocomplete(slash) → EditingKeys(DraftKeys) → EditingKeys(Codex editing: kill ring,
        elements, history, vim, Ctrl+R) → TextArea(controller = ui.composer, focus_node = ui.composer_node)
```
Sheets are not in the column. A feature's `open(cx, args)` or the presenter shows them with
`show_dialog(Dialog::bare)` at the bottom, as pages of a nested `Navigator` (`widgets/sheet.rs`
`bottom`). The dialog brings its own key trap, Esc and focus return. `/diff` and the other static
pagers are `PageRoute`s. Ctrl+T is no route: it switches the `Transcript` to its detailed policy.

## 2. State table
| state today | where now | owner in the target | mark |
|---|---|---|---|
| `edges: Option<Handler<Edge>>` | ChatState | one `DirectiveListener` per consumer, each with its own handler: Restore/Draft/Recorded/Submitted/Replayed/Ready → Composer; ForkFailed → ComposerSlot; Due/Front/TurnEnded/Plan/Removed → SessionPage | move |
| `asking: Rc<Asking>` (open, answered, saved drafts, ended) | ChatState via `ui.held` | `ThreadUi.questions: QuestionsController` (open + drafts survive a thread switch); `answered` → QuestionsEditor `State` | move |
| `resume` (queued command opened a sheet) | ChatState | gone: whoever opens the sheet awaits the dialog's result, then the queue goes on (Edge::Front stays only for routes core opens) | delete |
| `forking: Option<Forking>` | ChatState | `ReadOnlyNotice` `State` (keyed by thread; ForkFailed ends it; the focused notice takes no other key) | move |
| `shortcuts` (overlay open) | ChatState | `ThreadUi.bottom_overlay: ValueNotifier<Overlay{None,Shortcuts,Presets}>` | move |
| `startup_confirm: Option<Confirmed>` | ChatState | `ComposerDraft.confirmed` (an edit or Esc clears it, Edge::Ready submits it) | move |
| `draft_empty`, `draft_shell`, `draft_vim`, `search_rev` | ChatState mirrors | gone: leaves listen to `ui.composer` / `ui.draft` | delete |
| `node: FocusNode` | ChatState / `ui.held(ComposerNode)` | `ThreadUi.composer_node` (one per thread, also in panes) | move |
| `control: Rc<Cell<bool>>` + `ControlChord` leaf | ChatState, frame.rs | gone: `ChangeHost` action `enabled(select(cycle label visible))` | delete |
| `banner.keys`, `banner_blocked` (written by build) | ChatState | gone: DraftKeys reads banner and running from providers at key time | delete |
| `banner.options`, `banner.dismissed` | BannerGate | `BannerController` (options cursor + dismissed generation) in SessionPage `State`, passed to Banners and to the banner actions | move |
| `banner.quick_menu` | BannerGate | `ThreadUi.bottom_overlay` (= Presets) | move |
| `keymap: Rc<RefCell<Rc<Keymap>>>` | ChatState | gone: `Shortcuts` built from `keymap(cx)` in build; EditingKeys layers take it as a prop | delete |
| `composer`, `draft`, `modes`, `selection`, `find` copies | ChatState `Rc<RefCell<..>>` | gone: read from `w.ui` | delete |
| `hooks: Reveal` | ChatState | `StatusRow` `State` | move |
| `Shown`, `Frame`, `BannerBlocked`, `ChatMsg` (30 variants) | session_page.rs, frame.rs, msg.rs | gone: each leaf selects its fields; keys are intents | delete |
| `ThreadUi.composer` (TextEditingController) | ThreadUi | same | keep |
| `ThreadUi.draft` (ComposerDraft: elements, kill, history, shell, burst, vim, search, mentions, remote, clipboard) | ThreadUi | same | keep |
| `ComposerDraft.chord` (held, leader, keyed) | ThreadUi | gone: rtwk sequences in `Shortcuts` (leader), editor chords in the same layer; the guide reads `active_keys` | delete |
| `ThreadUi.follow` (ListController, unseen, moved, beginning, settled, shifting) | ThreadUi | `Follow` keeps the list controller, unseen and beginning; `shifting`/`settled` go with an always-reverse list (§6) | keep / delete |
| `ThreadUi.modes` (Backtrack machine, input, detailed, origin) | ThreadUi | `ThreadUi.reader_mode` (same data, renamed) | keep |
| `ThreadUi.selection` (SelectionAreaController, held, copy_state, pointer_point) | ThreadUi | same; `pointer_point` goes to the mouse-range layer's `State` | keep |
| `ThreadUi.find` (Finder) | ThreadUi | `FindController`; its `held<T>` type map goes | keep |
| `held<T>`: Select, Copy, Activity, Disclosed, PresentationBookmarks, FirstPrompt, DismissedRefusal, VoiceKeys, Marks, inline History | `Finder.held` | named fields of `ThreadUi` (`select`, `copy`, `activity`, `disclosed`, `inline_history`, `marks`, `first_prompt`, `refusal`); `VoiceKeys` gone (an `enabled` of the voice action); `PresentationBookmarks` gone (one list across policies, rn-transcript-list) | move / delete |
| `ThreadUi.sparkle` | ThreadUi | same, read by `Sparkle` | keep |
| Footer props (line, agents, draft_empty, shell, vim, hint_override, flash, handlers) | slot.rs per build | gone: each indicator selects its own (rn-footer); flash = `Timed` `State` | delete |
| Composer `State` (suggest, restricted, edited, inserted, query) | composer/mod.rs | Composer `State` | keep |
| DockState (width, split, tabs_focus, chooser, zoom, hidden, resize, close_pending, docs, viewed_doc, doc_next) | side_pane.rs | Dock `State` | keep |
| DockState `shown_doc: Cell` | side_pane.rs | gone (derived from `viewed_doc` in build) | delete |
| `Presentation` (Solo/Focused/Passive) | prop | prop | keep |
| backend `cloud_switch`, provider error, read-only, queue, steers, questions waiting | core | core (ADR-003) | keep |

## 3. Key table
The owners, in the order rtwk asks them: (1) the field's `Autocomplete`; (2) the **mode layer**
(`ModeKeys`, while a mode is on); (3) **DraftKeys** (`EditingKeys` of the composer); (4) the field
(`TextArea` + Codex editing); (5) the **page** `Shortcuts`/`Actions`; (6) the `Navigator`/dialog.
A focused node that is not the composer (Find field, questions editor, lock notice, side tabs,
resize, a sheet) is its own owner, followed by (5).

| key (keymap id or fixed) | owner | precedence and condition |
|---|---|---|
| `composer.popup_*`, Up/Down/Enter/Tab with suggestions | Autocomplete (Composer) | first while suggestions show |
| presets menu keys (`chat.quick_*`, digits) | mode layer: PresetsKeys | `bottom_overlay == Presets`; any other key closes it and goes on |
| `LIST_*`, Enter, ←, →, Esc on a fold (F4 walk) | mode layer: ActivityKeys | activity focused, not detailed; other key lets go and goes on |
| Find reading: Ctrl+P, Ctrl+N, Enter, Esc, Ctrl+C; selection keys of a paused find | mode layer: FindKeys | `find.reading()` |
| copy mode keys (`/copy`: moves, Enter copy, Esc exit, pages) | mode layer: CopyKeys | `Input::Copy`; takes every key |
| select mode keys (caret motions, mark, `y`, Enter, Esc, `n`/`N`, pager keys) | mode layer: SelectKeys | `Input::Select`, Find not editing |
| `BROWSE_OLDER/NEWER(_VIM)`, Enter, `PAGER_*`, Esc, open-transcript chord | mode layer: BrowseKeys | browsing; other key leaves browsing and goes on |
| Shift+arrows (extend), Ctrl+C / Ctrl+Shift+C / Ctrl+Insert (copy, copy+follow), Esc (clear) | mode layer: RangeKeys | a held selection or a mouse range |
| `PAGER_CLOSE_TRANSCRIPT` (not Esc) | mode layer of the detailed policy | detailed, no other mode |
| `?` (`OPEN_SHORTCUTS`), ← (`OPEN_AGENTS_FROM_LEFT`), Ctrl+D (`QUIT_ON_EMPTY`) | DraftKeys → intents | empty draft, no burst, vim allows |
| banner digits 1..n, `DISMISS` (Esc) | DraftKeys → `PickBanner`/`DismissBanner` | empty draft, unmodified, no turn running, overlay closed |
| `CHAT_EDIT_QUEUED_MESSAGE` (Shift+Left) | DraftKeys → `EditQueued` | queue/steers/questions waiting, before the field's select |
| PageUp/PageDown (`TRANSCRIPT_PAGE_*`), Ctrl+Home/End, Alt+< / Alt+> | DraftKeys → `Page`/`Jump` | always (the field would move its caret) |
| Enter repeat on an empty draft (back to latest) | DraftKeys | `KeyKind::Repeat`, reader away; replaces the raw `InputListener` |
| `COMPOSER_SUBMIT`/Enter, `COMPOSER_QUEUE`, `HISTORY_*`, Ctrl+R (`SEARCH_*`), `SHELL_PREFIX`, `PASTE_IMAGE`, `CLEAR_FOR_CTRL_C`, `EDITOR_*`, `FIELD_*`, `VIM_*`, `GLOBAL_TOGGLE_VIM_MODE`, editor chords | Composer (Codex editing `EditingKeys` + TextArea) | field-local; Submit/Queue/Picked go out as intents |
| Tab (`fixed::TAB`) | page: `QueueDraft` | draft not empty, not shell unless running, no Ctrl+R |
| Ctrl+C (`INTERRUPT_OR_QUIT`) | page: `CtrlC` (side return → feature → interrupt → quit) | after the field's clear and RangeKeys |
| Esc (`ESCAPE`) | page: `Escape` action, the ladder: overlay → startup confirm → detailed+empty → begin browsing → close detailed → back to latest → interrupt → `Navigator` pop → prime backtrack | after popups, the mode layer and vim. Questions editor, locks and sheets take Esc themselves |
| `CHAT_INTERRUPT_TURN` (other bindings) | page: `Interrupt` | `can_interrupt`; wins over page shortcuts on the same key |
| `DEBUG_KEY` | page: `DebugMenu` (PageRoute) | |
| `GLOBAL_OPEN_TRANSCRIPT` (Ctrl+T), `GLOBAL_FIND_TRANSCRIPT` (F3), `GLOBAL_FOCUS_ACTIVITY` (F4), `GLOBAL_SELECT_TRANSCRIPT` (leader [), `GLOBAL_TOGGLE_RAW_OUTPUT`, `GLOBAL_OPEN_WARNINGS` (F2) | page actions on `reader_mode` / find / open | |
| `CYCLE_COLLABORATION_MODE` (Shift+Tab), `CHAT_NEXT/PREVIOUS_PERMISSION_MODE`, `CHAT_DECREASE/INCREASE_REASONING_EFFORT` | page actions → core intents | |
| `CHAT_TOGGLE_VOICE`, `VOICE_TOGGLE_VOICE_MUTE` | page actions | mute `enabled` while a voice control owns it |
| `GLOBAL_TOGGLE_SIDE_CONVERSATION` (+ C0 byte), feature actions (`features::actions()`) | page actions → `Intent::Feature` | |
| `GLOBAL_CHANGE_HOST` (leader b), `CHAT_OPEN_PRESETS` (leader p) | page sequences | change_host `enabled` while the backend control shows; presets when no sheet |
| `DISMISS` / prefix again with a held leader | rtwk `Shortcuts` (`UnmatchedKeys`) | the sequence lets go |
| `RETRY_WRITER`, `FORK_WRITER`, `QUIT_READ_ONLY` | ReadOnlyNotice `KeyBindings` (focused) | read-only thread; nothing while forking |
| `PROVIDER_CONTINUE` (c), `PROVIDER_NEW` (n), Esc (others) | ProviderLock `KeyBindings` (focused) | provider error |
| questions editor keys (`LIST_*`, its table) | QuestionsEditor (focused) | editor open |
| startup confirm: Enter confirms / Esc cancels | Composer submit / page Esc ladder | session starting |
| `GLOBAL_FOCUS_*`, `SIDEBAR_UP/DOWN`, `HIDE_PANE`, `TOGGLE_PANE_ZOOM`, `CLOSE_SIDEBAR_TAB`, `MOVE_DIVIDER_*`, `MIN/MAX/EQUALIZE_PANE_WIDTHS`, `RESIZE_PANES` | Dock `Shortcuts`/`Actions` (above both pages) | workspace on; one layer, so a pane's page does not re-check `claims_key` |
| side tab list keys, resize-mode keys | SideTabs / resize `FocusNode` | focused |
| footer hint clicks (queue, warnings, close overlay) | indicator `GestureDetector` → same intents | mouse |

## 4. Behaviour table (oracle → target node)
| oracle group (codex-rs/tui) | target node |
|---|---|
| `chatwidget/rendering.rs`, `bottom_pane/mod.rs` layout, `composer_gap.rs` | SessionPage Column, BottomPane (always one blank row of inset: plan §7), ComposerGap |
| `chatwidget/interaction.rs` key routing, `activation_key_guard` | no node: tree order (§3); the activation guard goes into DraftKeys |
| `chat_composer*.rs`, `textarea.rs`, `paste_burst.rs`, `chat_composer_history`, `vim_search.rs`, `external_editor.rs` | Composer |
| `command_popup`, `file_search_popup`, `skill_popup`, `mentions_v2`, `slash_commands` | Composer `Autocomplete` + MentionOptions |
| `footer.rs`, `footer_hint.rs`, `status_line*.rs`, `unified_exec_footer`, `warnings` badge, `chatwidget/status_surfaces.rs` | Footer indicators (AdaptiveRow), FooterSlot |
| `status_indicator_widget`, `hook_status`, `effort_status_line`, `effort_ignition`, `chatwidget/reconnect.rs` | StatusRow, EffortScope |
| `pending_input_preview`, `pending_thread_approvals` | PendingInput, PendingThreads |
| `actionable_banner`, `chatwidget/backend_banners.rs`, `usage_notice`, `rate_limits`, `luna_reserve_*` | Banners, ComposerGap notice, ReserveSelector |
| `chatwidget/questions.rs`, `bottom_pane/questions.rs`, `async_questions` | QuestionsEditor in ComposerSlot |
| `approval_overlay`, `request_user_input`, `list_selection_view`, `view_stack` | presenter / feature sheets (`show_dialog`), not the page |
| `chatwidget/read_only.rs`, `session_lock`, `chatwidget/provider_error.rs` | ReadOnlyNotice, ProviderLock in ComposerSlot |
| `shortcut_overlay`, `shortcut_hud` (chord guide), `chatwidget/quick_dials.rs` | ShortcutOverlay, ChordGuide, PresetsMenu (BottomOverlay) |
| `interrupts.rs`, `input_queue`, `input_submission`, `input_restore`, `startup_submission`, `startup_draft*` | page actions (Interrupt, QueueDraft, Submit), Composer edges, `ComposerDraft.confirmed`; core queue |
| `reasoning_shortcuts`, `permission_shortcuts`, `collaboration_modes` | page actions |
| `pager_overlay/transcript.rs` (Ctrl+T) | Transcript detailed policy (`reader_mode.detailed`), same list |
| `pager_overlay.rs` static (`/diff`) | `StaticPager` PageRoute (outside the page) |
| `app_backtrack` (Esc Esc, `prompt_navigation`, `browsing`) | `reader_mode` machine + BrowseKeys + Esc action |
| `transcript_view/follow_control`, `footer`, `composer_gap` | ComposerGap follow control, Footer reader hint |
| `transcript_view/select_mode*` | SelectKeys + caret decoration of SelectionArea |
| `transcript_view/copy_mode`, `markdown_copy` | CopyKeys + copy intent |
| `transcript_view/search*` | FindController + FindBar + FindKeys |
| `transcript_view/disclosure`, `activity` | ActivityKeys + `disclosed` |
| `transcript_view/selection`, `input` (mouse, right-click copy, links) | SelectionArea (`on_copy`, `on_press`) + RangeKeys |
| `transcript_view/prompt_header`, `turn_details`, `turn_tip`, `thread_transcript`, `history_cell` | PinnedPromptHeader, cells (item builder; outside this design) |
| `terminal_title.rs` | WindowTitle |
| `empty_state_animation` | Blossom |
| `voice_strip`, `chatwidget/realtime*` | VoiceStrip, voice actions |
| `pets` | AmbientPet |
| `chatwidget/safety_recourse` | SafetySlot |
| `cloud_switch_wait` | ComposerSlot restriction + Footer indicator |
| `sidebar_tab_strip`, `sidebar_chooser`, `workspace_*`, `chatwidget/side.rs` | Dock, SideTabs, Chooser |
| small heights (`ui_snapshots_small_heights_*`) | TooSmall |

## 5. Slices (each one node, written from scratch, its old code deleted whole; dependency order)
Paths are relative to `codex-rs/tui-rtwk/src/pages/session/` (`session/` = its `session/` subdirectory).
| # | node | owns | deleted whole | input branch (one line) |
|---|---|---|---|---|
| 1 | **Footer** | indicators, FooterSlot, flash | `footer/hints.rs`, `footer/lead.rs`, Footer props in `slot.rs` | `rn-footer`: fits (AdaptiveRow of self-selecting indicators) |
| 2 | **StatusArea** (StatusRow, QuestionSummary, NoticeLine, PendingInput, PendingThreads, BackendControl, Banners + BannerController) | hook reveal, banner cursor and dismiss | `hook_reveal.rs` (into StatusRow), BannerGate `keys`/`quick_menu`, `BannerBlocked`, `ControlChord` | none |
| 3 | **Composer** (ComposerBox, DraftKeys, leader/editor chords in `Shortcuts`, ChordGuide from `active_keys`) | the draft's keys, `confirmed`, edges of the draft | `session/chord_guide.rs`, `ComposerDraft.chord`, `session/startup_confirm.rs` (into the draft), the draft half of `input.rs` | `rn-composer`: fits (undo on the controller) |
| 4 | **Transcript** (ListView + SelectionArea, reader_mode policy, header, blossom) | list, policy, `disclosed`, named ThreadUi fields | `transcript_pane.rs` (Pane::build ~1200 lines), `transcript/sheet.rs` (debug-only, no caller), `PresentationBookmarks`, `Finder.held` | `rn-transcript-list`: fits (one list element, one subscription) |
| 5 | **ModeKeys** (Select, Copy, Find, Activity, Browse, Range layers) | each mode's keys and footer hint | the reader half of `input.rs`, `transcript/copy.rs` mode part, `mouse_range`, `live/browse.rs` dispatch | `rn-selection`: select-on-buffer fits; its `keymap::meaning` tables are the layers' tables; copy/mouse-range shape: redo |
| 6 | **ComposerSlot** (ForkWait, ReadOnlyNotice, ProviderLock, QuestionsEditor, ComposerBox) | forking, questions controller | `session/slot.rs`, `session/lock.rs`, `session/questions.rs` state, `session/cloud_wait.rs` slot part | `rn-app-keys`: neutral (questions-editor table reusable) |
| 7 | **BottomOverlay** (ShortcutOverlay, PresetsMenu) | `bottom_overlay` | `session/presets.rs` key part, `shortcuts` flag | none |
| 8 | **SessionPage** (page Shortcuts/Actions, Esc ladder action, Column, TooSmall, WindowTitle, listeners) | page intents | `session_page.rs`, `session/{frame,overlay,input,msg,bottom,escape,leave,send,reader,edges,title}.rs`, `keys.rs`, `key_actions/` | `rn-session-keys`: redo (`FieldKeys` keeps the ordered chain in a widget) |
| 9 | **Dock** (SplitView, SideTabs, Chooser, workspace Shortcuts) | DockState | `side_pane.rs` hand key routing (`single`, `chords`, `claims_key`), `side_tabs.rs` | `rn-side-pane`: fits as input (one Shown, awaited close); the key half is redone here |

Slices 1–7 are leaves and can go in parallel (3 before 5: the modes mount above the composer).
Slice 8 only composes, slice 9 composes pages. Each slice ends with its oracle shard green and
the files above deleted (`git rm`).

## 6. rtwk gaps claimed so far
| claim | does the tree need it | existing rtwk mechanism |
|---|---|---|
| keyboard caret for selectables | yes (select mode) | `SelectionDecoration::caret` + `SelectionAreaController::select_between` + `ListController::selection_point`. The open rows stay: display-row metrics (G-new-sel-display-rows), line reveal (G-new-sel-reveal). No new row |
| `ListController::item_extent` / `visible_range` | no | `ListView::item_extent` exists (fixed rows only, not the transcript). Pinned header: `ViewportCx` (landed). F4: `ensure_index_visible`. A select-mode page: `ScrollPosition::viewport_dimension`. G-new-usage-2 belongs to the Chats report |
| `PageStorage` | no | controllers held above the page in `ThreadUi` (Flutter's other way); rtwk has none and none is needed |
| prepend anchor (older pages above) | no if the list is always `reverse(true)`: older items join at the far end and the offset from the newest holds. Today it is reverse unless read-only/header (`transcript_pane.rs:1454`), which is why `Follow.shifting` exists | `ListView::reverse` + `source_anchor`; rewrap stays G-new-reader-reflow-anchor |
| slash popup position (G68) | yes (MentionOptions, slash table) | app code by Flutter's own measure (`RawAutocomplete.optionsViewBuilder`): a `Column` slot above the field built from Row/Grid; not rtwk |

## 7. For the person to decide
1. Modes as `EditingKeys` layers while the composer keeps focus (§0.2; the oracle's composer keeps
   its caret), rather than moving focus into the transcript.
2. `bottom_overlay` and `questions` as `ThreadUi` controllers (per thread) rather than SessionPage `State`.
3. `forking` in the ReadOnlyNotice's `State`, not a core op record (core stays unchanged).
4. Editor chords and leader chords in one `Shortcuts` layer. Today editor chords time out
   (1 s) and the leader never does. If one prefix carries both, slice 3 checks the oracle and
   opens a gap row if rtwk's one `sequence_timeout` per layer cannot keep both.

## 8. Decisions of the person (2026-11-30) — override §2/§7 where they differ
1. Transcript modes = existing `EditingKeys` layers + Focus + composition; the composer keeps focus and caret. The central mode routing is deleted; no new dispatcher (no `ModeDispatcher` in place of `input.rs`). Check precedence of Esc, global shortcuts, text input, mode combinations and key repeat.
2. `ThreadUi` gets only state that must survive unmount or a thread switch by requirement: unfinished answers to the model's questions — yes (questions controller); draft, scroll, selection where restore is needed — already there. Shortcut overlay and presets menu: local `State` by default (move to `ThreadUi` only if the oracle restores them after a thread switch). A shared visual slot is not a shared owner. `ThreadUi` must not become a new ChatState.
3. "Forking conversation…" display = `ReadOnlyNotice` `State`; the operation, its correlation and guard against a second start stay in existing core. No second source of truth; check unmount and thread switch during a fork (the notice must re-derive from core, not lose the operation).
4. `transcript/sheet.rs` deleted only after unreachability is confirmed, including debug routes, test fixtures and cfg paths.
5. `reverse` ListView in every case if existing rtwk keeps position; then delete `Follow.shifting`/`settled` whole, after checking: prepend of older items, streaming append, a cell's height change, read-only threads, session header, thread switch, position during find and selection, terminal resize.
6. rtwk and ADR-003 unchanged.
7. After parity, replaced infrastructure is deleted whole, never left parallel to the native one.
