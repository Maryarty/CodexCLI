# HANDOVER — Session Page (`sp-page`, snapshot at `f6fc5463e`)

Snapshot of the Session Page after switching `SessionPage` onto the rtwk-native transcript and composer nodes (`c55df7191`), repinning rtwk to `2066fcb03` (`b60cfc83f`), and finalizing proto transcript asserts (`f6fc5463e`). All source paths below exist at `f6fc5463e`. Numbers and parity status are as of `f6fc5463e` (**refresh after merge** of Batch B and C0/C1).

---

## 1. Widget Tree (file per node)

Paths under `src/pages/session/` are relative to `codex-rs/tui-rtwk/src/pages/session/`.

```text
Navigator home                                              src/pages/session/mod.rs (home)
└ Dock? (when workspace_enabled && transcript_owned)        side_pane.rs (Dock / DockState)
  │ SplitView[ parent SessionPage | FocusScope(SideTabs, child SessionPage | Chooser | DocumentTab) ]
  │   SideTabs                                              side_tabs.rs
  │   Chooser                                               side_pane/chooser.rs
  └ SessionPage (StatefulWidget, keyed by Rc::as_ptr(ui))   session_page.rs (SessionPage / SessionPageScope)
    └ Provider<BannerGate>                                  banners.rs (BannerGate)
      └ Provider<OverlayController>                         thread_ui.rs (OverlayController)
        └ Provider<Modes>                                   thread_ui.rs (Modes: detailed + backtrack)
          └ Provider<TranscriptModes>                       transcript/modes.rs (TranscriptModes)
            └ Stack (Passthrough)
              ├ Listener (Edge → page/composer edges)       src/widgets/directives.rs
              └ Actions (page intents, When<T, F>)          action_table.rs, page_actions.rs, intents.rs
                └ PlanScope (ListenableBuilder(modes) →     transcript_slot.rs, transcript/plan.rs
                  Provider<Rc<Plan>>)
                  └ ModeActions (Find/Select/Copy/F4 verbs) reading.rs
                    └ Shortcuts (hints: left, ?, reasoning) chat_keys.rs (hints)
                      └ Shortcuts (page_keys)               chat_keys.rs (fixed_keys, chat_keys)
                        └ Shortcuts (overriding_keys)       chat_keys.rs (InterruptTurn, VoiceMute)
                          └ Leader layer (sequence_timeout  leader.rs
                            None + Provider<Leader>)
                            └ Stack (Expand)
                              └ AmbientPet                  bottom_pane.rs, src/sheets/pets/ambient.rs
                                └ Stack (Expand)
                                  ├ page_room (room prov.)  composer/images.rs
                                  │ └ ChatColumn            bottom_pane/page.rs
                                  │   ├ Transcript stack    transcript_slot.rs (transcript)
                                  │   │ └ Activity layer    transcript/activity.rs
                                  │   │   └ Transcript      transcript/view.rs (§1a)
                                  │   └ Bottom              bottom_pane/page.rs (IgnorePointer on patch/plan)
                                  │     └ BottomPane        bottom_pane.rs (Effort::over + PageTitle)
                                  │       │                 footer/effort.rs, window_title.rs
                                  │       └ Content         bottom_pane.rs (ReserveSelector | passive | safety::slot)
                                  │         │               banners.rs (ReserveSelector), footer/safety.rs
                                  │         └ Body          bottom_pane.rs
                                  │           ├ BottomOverlay(Presets)   bottom_pane.rs, src/sheets/select/quick/hud.rs
                                  │           ├ StatusRow   bottom_pane.rs, hook_reveal.rs, activity.rs (StatusSlot)
                                  │           ├ QuestionNotice           bottom_pane.rs, status/questions.rs
                                  │           ├ NoticeLine  banners.rs
                                  │           ├ EditWatch   backtrack/mod.rs
                                  │           ├ BottomOverlay(Shortcuts) bottom_pane.rs, src/sheets/dialogs/
                                  │           ├ BackendControl           bottom_pane.rs
                                  │           ├ PendingThreadsBanner     src/sheets/approvals/
                                  │           ├ Banners     bottom_pane.rs, banners.rs (BackendBanners)
                                  │           ├ ComposerGap bottom_pane.rs, transcript/follow.rs, live/limits.rs
                                  │           ├ ComposerSlot             composer_slot.rs (§1b)
                                  │           └ BottomLine  bottom_pane.rs, footer/status_rows.rs, status_surfaces.rs
                                  │             └ StandFooter            composer_slot.rs
                                  │               └ ComposerFooter       composer/footer.rs
                                  │                 └ FooterSlot         footer/slot.rs, footer/indicators.rs,
                                  │                                      footer/flash.rs, transcript/footers.rs
                                  ├ ChordReveal             composer/chord_guide.rs
                                  └ TooSmall (LayoutBuilder bottom_pane/page.rs (blank below 4 rows)
                                    when != Reader)

§1a Transcript (transcript/view.rs)
├ inline (!inline_draft && !detailed): Inline (Static + live)           transcript/inline.rs
└ fullscreen Stack
  ├ Selectable → SelectionArea (controller: modes.area)                 transcript/selection.rs
  │ └ WheelPolicy → Align → NotificationListener → SingleChildScrollView transcript/view.rs
  │   └ ListView::builder(shown + 1, RowView).lazy_window().region_text transcript/view.rs, transcript/rows.rs
  │     └ RowView → cells/* (folds via ExpansionTile)                   cells/mod.rs, transcript/fold_tile.rs
  ├ Positioned PromptHeader (listens to visible_items_listenable)       transcript/prompt_header.rs
  └ Blossom (welcome over empty startup chat)                           blossom/mod.rs

§1b ComposerSlot (composer_slot.rs) — one of Stand::{Fork, Lock, ReadOnly, Questions, Composer}
├ ForkWait (dim "Forking…" Padding/Text)                                composer_slot.rs
├ ProviderLock (Focus + composer.node + lock keys)                      composer_slot/notices.rs, live/provider_error.rs
├ ReadOnlyNotice (Focus + composer.node + retry/fork/quit/esc)          composer_slot/notices.rs, external_writer.rs
├ QuestionsEditor (AsyncQuestions, keyed "questions")                   composer_slot/questions.rs, src/sheets/approvals/questions/
└ ComposerBox (Column min)                                              composer/box_.rs
  ├ MentionOptions / SlashOptions (options view above field)            composer/popups.rs, composer/popups/options.rs
  ├ VoiceStrip                                                          src/sheets/voice/strip.rs
  └ Sparkle → Aura → ChatComposer                                       footer/sparkle.rs, footer/effort.rs, composer/box_.rs
    ├ RemoteImagesBar, AttachmentThumbnails                             composer/images.rs
    └ Row[ PromptPrefix, Expanded(Keys) ]                               composer/box_.rs
      └ ComposerEffects → EditorChords? → EditKeys → VimKeys? →         composer/{effects,chords,edit_keys,vim}.rs,
        HistoryKeys? → RemoteImageKeys? → BurstKeys? → PopupKeys? →     composer/{history,images,paste,popups}.rs,
        PasteTab? → DraftKeys? → GlobalKeys? → RestrictedKeys? →        composer/{edit_keys,restricted}.rs,
        ModeKeys(At::Composer)? → owner(sparkle) → TypingNote →         reading.rs, composer_slot.rs, composer/box_.rs
        TextArea (GlobalKey composer.field, controller composer.text)
```

---

## 2. State Ownership

| State | Type / Controller | Owner | Source file |
|---|---|---|---|
| Domain facts, turns, transcript items, queue, steers, read-only, provider error, fork-pending, banners, rate limits, voice, async questions | `ThreadModel`, `SessionSlice`, `ScreenStates`, `FeatureStates`, `RequestQueue` | Core (`codex-tui-core`, ADR-003); widgets read via `select`/`read`/`watch` | `codex-rs/tui-rtwk/core/src/` |
| Composer draft, editing, history, vim, popups, remote images, burst, clipboard, field focus & `GlobalKey` | `ComposerControllers` (`text`, `draft`, `history`, `vim`, `slash`, `mentions`, `remote`, `burst`, `clipboard`, `node`, `field`) | `ThreadUi.composer` (per thread in `ThreadUiMap`, survives thread switches) | `src/pages/session/composer/controllers.rs`, `src/pages/session/thread_ui.rs` |
| Transcript scroll position, item addressing, unseen activity, held rows, beginning wait | `Follow` (`ScrollController`, `ListController`, `unseen`, `moved`, `beginning`, `held`) | `ThreadUi.follow` | `src/pages/session/thread_ui.rs` |
| Detailed transcript flag, backtrack state machine, parked positions per presentation | `Modes` (`Backtrack`, `detailed`, `origin`, `parked`, `before`, `restored`, `ChangeNotifier`) | `ThreadUi.modes` | `src/pages/session/thread_ui.rs` |
| Reader modes (Find, Select, Copy, F4 Activity, `SelectionAreaController`, open folds/cells, clicked point, copy epoch) | `TranscriptModes` (`mode`, `area`, `find`, `select`, `copy`, `activity`, `open`, `point`, `epoch`) | `ThreadUi.reader` (provided via `Provider<TranscriptModes>`) | `src/pages/session/transcript/modes.rs`, `src/pages/session/thread_ui.rs` |
| Sparkle animation state, unnamed tab first prompt, dismissed safety refusal, `/copy` wish, inline presented watermark | `SparkleController`, `FirstPrompt`, `DismissedRefusal`, `CopyWish`, `Presented` | `ThreadUi` | `src/pages/session/thread_ui.rs`, `src/widgets/transcript_ui.rs` |
| Async-questions editor open flag, saved drafts, answered flag, applied turn ends | `QuestionsHold` (`open: ValueNotifier<bool>`, `answered`, `saved`, `ended`) | `ThreadUi.questions` | `src/widgets/transcript_ui.rs`, `src/pages/session/composer_slot/questions.rs` |
| Bottom overlay (`None` / `Shortcuts` / `Presets`) | `OverlayController` (`ValueNotifier<Overlay>`) | `SessionPageScope.overlay` (provided via `Provider<OverlayController>`) | `src/pages/session/session_page.rs`, `src/pages/session/thread_ui.rs` |
| Inline banner cursor, dismissed security-setup occurrence, active banner keys | `BannerGate` (`keys: Cell<BannerKeys>`, `options`, `dismissed: ValueNotifier<u64>`) | `SessionPageScope.banner` (provided via `Provider<BannerGate>`) | `src/pages/session/banners.rs`, `src/pages/session/session_page.rs` |
| Model one-shot directive handler | `edges: Option<Handler<Edge>>` | `SessionPageScope.edges` | `src/pages/session/session_page.rs` |
| Hook 300 ms reveal timers | `hook_reveal::Reveal` | `StatusRowState` | `src/pages/session/bottom_pane.rs`, `src/pages/session/hook_reveal.rs` |
| Plan rows (`Rc<Plan>`) | `PlanScope` (derived per `ThreadModel` + `detailed` + `open`) | `PlanScope` `Provider<Rc<Plan>>` | `src/pages/session/transcript/plan.rs`, `src/pages/session/transcript_slot.rs` |
| Transcript list tail revision, scroll `GlobalKey`, batch remount counter | `RowsState` (`tail`, `scroll_key`, `batches`, `laid`, `send`) | `Rows` `State` | `src/pages/session/transcript/view.rs` |
| Mode verb listeners (Find query, copy wish, browsing mark, list layout) & G43 intent relay | `ModeActionsState`, `ModeKeysState` | `ModeActions` / `ModeKeys` `State` | `src/pages/session/reading.rs` |
| Composer submit/text wiring, offline flag, G43 relays | `ComposerSlotState`, `KeysState`, `ComposerBoxState`, `HistorySearchRowState` | Respective `State`s | `src/pages/session/composer_slot.rs`, `composer/box_.rs`, `composer/footer.rs` |
| Effort ignition animation clock, footer timed flash, window title spinner | `Effort` `State`, `Timed` `State`, `WindowTitle` `State` | Respective leaf `State`s | `footer/effort.rs`, `footer/flash.rs`, `window_title.rs` |
| Workspace split, tabs focus, chooser, zoom, hidden, resize mode, pending close dialog, open documents | `DockState` | `Dock` `State` | `src/pages/session/side_pane.rs` |
| Transition key-repeat guard (`TEMPORARY (G-new-key-repeats)`) | `PaneActivationGuard` | `UiApp` root `Provider<PaneActivationGuard>` | `src/app/mod.rs`, `src/keymap/press.rs` |

---

## 3. Leaf Slots Status

| Slot / Node | File(s) at `f6fc5463e` | Behaviour carried now | Rewritten / finished by |
|---|---|---|---|
| **Footer** | `footer/slot.rs`, `footer/indicators.rs`, `footer/flash.rs`, `footer/status_rows.rs` | `FooterSlot` + self-selecting `AdaptiveRow` indicators + timed flash; wraps reader mode footers (`transcript/footers.rs`) | Landed (`sp-footer` inReview); scrolled/mode warning badge parity tracked with transcript/footer |
| **Composer** | `composer/*.rs` (27 files) | `ComposerBox`, `ChatComposer`, `ComposerControllers`, `EditingKeys` layers, `EditorChords`, `ChordReveal`, `ComposerFooter`; keeps temporary G43 `local_sender` relays and G12 `DraftController` atoms | `sp-r2-composer` (Batch B: `KeyCx::invoke`, `caret_stops`) |
| **Transcript** | `transcript/*.rs` (24 files), `transcript_slot.rs`, `reading.rs` | `PlanScope`, `Transcript`, `Rows` (`lazy_window` + `region_text`), `Selectable`, `PromptHeader`, `Inline`, `ModeActions`, `ModeKeys`; keeps G43 relay, `G-new-press-blank` hit-test, and lazy-list remount workarounds | `sp-r2-transcript` (Batch B) + `s10-transcript-native-mermaid` (Batch B) + `sp-c-lists` (Batch C1) |
| **StatusArea** | `bottom_pane.rs`, `banners.rs`, `hook_reveal.rs`, `activity.rs`, `status/*.rs`, `status_surfaces.rs` | `StatusRow` (still mutates `Reveal` in `build`), `BackendBanners` (still writes `BannerGate.keys` in `build`/`LayoutBuilder`), `NoticeLine`, `QuestionNotice`, `BackendControl`, `ComposerGap`, `BottomLine` | `sp-status` (Batch B) |
| **ComposerSlot** | `composer_slot.rs`, `composer_slot/{notices,questions,send}.rs` | `Stand` switch (`ForkWait`, `ProviderLock`, `ReadOnlyNotice`, `QuestionsEditor`, `ComposerBox`), `StandFooter`, submit/text wiring | `sp-r2-composer` (Batch B, composer wiring) |
| **BottomOverlay** | `bottom_pane.rs` (`BottomOverlay`), `page_actions/presets.rs` | `Overlay::Shortcuts` (`shortcut_panel`) and `Overlay::Presets` (`hud::view`) driven by `OverlayController` | Wired in `sp-page`; `ShortcutOverlay` height/enhanced-key label deltas tracked under `G-new-enhanced-keys` / `sp-slot` |
| **Dock** | `side_pane.rs`, `side_pane/chooser.rs`, `side_tabs.rs`, `footer/safety.rs`, `open.rs` | `SplitView` of parent/child `SessionPage`, chooser, document tabs; still uses hand `claims_key`/`single`/`chords`, `shown_doc: Cell`, `focus_after_frame`, `PaneActivationGuard` | `sp-dock` (Batch B) + `sp-c-keys` (Batch C1) |

---

## 4. Open `rtwk` Gap Rows Still Used by Session Page

All IDs refer to `docs/rtwk-port/rtwk-gaps.md` (at rtwk pin `2066fcb03`):

| Gap ID | Where used in Session Page (`f6fc5463e`) | Current workaround / impact | Next change |
|---|---|---|---|
| **G43** | `composer/box_.rs`, `composer/alone.rs`, `composer/footer.rs`, `composer/edit_keys.rs`, `composer/popups.rs`, `reading.rs` | `local_sender` relays (`ComposerBox`, `Alone`, `HistorySearchRow`, `ModeKeysState`) because `KeyCx` lacked `invoke(intent)` | `sp-r2-composer` & `sp-r2-transcript` (Batch B — pin `2066fcb03` has `KeyCx::invoke`) |
| **G12** | `composer/draft/mod.rs`, `composer/edit_keys.rs` | `DraftController` tracks atomic pastes/images/mentions manually (`do_editor`, `memo`, `busy`) | `sp-r2-composer` (Batch B — migrate to `caret_stops`) |
| **G-new-key-repeats** | `src/keymap/press.rs`, `side_pane.rs`, `side_tabs.rs`, `side_pane/chooser.rs`, `reading.rs`, `composer/edit_keys.rs` | `PaneActivationGuard` + `InputListener::with_raw_key_repeats` suppresses held Enter/Esc across view transitions | `sp-repin2` + `sp-c-keys` (Batch C0/C1 — `include_repeats(false)`) |
| **G-new-list-tall-last** | `transcript/view.rs:458-474` | Extra 0-height `"end"` sentinel item appended to `ListView` so `stick_to_end` shows bottom of tall last cell | `sp-repin2` + `sp-c-lists` (Batch C0/C1) |
| **G-new-list-batch-follow** | `transcript/view.rs:169-244,318-347` | `RowsState` remounts `ListView` under `Key::value(batches)` + post-frame `Msg::Grown` check when rows arrive in a batch | `sp-repin2` + `sp-c-lists` (Batch C0/C1) |
| **G-new-list-remount-unbind** | `transcript/view.rs:202-213,256-259` | Extra `Msg::Laid` rebuild after remount to rebind `ListController` window | `sp-repin2` + `sp-c-lists` (Batch C0/C1) |
| **G-new-scroll-before-layout** | `transcript/view.rs` / `tests/pages/pager_nav.rs` | Page key in the same 16.7 ms frame as `Ctrl+T` is overwritten by armed `follow_end` settle | `sp-repin2` + `sp-c-lists` (Batch C0/C1) |
| **G-new-press-blank** | `transcript/selection.rs:370-409` | `hold_clicked_point` uses `cx.request_viewport` + `RenderExcludeSelection` + `selectable_range_in` to distinguish text vs blank click | Open in rtwk (`sp-c-lists` rechecks) |
| **G-new-sel-visual-caret** | `transcript/select.rs`, `transcript/mod.rs` | `SelectController` walks `TextBuffer` over `region_text` and draws caret with `set_decorations`; `keyboard(false)` leaves mouse-range arrow tests red | `sp-r2-transcript` (Batch B) / open in rtwk |
| **G-new-sel-reveal** | `transcript/find.rs`, `transcript/select.rs` | No `ensure_row_visible(index, row)` or `item_extent(index)`: Find lacks `height/3` context rows and tall-item top reveal | Open in rtwk |
| **G-new-sel-display-rows** | `transcript/select.rs` | Select mode moves by logical lines rather than wrapped display rows | Open in rtwk |
| **G-new-markdown-text** | `transcript/markdown_text.rs`, `cells/text.rs` | App walks `parse_markdown` blocks to produce offscreen selectable text for Find/Select/Copy | Open in rtwk |
| **G-new-undo-group** | `composer/vim.rs`, `composer/mod.rs` | Vim keeps separate core `UndoHistory` because `TextEditingController` lacks grouped transactions & extra-state hooks | Open in rtwk |
| **G65** | `composer/vim.rs`, `composer/box_.rs` | `TextArea` wrap/caret metrics differ from oracle textarea on full-width/wide graphemes; Vim `j`/`k` move logical lines | Open in rtwk |
| **G62** | `src/widgets/markdown/`, `cells/` | Mermaid fences not yet wired to native `MarkdownView::mermaid` | `s10-transcript-native-mermaid` (Batch B) |
| **G-new-enhanced-keys** | `bottom_pane.rs:272` (`enhanced: false`) | Widget cannot query kitty keyboard-enhancement capability; ShortcutOverlay shows `⌃j New line` instead of `⇧enter New line` | Open in rtwk |
| **G-new-reader-reflow-anchor** | `transcript/view.rs` | Resize reflow does not preserve source-byte anchor across wrapped mixed cells | Open in rtwk |
| **G73 / G74 / G63 / G64 / G48 / G49 / G-urltoken** | `cells/*.rs`, `activity.rs:878`, `banners.rs` | Markdown/text-wrap/ellipsis layout differences (quotes, tables, soft breaks, nested lists, URL tokens, `max_lines` ellipsis) | Open in rtwk |
| **G-new-sel-edge-zone / wheel-pause / focus / tap-focus** | `transcript/selection.rs` | Selection drag edge-autoscroll, wheel pause, and focus-loss tap cancellation | Open in rtwk |
| **G-new-mouse-yield / G-new-thread-input-capture / G-new-composer-wheel / G-new-suspend-prehook / G-new-pane-inset / G-new-footer-palette / G-new-transcript-tab-stops / G-new-find-room-text / G-new-doc-md-find / G-new-doc-md-links** | `composer_slot/questions.rs`, `composer/box_.rs`, `bottom_pane/page.rs`, `footer/indicators.rs`, `cells/`, `side_pane.rs` | Remaining open toolkit gaps (mouse yield in question editor, state restoration bucket, composer wheel without caret move, Ctrl+Z prehook, 1-row bottom-pane inset, light footer palette, tab stops, clipped patch text, doc find/links) | Open in rtwk |

*(Note: `G68` — options view above field — is closed as app code by person decision 2026-11-30 and implemented in `composer/popups/options.rs`.)*

---

## 5. What Batch B and C0/C1 Change Next (one line each)

### Batch B (parallel off `f6fc5463e`)
- **`sp-r2-composer`** (`codex/sp-b-composer`): replace G43 `local_sender` relays with `KeyCx::invoke` and move draft atoms (`DraftController`) onto rtwk `caret_stops`.
- **`sp-r2-transcript`** (`codex/sp-b-transcript`): unify `SelectionArea` caret handling, collapse redundant list builds, and align `FIND_OLDER`/`FIND_NEWER` strings and Find/Select/Fold behaviour.
- **`s10-transcript-native-mermaid`** (`codex/sp-b-mermaid`): enable `rtwk-rich` `mermaid` feature and wire `MarkdownView::mermaid(MermaidOptions::new())` in markdown cells.
- **`sp-status`** (`codex/sp-b-status`): eliminate build-time writes in `BannerGate.keys` and `hook_reveal::Reveal`, narrow `watch` calls in `StatusArea`, and clean up `DismissedRefusal`/`transcript_ui.rs`.
- **`sp-dock`** (`codex/sp-b-dock`): replace `side_pane.rs` hand key routing (`claims_key`/`single`/`chords`), `shown_doc: Cell`, `focus_after_frame`, and `open.rs` test hook with native workspace `Shortcuts`/focus.
- **`sp-acceptance`** (`codex/sp-b-accept`, this task): land `tests/scenarios/session_page.jsonl`, `HANDOVER-sp-page.md`, and `docs/rtwk-port/session-page-acceptance.md` (numbers refreshed after Batch B + C0/C1 merge).

### Batch C0 / C1 (after Batch B merges)
- **`sp-repin2`** (C0): repin rtwk from `2066fcb03` to `822cd6679` (lands `include_repeats(false)` and lazy-list reverse/gap/nested fixes).
- **`sp-c-keys`** (C1, parallel): migrate transition bindings onto `include_repeats(false)` and delete `PaneActivationGuard`.
- **`sp-c-lists`** (C1, parallel): migrate `Transcript` onto the `822cd6679` lazy-list fixes, remove `batches`/`end`-sentinel workarounds where closed, and re-verify open list gap rows (including `reading.rs` key-repeat).

---

## 6. PTY Scenario `session_page.jsonl` — Visible Differences (`codex` oracle vs `codex-rtwk`)

Command run (from `codex-rs/tui-rtwk`):
```sh
~/.cache/rtwk/acargo build -q -p codex-rtwk
~/.cache/rtwk/acargo nextest run --run-ignored only --status-level fail --final-status-level fail --hide-progress-bar --test scenarios -E 'test(session_page)'
```
Result at `f6fc5463e`: **`session_page_oracle` PASS, `session_page_oracle_is_stable` PASS, `session_page_parity` PASS (with expected gaps)** — 3/3 passed (`[110, 30]`, mock `long-transcript`, `-c analytics.enabled=false -c tui.disable_paste_burst=true -c tui.animations=false -c features.tui_workspace=true -c tui.collapse_turn_details=true`).

### Grouped Visible Differences (every difference observed across all 25 checkpoints)

1. **Startup banner & pre-turn status line (`startup`, `typed`)**
   - `codex-rtwk` prints a random `Tip:` line on row 5 (`Tip: Use the desktop app…` / `Tip: Press f3…`); oracle leaves row 5 blank.
   - Before the first turn, `codex-rtwk` shows `fast` in the status line (`GPT-6-Sol default fast · <ROOT>/work`) while oracle shows `GPT-6-Sol default · <ROOT>/work`.
   - At startup, oracle shows `⚠ 1 warning · f2 to view` on row 30; `codex-rtwk` shows no warning badge yet (and after the turn shows `⚠ 1 warning` vs oracle's `⚠ 2 warnings`).
2. **Composer row position while typing (`typed`)**
   - With text typed and no warning row at startup, `codex-rtwk` renders the composer and status line 1 row lower (row 28 / row 30, cursor `(21, 27)`) than oracle (row 27 / row 29, with warning on row 30, cursor `(21, 26)`).
3. **Thread name missing from status line (`streamed-answer` through `restored-size`)**
   - Oracle appends `· Mock scenario` to row 29 (`GPT-6-Sol default fast · <ROOT>/work · Mock scenario`); `codex-rtwk` omits the thread name (`GPT-6-Sol default fast · <ROOT>/work`).
4. **Warning badge omitted in scrolled / Find-reading footers (`scrolled-up`, `select-closed`, `find-reading`, `activity-closed`, `side-pane-closed`, `esc-ladder-after-overlay`, `esc-ladder-restored`, `restored-size`)**
   - When scrolled away (`enter/esc latest · ? shortcuts`) or reading Find (`Find · ctrl+p older · ctrl+n newer · esc latest`), oracle keeps `⚠ 2 warnings · f2 to view` right-aligned on row 30 (and `? shortcuts` in Find reading); `codex-rtwk` drops both.
5. **1-row transcript scroll / pinned-prompt offset (`scrolled-up`, `select-*`, `activity-*`, `side-pane-*`, `esc-ladder-*`, `restored-size`)**
   - After `PageUp`, `codex-rtwk` lands 1 row higher than oracle (showing `▸ Worked for <t> • <clock>` on row 2 and shifting bullets down by 1).
   - On `F4` (`activity-focused` / `activity-folded` / `activity-closed`), `codex-rtwk` keeps the pinned prompt `› Run all the checks.` on row 1 so `▸ Worked for` sits on row 2, whereas oracle places `▸ Worked for` on row 1.
   - In prompt browsing (`esc-ladder-browsing`), `codex-rtwk` inserts an extra blank row at row 2 shifting rows down by 1.
6. **Select mode & copy (`select-open`, `select-range`, `select-copied`, `select-closed`)**
   - Cursor: oracle hides the terminal cursor (`visible false`) during select mode and browsing; `codex-rtwk` leaves the cursor visible in the composer at `(2, 26)`.
   - Gap row 25: `codex-rtwk` keeps `↓ Back to bottom · esc` visible during select mode and browsing; oracle leaves row 25 empty (or shows copy feedback after `y`).
   - Copy (`y`): oracle copies 6 chars, clears the mark (returning footer to move hints), and shows `Copied 6 chars to host clipboard` on row 25 (persisting across subsequent checkpoints until dismissed). `codex-rtwk` leaves the mark active after `y` (footer remains `arrows/hjkl move · o swap · y/⌃c copy · enter copy & latest · esc clear · q close`) and displays no copy-feedback toast in the gap.
7. **Find scroll context (`find-query`, `find-reading`)**
   - On `F3` + `"step 12"`, oracle scrolls to put `step 12` with `height/3` context rows above it (`step 5`..`step 26`); `codex-rtwk` shows the top of the answer (`• All steps done.`, `step 0`..`step 19`) (`G-new-sel-reveal`).
8. **Fold / unfold a tool call (`activity-unfolded`)**
   - Pressing `Enter` on the focused `▸ Worked for <t> • <clock>` row flips `codex-rtwk`'s footer hint from `enter expand` to `enter collapse`, **but the fold stays visually collapsed** (`▸ Worked for` with `• All steps done.` underneath), whereas oracle expands `▾ Worked for` and lists `• Step 0` / `▸ Ran echo step 0` through `Step 7`.
9. **Side pane open (`side-pane-open`, `Ctrl+X s`)**
   - Sidebar chooser layout/copy differs: oracle draws `Open in sidebar` / `› + New side chat` / `Start from the main chat` + bottom hint `enter open · esc back …`; `codex-rtwk` draws centered `Side chats` / `▎New side chat` with no subtitle and no bottom hint.
   - Passive main pane: oracle clears placeholder and footer on the unfocused main pane and wraps the status line across rows 28–29; `codex-rtwk` keeps `› Ask Codex to do anything`, `↓ Back to bottom · esc`, and the full footer row on the unfocused main pane.
10. **Shortcut overlay (`esc-ladder-shortcuts`, `?`)**
    - `codex-rtwk` draws `Keyboard shortcuts` 1 row higher (row 12 vs oracle row 13), prints `⌃j New line` instead of `⇧enter New line` (`G-new-enhanced-keys`), and leaves `↓ Back to bottom · esc` on row 25.
11. **Too-small window (`too-small`, `resize: [110, 3]`)**
    - `codex-rtwk`'s `TooSmall` (`HIDDEN_BELOW_ROWS = 4` in `bottom_pane/page.rs`) paints a completely blank screen at height 3; oracle in fullscreen owned-transcript mode still draws `› Ask Codex to do anything` on row 2.
12. **Exit summary (`after-exit`, `/quit`)**
    - Oracle prints 4 lines on exit (`Token usage: total=82 input=41 output=41` + `To continue this session, run: codex resume <uuid>` + `Or run codex resume and select Mock scenario.`); `codex-rtwk` prints nothing on exit.
