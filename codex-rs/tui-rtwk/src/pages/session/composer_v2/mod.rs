//! The composer, written from scratch beside the old `composer/` and `widgets/composer_draft*`
//! (person 2026-11-30: "рядом допустимо только во время работы"). The page switches to it in one
//! edit; the old modules are deleted whole in the same hand-in. Inventory of the old code:
//! side notes `composer-inventory.md` (agy, 2026-11-30). Nobody opens or copies the old module:
//! the spec is the oracle's tests (tests/oracle/composer_*, chat_composer*, textarea*, vim*,
//! slash*, history*, paste*) and the domain in `codex_tui_core::kit::{vim, history, paste,
//! paste_burst, mentions, fuzzy}` and `core::screens::composer::*` (ADR-013: domain stays there).
//!
//! ## Controllers (Flutter: one controller per concern, a `ChangeNotifier` each)
//! Kept per thread in `ThreadUi` as one [`ComposerControllers`] (a draft survives a thread switch);
//! `PlainComposer` (question sheets) makes only `text`, `draft` and `burst` in its own State.
//! ```text
//! text      TextEditingController (rtwk)  text, selection, undo/redo (word-grouped)      [rtwk]
//! draft     DraftController     atomic elements (pastes, images, mentions) + kill ring + shell
//!                               `!` + startup confirmed; listens to `text`              draft.rs
//! history   HistoryController   Up/Down walk + Ctrl+R search (core kit::history); its query is
//!                               a TextEditingController                               history.rs
//! vim       VimController       core kit::vim state; own UndoHistory until G-new-undo-group;
//!                               `/` `?` query                                            vim.rs
//! slash     SlashController     items, query, SelectionController<usize>              popups.rs
//! mentions  MentionController   core kit::mentions session, SelectionController       popups.rs
//! remote    RemoteImages        attached URLs, selected one                           images.rs
//! burst     PasteBurst          core kit::paste_burst + its 9 ms timer (in its Scope)  paste.rs
//! clipboard ClipboardImage      250 ms debounce, the pending read                      paste.rs
//! ```
//! No god controller, no `Rc<RefCell<Inner>>`, no `Msg` relay, no `local_sender()` in a build,
//! no `KeyData` prop bag. An answer arriving from outside (clipboard, $EDITOR, a history file
//! lookup, a popover's text) is taken by [`effects::ComposerEffects`] (a listener widget), never
//! by a build.
//!
//! ## Tree
//! ```text
//! ComposerBox (Column min)                                                        box_.rs
//! ├ MentionOptions / SlashOptions   ListenableBuilder(controller) — the app's options view
//! │                                 ABOVE the field (G68 is app code, person 2026-11-30)  popups.rs
//! ├ VoiceStrip
//! └ Sparkle → BoxWidget(prompt surface) → ChatComposer
//!   ├ RemoteImagesBar, AttachmentThumbnails   ListenableBuilder                        images.rs
//!   └ Row[ PromptPrefix (`!`/`›`), Expanded(
//!       EditorChords   Shortcuts(sequence, 1 s) → Actions                              chords.rs
//!       └ EditKeys     EditingKeys: elements, kill ring, shell `!`, undo/redo,
//!         │            Ctrl+C clear, Ctrl+V image                                     edit_keys.rs
//!         └ VimKeys (iff vim on)          EditingKeys per vim mode                      vim.rs
//!           └ BurstKeys (iff burst)       EditingKeys + its timer (StatefulWidget)      paste.rs
//!             └ PopupKeys (iff a popup)   EditingKeys: / ↑ ↓ ⌃p ⌃n ← → Tab Enter Esc    popups.rs
//!               └ HistoryKeys             EditingKeys: ↑ ↓ walk, ⌃r                    history.rs
//!                 └ DraftKeys             EditingKeys → page intents (intents::raise):
//!                   │                     Scroll, Banner, EditQueued, Quit, Shortcuts, Agents
//!                   │                                                                 edit_keys.rs
//!                   └ TextArea(controller: text, focus_node, on_paste, on_submitted)
//!     )]
//! ComposerFooter: ListenableBuilder(history, vim) → HistorySearchFooter | VimSearchFooter |
//!                 the page's FooterSlot                                               footer.rs
//! ```
//! The layers are stateless (rtwk: "there is no state for it to keep"); a layer exists only while
//! its controller says it is on, so no layer checks another's state. The transcript's mode layers
//! are NOT in the composer: the page mounts them above it (with transcript_v2's switch).
//! Variants compose the same layers (no flags on one widget): `PlainComposer` (questions),
//! `BareComposer` (debug textarea), `StandaloneComposer` (debug alone_*)        variants.rs
//!
//! ## rtwk used (pin 4388)
//! TextEditingController, TextArea, FocusNode, EditingKeys (nearest first, outwards), Shortcuts
//! with key sequences + Actions/CallbackAction(enabled) (a disabled action passes the intent up),
//! FocusManagerKeys::active_keys (ChordGuide), SelectionController, ListenableBuilder, Timer.
//! Gaps already filed, kept as the oracle's behaviour by app code: G68 (options view above the
//! field — app code by decision), G-new-undo-group (vim's own UndoHistory), G65 (TextArea wrap).
#![allow(dead_code, unused_variables)] // design gate: bodies come with the fill; removed then

pub mod box_;
pub mod chords;
pub mod controllers;
pub mod draft;
pub mod edit_keys;
pub mod effects;
pub mod footer;
pub mod history;
pub mod images;
pub mod paste;
pub mod popups;
pub mod variants;
pub mod vim;

pub use controllers::ComposerControllers;
