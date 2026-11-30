//! The transcript, written from scratch beside the old `transcript/` (person 2026-11-30:
//! "рядом допустимо только во время работы"): the page switches to it in one edit and the old
//! module is deleted whole before the run is handed in. This file is the design gate: the widget
//! tree, who owns which state, and the signatures. Bodies are filled after the orchestrator's "да".
//!
//! ## Tree (Flutter shape)
//! ```text
//! Transcript (StatefulWidget, ui)                                     view.rs
//! └ Stack
//!   ├ SelectionArea(controller: modes.area, on_copy, copy_transform)
//!   │ └ ListView::builder(reverse, controller: ui.follow list,
//!   │       item_text: rows' plain text, decorations_of: modes' marks)
//!   │     └ per row: RowView → the cells/ widget of the row          rows.rs
//!   │                folds → ExpansionTile + ExpansionController
//!   └ PromptHeader (the pinned prompt over the list)                  prompt_header.rs
//! ```
//! ## State and its owner
//! - Thread data: `ThreadModel` via `select` (no copies).
//! - Scroll position: the thread's `ListController` in `ThreadUi.follow` (survives a thread switch,
//!   tree §8.2).
//! - Modes (find, select, copy, activity) and the `SelectionAreaController`: [`TranscriptModes`],
//!   created by the SessionPage State and given down with `Provider` — the composer's mode
//!   layers (a sibling of the transcript) and the page's actions read the same controllers. They do
//!   not survive a thread switch (the page is keyed by the thread's controllers), so not ThreadUi.
//! - Exactly one mode at a time: `TranscriptModes::mode` (a `ValueNotifier<Mode>`).
//! - Fold open/closed: one `ExpansionController` per fold, kept by `rows::Folds` in `TranscriptModes`
//!   (F4 walks them).
//!
//! ## Files and budgets (each over ~300 lines must say why here)
//! - view.rs ~250, rows.rs ~200, find.rs ~150, select.rs ~200, copy.rs ~200, activity.rs ~120,
//!   prompt_header.rs ~120, footers.rs ~200. Total ~1.5k. Cell painting stays in cells/.
//! - Core (domain, with core tests): the Markdown copy serializer (selection → balanced Markdown).
//!   The fold plan goes to core only if it is thread data (grouping of turn items) — it is: core.
//!
//! ## rtwk used (pin 4388, see side notes rtwk-4388-facts.md)
//! ListView::builder/item_text/decorations_of/selection_of, ListController::{jump_to_index,
//! ensure_index_visible, selection_point, item_of}, SelectionArea + SelectionAreaController
//! (select_between, set_decorations, caret decorations, on_copy, copy_transform),
//! ExpansionTile/ExpansionController, Static/Commit for inline scrollback.
//! Missing (gap rows only with a 5-step minimal example): public visible index range of a ListView
//! (PromptHeader, activity), keyboard caret in SelectionArea (built here from select_between +
//! caret decorations), per-block selectable text / source span of MarkdownView.
#![allow(dead_code, unused_variables)] // design gate: bodies come with the fill; removed then

pub mod activity;
pub mod copy;
pub mod find;
pub mod footers;
pub mod modes;
pub mod prompt_header;
pub mod rows;
pub mod select;
pub mod view;

pub use modes::{Mode, TranscriptModes};
pub use view::Transcript;
