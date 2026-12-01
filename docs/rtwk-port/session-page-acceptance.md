# Session Page — Acceptance Report (snapshot at `f6fc5463e`)

> **Snapshot notice (`refresh after merge`):** All source references, line counts, and test counts in this report are measured directly on commit `f6fc5463e` (rtwk pin `2066fcb03`, after `c55df7191` switched `SessionPage` to the rtwk-native transcript and composer nodes and deleted the old nodes whole). **Refresh after merge** of Batch B (`sp-r2-composer`, `sp-r2-transcript`, `s10-transcript-native-mermaid`, `sp-status`, `sp-dock`) and Batch C0/C1 (`sp-repin2`, `sp-c-keys`, `sp-c-lists`).

Baseline commits referenced for **Before**:
- `ad69689d3` — pre-redesign base of `docs/rtwk-port/session-page-tree.md` (with `Chat`/`ChatState`, `session/*.rs`, `keys.rs`, `key_actions/`, `transcript_pane.rs`, `Finder::held`, `ThreadUi::held`).
- `4bad4a586` — head of `codex/sp-composer` before `sp-page` deleted `ChatState` and its child modules.
- `9d7dabd6d` — commit immediately before `c55df7191` switched `SessionPage` to the new transcript and composer nodes and deleted the old `composer/` and `transcript/` implementations whole.

---

## 0. Actual Widget Tree and State Owners (`f6fc5463e`)

Paths below are relative to `codex-rs/tui-rtwk/src/pages/session/` unless prefixed with `src/`.

```text
Navigator home                                              mod.rs::home
└ Dock? (workspace_enabled && transcript_owned)             side_pane.rs (Dock / DockState)
  │ SplitView[ parent SessionPage | FocusScope(SideTabs, child SessionPage | Chooser | DocumentTab) ]
  └ SessionPage (StatefulWidget, keyed by Rc::as_ptr(ui))   session_page.rs (SessionPageScope)
    └ Provider<BannerGate> → Provider<OverlayController> →  banners.rs, thread_ui.rs
      Provider<Modes> → Provider<TranscriptModes>           thread_ui.rs, transcript/modes.rs
      └ Stack (Passthrough)
        ├ Listener (model one-shot Edge directives)         src/widgets/directives.rs
        └ Actions (page intents via When<T, F>)             action_table.rs, page_actions.rs, intents.rs
          └ PlanScope (Provider<Rc<Plan>>)                  transcript_slot.rs, transcript/plan.rs
            └ ModeActions (Find/Select/Copy/F4 verbs)       reading.rs
              └ Shortcuts(hints) → Shortcuts(page_keys) →   chat_keys.rs
                Shortcuts(overriding_keys) → Leader layer   leader.rs (sequence_timeout(None))
                └ Stack → AmbientPet → Stack                bottom_pane.rs, bottom_pane/page.rs
                  ├ page_room → ChatColumn                  composer/images.rs, bottom_pane/page.rs
                  │ ├ Transcript stack (Activity → Transcript) transcript_slot.rs, transcript/view.rs
                  │ │ ├ Inline (Static + live)              transcript/inline.rs
                  │ │ └ Fullscreen: Selectable(SelectionArea) → transcript/selection.rs
                  │ │   SingleChildScrollView → ListView(lazy_window, region_text) → RowView → cells/*
                  │ │   + PromptHeader (visible_items_listenable) + Blossom
                  │ └ Bottom (IgnorePointer on patch/plan)  bottom_pane/page.rs
                  │   └ BottomPane (Effort::over + PageTitle) bottom_pane.rs, footer/effort.rs, window_title.rs
                  │     └ Content (ReserveSelector | passive | safety::slot → Body)
                  │       ├ BottomOverlay(Presets), StatusRow, QuestionNotice, NoticeLine, EditWatch,
                  │       │ BottomOverlay(Shortcuts), BackendControl, PendingThreadsBanner, Banners, ComposerGap
                  │       ├ ComposerSlot (ForkWait | ProviderLock | ReadOnlyNotice | QuestionsEditor | ComposerBox)
                  │       │ └ ComposerBox: MentionOptions/SlashOptions, VoiceStrip, Sparkle → Aura → ChatComposer
                  │       │   └ RemoteImagesBar, AttachmentThumbnails, Row[Prompt, Keys → TextArea]
                  │       └ BottomLine → StatusRows → StandFooter → ComposerFooter → FooterSlot
                  ├ ChordReveal (active_keys chord guide)   composer/chord_guide.rs
                  └ TooSmall (LayoutBuilder blank < 4 rows) bottom_pane/page.rs
```

### State Ownership Summary (`f6fc5463e`)

| Owner | What it owns | Files |
|---|---|---|
| **Core (`codex-tui-core`, ADR-003)** | Thread turns, transcript items, running state, queue, rejected steers, read-only, provider error, fork pending, banners, rate limits, voice control, async questions, settings | `codex-rs/tui-rtwk/core/src/` |
| **`ThreadUi` (per-thread, `ThreadUiMap`)** | `composer: ComposerControllers` (`text`, `draft`, `history`, `vim`, `slash`, `mentions`, `remote`, `burst`, `clipboard`, `node`, `field`), `follow: Follow` (`ScrollController`, `ListController`, `unseen`, `moved`, `beginning`, `held`), `modes: Modes` (`Backtrack`, `detailed`, parked positions), `reader: TranscriptModes` (`mode`, `area`, `find`, `select`, `copy`, `activity`, `open`, `point`, `epoch`), `sparkle`, `first_prompt`, `refusal`, `questions: QuestionsHold`, `copy_wish`, `presented` | `thread_ui.rs`, `composer/controllers.rs`, `transcript/modes.rs`, `src/widgets/transcript_ui.rs` |
| **`SessionPageScope` (page `State`)** | `banner: BannerGate`, `overlay: OverlayController`, `edges: Option<Handler<Edge>>`, `presentation_focused` | `session_page.rs` |
| **Leaf `State`s** | `StatusRowState` (`hook_reveal::Reveal`), `RowsState` (`tail`, `scroll_key`, `batches`, `laid`, `send`), `ModeActionsState` (query/wish/mark/laid listeners), `ModeKeysState` (G43 relay), `ComposerSlotState` (submit/text wiring, offline), `KeysState` (submit bridge), `Effort` / `Timed` / `WindowTitle` clocks | `bottom_pane.rs`, `transcript/view.rs`, `reading.rs`, `composer_slot.rs`, `composer/box_.rs`, `footer/effort.rs`, `footer/flash.rs`, `window_title.rs` |
| **`DockState` (workspace `State`)** | Split width/fractions, tabs focus, chooser, zoom, hidden, resize mode, pending close dialog, open documents | `side_pane.rs` |

---

## 1. The 10 Acceptance Items

### Item 1 — `ChatState` and its child modules

- **Before (`ad69689d3`, `4bad4a586`):**
  - `src/pages/session/session_page.rs` defined `Chat` / `ChatState` and `ChatMsg` (30+ variants) as a central hub sharing mutable cells across 18 child modules under `src/pages/session/session/` (`bottom.rs`, `chord_guide.rs`, `cloud_wait.rs`, `edges.rs`, `escape.rs`, `frame.rs`, `input.rs`, `leave.rs`, `lock.rs`, `msg.rs`, `overlay.rs`, `presets.rs`, `questions.rs`, `reader.rs`, `send.rs`, `slot.rs`, `startup_confirm.rs`, `title.rs` — 3,657 lines at `ad69689d3`, 2,590 lines at `4bad4a586`).
- **After (`f6fc5463e`):**
  - `src/pages/session/session_page.rs` (204 lines) defines `SessionPage` / `SessionPageScope`, which holds only `banner: BannerGate`, `overlay: OverlayController`, `ui: Rc<ThreadUi>`, `presentation_focused`, and `edges: Option<Handler<Edge>>`, and composes leaf widgets (`bottom_pane.rs`, `bottom_pane/page.rs`, `transcript_slot.rs`, `composer_slot.rs`, `reading.rs`, `leader.rs`, `chat_keys.rs`, `action_table.rs`, `page_actions.rs`).
  - `git grep '\bChatState\b'` returns **0 hits** across the entire repository.
- **Infrastructure deleted:**
  - Deleted whole: `Chat`, `ChatState`, `ChatMsg`, `Shown`, `Frame`, `BannerBlocked`, `ControlChord`, and the entire `src/pages/session/session/` directory (all 18 files).
- **What remains & why (Codex semantics / leaves still owed):**
  - `SessionPageScope` still routes `Edge::*` directives for both the page and composer (`session_page.rs:105-122`) so draft edges survive composer unmount under notices (`ComposerSlot`).
  - `BannerGate` (`banners.rs`) and `hook_reveal::Reveal` (`hook_reveal.rs`) still live in `SessionPageScope`/`StatusRowState` with build-time mutations; **`sp-status`** (Batch B) cleans them up.

---

### Item 2 — Central key dispatcher removed

- **Before (`ad69689d3`, `4bad4a586`):**
  - `src/pages/session/session/input.rs` ran an imperative ordered chain of `if`s for composer, transcript modes, overlays, banners, and page keys; `src/pages/session/keys.rs` and 14 files in `src/pages/session/key_actions/*.rs` (386 lines) dispatched key actions through `ChatState`.
- **After (`f6fc5463e`):**
  - Page keys and leader chords are native rtwk `Shortcuts` + `Actions` (`leader.rs`, `chat_keys.rs`, `action_table.rs`, `page_actions.rs`, `intents.rs`), with one intent type per action and `When<T, F>` / `.enabled(..)` predicates.
  - Esc runs as a single `EscapeIntent` action (`page_actions.rs:113-199`) implementing the oracle Esc ladder after popups, mode layers, vim, questions editor, and locks have handled Esc themselves.
  - Transcript modes are mounted conditionally as `EditingKeys` layers in `reading.rs` (`ModeKeys`, `ModeActions`) and composer layers in `composer/box_.rs` (`Keys::stack`: `TypingNote`, `ModeKeys`, `RestrictedKeys`, `GlobalKeys`, `DraftKeys`, `PasteTab`, `PopupKeys`, `BurstKeys`, `RemoteImageKeys`, `HistoryKeys`, `VimKeys`, `EditKeys`, `EditorChords`).
  - Locks/notices own their keys via their own focused `Focus::bind` (`composer_slot/notices.rs`).
- **Infrastructure deleted:**
  - Deleted whole: `session/input.rs`, `session/escape.rs`, `session/leave.rs`, `session/presets.rs`, `session/lock.rs`, `keys.rs`, and all 14 files in `key_actions/`.
- **What remains & why (Codex semantics / leaves still owed):**
  - `side_pane.rs:331-355` still exports `claims_key`, `single`, and `chords` (and `chat_keys.rs:231` filters against `side_pane::claims_key`) — **`sp-dock`** (Batch B) replaces this with workspace `Shortcuts`/`Actions`.
  - Temporary `G43` `local_sender` intent relays remain in `reading.rs:654-680` (`ModeKeysState`), `composer/box_.rs:831` (`ComposerBox`), `composer/alone.rs:174` (`Alone`), and `composer/footer.rs:191` (`HistorySearchRow`) — **`sp-r2-composer`** and **`sp-r2-transcript`** (Batch B) migrate these to `KeyCx::invoke` on pin `2066fcb03`.
  - `PaneActivationGuard` (`src/keymap/press.rs`, referenced in `side_pane.rs`, `reading.rs`, `composer/edit_keys.rs`) works around `G-new-key-repeats` — **`sp-c-keys`** (Batch C1) deletes it once `sp-repin2` lands `include_repeats(false)`.

---

### Item 3 — Hand sync of derived state removed

- **Before (`ad69689d3`, `4bad4a586`):**
  - `ChatState::sync_draft` manually mirrored controller state into `ChatState` cells (`draft_empty`, `draft_shell`, `draft_vim`, `search_rev`), copied controllers into `Rc<RefCell<..>>` fields, mirrored `keymap` in `Rc<RefCell<Rc<Keymap>>>`, and wrote `control: Rc<Cell<bool>>` (`ControlChord`) and `banner_blocked` during `build()`.
- **After (`f6fc5463e`):**
  - `git grep '\bsync_draft\b'` returns **0 hits**. Leaves listen directly to controllers (`ui.composer.text`, `ui.composer.draft`, `ui.composer.history`, `ui.modes`, `ui.follow`, `ui.questions`, `OverlayController`) via `ListenableBuilder` and `merged([...])` (`bottom_pane.rs`, `composer_slot.rs`, `footer/slot.rs`, `transcript_slot.rs`).
  - `ChangeHostIntent` computes `host_control(cx)` via `select` in `action_table.rs:213-226` instead of writing a `ControlChord` cell.
- **Infrastructure deleted:**
  - `ChatState::sync_draft`, `draft_empty`/`draft_shell`/`draft_vim`/`search_rev` mirrors, `ControlChord`, `BannerBlocked`, `session/frame.rs`, and `session/startup_confirm.rs` (moved to `DraftController`).
- **What remains & why (Codex semantics / leaves still owed):**
  - `banners.rs:234,327,357` still mutates `BannerGate.keys: Rc<Cell<BannerKeys>>` inside `BackendBannersState::build` / `LayoutBuilder` — **`sp-status`** (Batch B) removes this build-time write.
  - `hook_reveal.rs:38-70` still mutates `RefCell` maps/timers inside `StatusRowState::build` — **`sp-status`** (Batch B) moves timer management out of `build`.
  - `side_pane.rs:197` still keeps `shown_doc: Cell<Option<u64>>` written during `build` — **`sp-dock`** (Batch B) deletes it.

---

### Item 4 — `ThreadUi::held` / `Finder::held` and type-keyed registries removed

- **Before (`ad69689d3`):**
  - `src/widgets/finder.rs:248` (`Finder::held<T>`) and `src/widgets/thread_ui.rs:49` (`ThreadUi::held<T>`) stored arbitrary per-thread state (`Select`, `Copy`, `Activity`, `Disclosed`, `PresentationBookmarks`, `FirstPrompt`, `DismissedRefusal`, `VoiceKeys`, `Marks`, `InlineHistory`, `Asking`, `ComposerNode`) inside `TypeId`-keyed registries.
- **After (`f6fc5463e`):**
  - `git grep -E '\.held\s*<|fn held<'` returns **0 hits**.
  - `src/pages/session/thread_ui.rs:29-50` defines explicit, typed fields on `ThreadUi`: `composer`, `follow`, `modes`, `reader: TranscriptModes`, `sparkle`, `first_prompt`, `refusal`, `questions`, `copy_wish`, `presented`.
  - `src/pages/session/transcript/modes.rs:68-84` defines explicit fields on `TranscriptModes`: `mode`, `area`, `find`, `select`, `copy`, `activity`, `open`, `point`, `epoch`.
- **Infrastructure deleted:**
  - `src/widgets/finder.rs`, `src/widgets/thread_ui.rs`, `PresentationBookmarks`, `VoiceKeys`, `Marks`, `HeldFind`, `SelectedTool`, `SelectedRevision`, and all `TypeId` maps.
- **What remains & why (Codex semantics / leaves still owed):**
  - Three small per-thread typed slots (`FirstPrompt`, `DismissedRefusal`, `QuestionsHold`) still reside in `src/widgets/transcript_ui.rs` (94 lines); **`sp-status`** (Batch B) cleans up `DismissedRefusal` and `widgets/transcript_ui.rs`.

---

### Item 5 — `TextArea` / `TextEditingController` / `SelectionArea` / `ListView` used without app duplicates

- **Before (`ad69689d3`, `9d7dabd6d`):**
  - Old `transcript_pane.rs` (~1,200 lines) and old `transcript/` (`activity_focus.rs`, `item_text.rs`, `row_text.rs`, `select/keyboard.rs`, `turn_details.rs`, `transcript_activity.rs`) maintained parallel item/row projection and manual scroll/selection machinery; old `composer/` (`editing.rs`, `burst.rs`, `search.rs`, `mentions.rs`, `suggest.rs`, `box_widget.rs`, `draft_keys.rs`) wrapped editing state in a monolithic `ComposerDraft` + prop bag.
- **After (`f6fc5463e`):**
  - **Composer (`composer/box_.rs`, `composer/controllers.rs`):** One rtwk `TextArea` + `TextEditingController` (keyed by `GlobalKey`) with modular per-concern controllers (`DraftController`, `HistoryController`, `VimController`, `SlashController`, `MentionController`, `RemoteImages`, `PasteBurst`, `ClipboardImage`) and stateless `EditingKeys` / `Shortcuts` layers.
  - **Transcript (`transcript/view.rs`, `transcript/selection.rs`, `transcript/fold_tile.rs`, `transcript/inline.rs`):** One rtwk `SelectionArea` + `SelectionAreaController`, one `SingleChildScrollView` (`Follow::scroll()`) over one `ListView::builder().lazy_window().controller(follow.list()).region_text(...)`, folds via `ExpansionTile`, inline history via `Static`.
- **Infrastructure deleted (`c55df7191` & `0573f6392`):**
  - Deleted whole: `transcript_pane.rs`, `transcript/sheet.rs`, `transcript/{activity_focus,find_footer,inline_history,item_text,mode_keys,row_text,turn_details}.rs`, `transcript/select/keyboard.rs`, `transcript_activity.rs`, `composer/{box_widget,burst,draft_keys,editing,mentions,plain,search,slash_options,suggest}.rs`, `popovers/mention.rs`, and all `*_v2/` staging modules.
- **What remains & why (Codex semantics / open rtwk gaps / leaves still owed):**
  - `composer/draft/mod.rs` still intercepts editor keys for atomic placeholders (`[Pasted text #1]`, `[Image #2]`, mentions) under **`G12`** — **`sp-r2-composer`** (Batch B) migrates atoms to rtwk `caret_stops`.
  - `composer/vim.rs` keeps core `UndoHistory` for Vim transactions under **`G-new-undo-group`** (open in rtwk); Vim `j`/`k` move logical lines under **`G65`**.
  - `transcript/select.rs` walks a `TextBuffer` over `region_text` and renders the select caret via `SelectionAreaController::set_decorations` under **`G-new-sel-visual-caret`** (`keyboard(false)`) — **`sp-r2-transcript`** (Batch B) refines `SelectionArea` caret handling.
  - `transcript/markdown_text.rs` projects `parse_markdown` blocks for offscreen Find/Select/Copy under **`G-new-markdown-text`** (open in rtwk).
  - `transcript/view.rs` keeps the 0-height `"end"` sentinel (`G-new-list-tall-last`) and `batches` remount / `Msg::Laid` / `Msg::Grown` workarounds (`G-new-list-batch-follow`, `G-new-list-remount-unbind`) — **`sp-c-lists`** (Batch C1) removes/re-verifies these after **`sp-repin2`** (`822cd6679`).

---

### Item 6 — No app use of `RenderList` / `ListParentData` / render tree

- **Before (`ad69689d3`, `9d7dabd6d`):**
  - `src/pages/session/transcript/prompt_header.rs:196,261` walked the render tree via `cx.request_viewport` to find the first visible prompt; `src/pages/session/transcript/selection.rs` walked the render tree for click hit-testing.
- **After (`f6fc5463e`):**
  - `git grep -E 'RenderList|ListParentData'` returns **0 hits** across `codex-rs/tui-rtwk/src/`.
  - `src/pages/session/transcript/prompt_header.rs` (201 lines) now listens purely to `ListController::visible_items_listenable()` with **0 render-tree calls**.
- **Infrastructure deleted:**
  - Render-tree inspection in `transcript/prompt_header.rs` (deleted in `c55df7191`).
- **What remains & why:**
  - **One remaining temporary render-tree call** in the entire crate: `src/pages/session/transcript/selection.rs:380-405` (`hold_clicked_point` uses `cx.request_viewport`, `RenderExcludeSelection`, and `selectable_range_in`), explicitly marked `TEMPORARY (G-new-press-blank)` because `SelectionArea::on_press` fires on blank cells beside lines with no text-hit flag. Waiting on rtwk gap `G-new-press-blank` (`sp-c-lists` rechecks).

---

### Item 7 — Composer, Transcript, Footer, Questions independent

- **Before (`ad69689d3`, `4bad4a586`):**
  - `actions.rs`, `composer/queue.rs`, `external_writer.rs`, `footer/safety.rs`, `key_actions/*.rs` all took `&mut Cx<'_, ChatState>` directly, coupling leaves to the page hub.
- **After (`f6fc5463e`):**
  - **Composer (`composer/`):** Zero imports of `SessionPageScope`; standalone variants in `composer/variants.rs` (`BareComposer`, `PlainComposer`, `PlainDemo`) and `composer/alone.rs` (`Alone`, 21 debug entries in `composer/mod.rs`).
  - **Transcript (`transcript/`):** Zero imports of `SessionPageScope`; mounts standalone via `Presentation::Reader` (`mod.rs::reader`) and `transcript/slot.rs` debug entries.
  - **Footer (`footer/`):** `FooterSlot` (`footer/slot.rs`) and `AdaptiveRow` self-selecting indicators (`footer/indicators.rs`) run standalone via `footer/entries.rs` without a page hub.
  - **Questions (`composer_slot/questions.rs`, `src/sheets/approvals/questions/`):** `AsyncQuestions` is an independent sheet widget embedded in `ComposerSlot` via `on_outcome: Handler<Outcome>` and `QuestionsHold`.
- **Infrastructure deleted:**
  - `footer/compat.rs` (deleted in `68703d857`), `ChatState`-typed helper signatures across `actions.rs`, `composer/queue.rs`, `external_writer.rs`, `footer/safety.rs`.
- **What remains & why:**
  - `FooterSlot` (`footer/slot.rs:183-209`) wraps `transcript::follow::footer`, `transcript::browsing::footer`, and `transcript::footers::in_modes`; `ComposerSlot` mounts `ModeWrap` (`reading::ModeKeys`) inside `composer/box_.rs:546-554`. **`sp-r2-composer`** and **`sp-r2-transcript`** finish removing the G43 intent relays between them.

---

### Item 8 — Local subscriptions and rebuilds

- **Before (`ad69689d3`):**
  - `session/frame.rs` read the entire `ThreadModel`, `SessionSlice`, and `ScreenStates` at the top of `ChatState::build`, rebuilding the whole page and handing down large prop structs (`Shown`, `Frame`, footer props in `slot.rs`) on every delta.
- **After (`f6fc5463e`):**
  - `SessionPageScope::build` (`session_page.rs:143-188`) registers no broad `watch::<ThreadModel>` or `watch::<ScreenStates>`; `action_table.rs` uses narrow `select` tuples (`(can_interrupt, running)`, `voice_mutable`, `host_control`).
  - `Transcript` (`transcript/view.rs`) watches only `Plan` (never streaming text deltas); `Rows` keeps stable `RowView` keys so streaming deltas rebuild only the changed `RowView`.
  - `FooterSlot` (`footer/slot.rs:167-174`) selects `Targets::of` only when `ui.modes.primed()` is true (`O(0)` during streaming); `footer/indicators.rs` selects per indicator.
  - `ComposerBox` (`composer/box_.rs`) uses narrow `ListenableBuilder`s per visual piece (`PromptPrefix`, `AttachmentThumbnails`, `RemoteImagesBar`, `Keys`).
- **Infrastructure deleted:**
  - `session/frame.rs`, `Shown`, `Frame`, and top-level footer prop bags in `session/slot.rs`.
- **What remains & why (leaves still owed):**
  - Coarse `watch::<SessionSlice>` / `watch::<ThreadModel>` calls still exist in `bottom_pane.rs:324,348,403,491,492,613` (`QuestionNotice`, `BackendControl`, `ComposerGap`, `surfaces`, `AmbientPet`), `banners.rs:211,571`, and `activity.rs:231` — **`sp-status`** (Batch B) narrows StatusArea subscriptions.
  - `transcript/rows.rs:320` watches `ThreadModel` inside `Seen::of(cx)` to keep `region_text` live without rebuilding `RowView`s; **`sp-r2-transcript`** (Batch B) consolidates list rebuilds.

---

### Item 9 — No new app frameworks

- **Before (`ad69689d3`):**
  - App-specific `ChatMsg` dispatch enum (30+ variants), `KeyAction` trait registry (`key_actions/mod.rs`), `Finder::held<T>` / `ThreadUi::held<T>` dynamic containers.
- **After (`f6fc5463e`):**
  - Zero new framework crates, routers, state containers, or widget base systems. All composition uses standard `rtwk` widgets and primitives (`StatelessWidget`, `StatefulWidget`, `Provider`, `select`, `ListenableBuilder`, `ValueNotifier`, `ChangeNotifier`, `Shortcuts`, `Actions`, `CallbackAction`, `EditingKeys`, `Focus`, `FocusScope`, `ListView`, `SelectionArea`, `ExpansionTile`, `SplitView`, `LayoutBuilder`, `AnimatedBuilder`, `Stack`/`Column`/`Row`).
  - Only two small local idioms exist: `When<T, F>` (20 lines in `action_table.rs:152-171`, implementing `rtwk::focus::Action<T>` for dynamic `is_enabled`) and `leaf!` (15-line `PartialEq` boilerplate macro in `bottom_pane.rs:65-79`).
- **Infrastructure deleted:**
  - `KeyAction` trait + 14-file action registry (`key_actions/`), `ChatMsg` enum, dynamic `held<T>` registries.
- **What remains & why:**
  - Temporary G43 `local_sender` relays (4 widgets) and `PaneActivationGuard` (`src/keymap/press.rs`), both scheduled for deletion in Batch B (`sp-r2-composer`, `sp-r2-transcript`) and Batch C1 (`sp-c-keys`).

---

### Item 10 — Full functional parity (`refresh after merge`)

- **Before (`4bad4a586` / pre-`c55df7191`):**
  - Per `sp-page` handover record: `pages` had 68 red tests at the prior HEAD; `oracle` had 454 non-passing tests.
- **After (`f6fc5463e` — measured directly, refresh after merge):**
  - **`--test rules`**: **192/192 passed** (0 failed).
  - **`--test scenarios` (unit tests)**: **21/21 passed** (0 failed).
  - **`--test scenarios -E 'test(session_page)'` (pty against both `codex` oracle and `codex-rtwk`)**: **3/3 passed** (`session_page_oracle`, `session_page_oracle_is_stable`, `session_page_parity` with expected gaps documented in `HANDOVER-sp-page.md` §6).
  - **`--test pages`**: **934 passed, 33 red, 3 skipped** (967 run).
    - Red breakdown (33): `find_tool_text` (14), `find_footer::select_find` (5), `selection_keys` (5), `selection_units` (2), `find_live_kit` (2), `transcript_kit` (2), `find_kit` (1), `issue_proofs::issue_57499` (1), `ambient_pet` (1).
  - **`--profile oracle` (`tests/oracle/tools/summary.py`)**: **2,748 total — 1,939 pass, 354 n/a, 395 pending, 0 todo, 36 red, 0 stale, 24 delta** (431 non-passing vs 454 prior).
    - Red breakdown (36 across 6 shards; all other 51 shards have 0 red):
      - `transcript_view_4`: 23 red
      - `transcript_view_2`: 6 red
      - `transcript_view_1`: 3 red
      - `pager`: 2 red
      - `transcript_view_5`: 1 red
      - `pane_footer_1`: 1 red
    - Pending breakdown (395 by slice): `chat-live` 274, `dialogs-pane` 57, `ui-pane` 30, `chat-nav-pane` 21, `routes-lists` 9, `mouse` 1, `onboarding` 1, `startup-flow` 1, `startup-prompts` 1.
    - Delta breakdown (24 by slice): `chat-live` 11, `dialogs-pane` 6, `ui-pane` 4, `startup-prompts` 2, `onboarding` 1.
- **What remains & why:**
  - The 33 red `pages` tests and 35 transcript/pager red `oracle` tests cluster around Find-in-folded/hidden tool output, select+Find interaction, mouse-range arrow extension (`G-new-sel-visual-caret`), and `G-new-list-*` — owned by **`sp-r2-transcript`** (Batch B) and **`sp-c-lists`** (Batch C1).
  - The 1 `pane_footer_1` red oracle test and `ambient_pet` timing/layout issues are owned by **`sp-status`** / **`sp-r2-composer`** (Batch B).
  - The 12 grouped visible PTY differences in `tests/scenarios/session_page.jsonl` (including F4 fold visual expansion, Find scroll context, select-mode copy feedback/mark reset, sidebar chooser UI, status-line thread name, `TooSmall` height 3 threshold, and exit summary) are catalogued in `HANDOVER-sp-page.md` §6 and addressed across Batch B, C1, and host/startup follow-ups.

---

## 2. Codebase Size Metrics (`refresh after merge`)

Line counts of `.rs` files under `codex-rs/tui-rtwk/src/pages/session/` across commits:

| Area | `ad69689d3` (pre-tree) | `4bad4a586` (pre-`sp-page`) | `9d7dabd6d` (pre-switch) | `f6fc5463e` (current) |
|---|---:|---:|---:|---:|
| Root `session/*.rs` (top-level) | 20 files / 9,542 | 19 files / 7,099 | 24 files / 9,248 | 27 files / 10,960 |
| `session/` (old `ChatState` child mods) | 18 files / 3,657 | 16 files / 2,590 | deleted | deleted |
| `key_actions/` (old action registry) | 14 files / 374 | 14 files / 386 | deleted | deleted |
| `bottom_pane/` + `composer_slot/` + `page_actions/` | — | — | 3 files / 480 | 5 files / 850 |
| `composer/` (+ `composer_v2/` at `9d7dabd6d`) | 13 files / 6,419 | 18 files / 7,999 | 40 files / 15,852 | 27 files / 11,509 |
| `transcript/` (+ `transcript_v2/` at `9d7dabd6d`) | 22 files / 10,946 | 22 files / 11,830 | 36 files / 15,878 | 24 files / 8,533 |
| `footer/` | 13 files / 4,622 | 12 files / 4,495 | 12 files / 4,496 | 12 files / 4,498 |
| `cells/` | 51 files / 11,757 | 51 files / 11,757 | 51 files / 11,847 | 51 files / 12,059 |
| `popovers/` | 4 files / 1,402 | 4 files / 1,402 | 4 files / 1,402 | 3 files / 295 |
| `status/`, `live/`, `blossom/`, `backtrack/`, `side_pane/` | 16 files / 2,723 | 16 files / 2,723 | 16 files / 2,729 | 16 files / 2,734 |
| **Total `src/pages/session/`** | **177 files / 51,442** | **178 files / 50,281** | **192 files / 61,932** | **171 files / 51,438** |

Key single-file shrinkages:
- `session_page.rs`: `Chat`/`ChatState` hub + 18 `session/*.rs` child modules (3,657 lines + hub) → `session_page.rs` **204 lines** + `action_table.rs` **226 lines** + `chat_keys.rs` **272 lines** + `leader.rs` **194 lines**.
- `transcript/`: **10,946 lines** (`ad69689d3`, plus `transcript_pane.rs` at root) → **8,533 lines** (`f6fc5463e`, −2,413 lines in `transcript/` plus `transcript_pane.rs` & `transcript_activity.rs` deleted).
- `popovers/`: **1,402 lines** → **295 lines** (−1,107 lines; `mention.rs` deleted).
