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
//! No god controller, no `RefCell` shared between widgets as a way to talk (a controller's
//! `Rc<Inner>` is how a `ChangeNotifier` is spelled), no `Msg` relay, no `local_sender()` in a
//! build, no `KeyData` prop bag. An answer arriving from outside (clipboard, $EDITOR, a history file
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
//!   ├ RemoteImagesBar, AttachmentThumbnails   ListenableBuilder, ListView               images.rs
//!   └ Row[ PromptPrefix (`!`/`›`), Expanded(
//!       ComposerEffects  listener: clipboard, editor text, sheet text, asks, history file  effects.rs
//!       └ EditorChords   iff not Vim Normal: Shortcuts(sequence, 1 s) → Actions           chords.rs
//!         └ EditKeys     EditingKeys: elements, kill ring, shell `!`, undo/redo, submit   edit_keys.rs
//!           └ VimKeys    iff Vim on. Normal: Shortcuts(the waiting table's keys and
//!             │          sequences) → Actions → EditingKeys(the key a waiting command takes:
//!             │          `r`/`f`'s character, an unlisted key ends an operator), over the
//!             │          field made read-only. Insert, Replace: EditingKeys            vim.rs
//!             └ PopupKeys    iff a popup is open: / ↑ ↓ ⌃p ⌃n ← → Tab Enter Esc (field's keys)           popups.rs
//!               └ HistoryKeys     EditingKeys: ↑ ↓ walk, ⌃r                              history.rs
//!                 └ RemoteImageKeys  iff there are rows: ↑ ↓ Delete                      images.rs
//!                   └ BurstKeys    iff the variant has bursts (`Layers::burst`: all three today; the
//!                     setting `disable_paste_burst` is not wired yet): EditingKeys + its
//!                     9 ms timer, armed only while the burst holds something   paste.rs
//!                     └ DraftKeys  EditingKeys → page intents (intents::raise) for what the
//!                       │          field eats or types: `?`, banner digits and Esc, `←`,
//!                       │          Shift+`←`, PageUp/Down, Ctrl+Home/End          edit_keys.rs
//!                       └ GlobalKeys   Ctrl+C clear, Vim toggle, Ctrl+V image            edit_keys.rs
//!                         └ TextArea(controller: text, focus_node, on_paste)   — keyed by a GlobalKey
//!     )]
//! ComposerFooter: ListenableBuilder(history, vim) → HistorySearchFooter | VimSearchFooter |
//!                 the page's FooterSlot                                               footer.rs
//! ```
//! The tree lists the layers outermost first; a key goes from the field outwards (the field's
//! own `EditingKeys` first, nearest first; then the field; then the `Shortcuts` above it, nearest
//! first), so the page's keys of an empty draft (`?`, a banner digit, `←`) are asked before the burst holds a first
//! char back, and each layer after it takes its own keys. The layers are stateless (rtwk: "there
//! is no state for it to keep"); a layer is mounted only while its controller says it is on, so
//! no layer checks another's state, and the field keeps its state through the layers coming and
//! going by its `GlobalKey`. The transcript's mode layers
//! are NOT in the composer: the page mounts them above it (with transcript_v2's switch).
//! Variants compose the same layers (no flags on one widget): `PlainComposer` (questions),
//! `BareComposer` (debug textarea), `StandaloneComposer` (debug alone_*)        variants.rs
//!
//! ## Which door a key takes (rtwk's order: the field's `EditingKeys`, the field, the `Shortcuts`)
//! - A key the field does NOT take goes up by itself, as in Flutter: Tab, Esc, Ctrl+D at the end
//!   of the text, Alt+<, Alt+> reach the page's `Shortcuts` and `Actions` (`chat_keys.rs`,
//!   `action_table.rs`), whose actions ask the draft (`ui.composer.text().is_empty()`). No layer
//!   here binds them.
//! - Vim Normal is the field made read-only (`Keys::area`): a plain character is no input and
//!   reaches the `Shortcuts` of `VimKeys` (sequences `g g`, `d i (`; `unmatched: Replay`); the
//!   motions and commands are `Actions` that call the controller. Insert and Replace are field
//!   input, so they stay an `EditingKeys` (what was typed, for `.`).
//! - What the field takes as text or eats as its own never reaches a `Shortcuts`: the popups'
//!   keys (↑ ↓ ← → Enter `/`, and Ctrl+P/N and Tab, which the editor's keys above would eat),
//!   the page's `?` and banner digits on an empty draft, `←` (agents), Shift+`←` (the queue),
//!   PageUp/PageDown and Ctrl+Home/End (the field moves its caret by rows and to the ends).
//!   Those are `EditingKeys`, asked first: rtwk's own `Autocomplete` takes its keys the same way
//!   (its suggestions are modal while they show). A table of popup keys in two doors would be
//!   two mechanisms for one table.
//! - The ones among them that are the PAGE's (`?`, digits, `←`, Shift+`←`, PageUp/Down,
//!   Ctrl+Home/End, the popup's `PickIntent`, the Vim toggle's note) reach it by the box's
//!   `local_sender` relay (`ComposerBox`): TEMPORARY, row G43 of rtwk-gaps.md, it goes when
//!   `KeyCx::invoke(intent)` lands (the field calls `Actions::maybe_invoke` from its context
//!   after a handler; then `tell`, the relay and `Msg` are deleted).
//! - Atoms (`[Pasted text #1]`, `[Image #2]`, mentions): the editor's keys are the draft's
//!   (`do_editor`, the `EDITOR` table) until rtwk's fields take app `CaretStops` (row G12). Then
//!   the atoms' places are computed from the text (the draft's `memo` and `busy` go) and only the
//!   kill ring, the yank and shell mode's `!` stay in `EditingKeys`.
//!
//! ## rtwk used (pin 9877)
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
