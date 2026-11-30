//! The transcript, written from scratch beside the old `transcript/` (person 2026-11-30:
//! "рядом допустимо только во время работы"): the page switches to it in one edit and the old
//! module is deleted whole before the run is handed in.
//!
//! ## Tree (model B, person 2026-11-30)
//! ```text
//! PlanScope(detailed) — Provider<Rc<Plan>>, above the transcript AND the composer's mode
//! │                      layers and the page's actions: ONE plan for list, F4, Find, Copy  plan.rs
//! Transcript (StatelessWidget, ui)                                                   view.rs
//! ├ fullscreen: Stack
//! │ ├ SelectionArea(controller: modes.area)
//! │ │ └ SingleChildScrollView(controller: follow's ScrollController — stick_to_end is its)
//! │ │   └ ListView::builder(plan.rows.len(), RowView).lazy_window()
//! │ │       .region_text(|i, width, out| text of row i, multi-line, as it is NOW)
//! │ │     └ RowView → the cells/ widget; its Text/Markdown select natively       rows.rs
//! │ │       folds → ExpansionTile(controller follows modes.open, one way)      fold_tile.rs
//! │ └ PromptHeader: listens to the list's visible_items_listenable()          prompt_header.rs
//! └ inline: Static(settled rows) + live rows; scrollback and selection are the terminal's
//! ```
//! Rows are in the plan's order, oldest first (no `reverse`, no index mapping).
//!
//! ## State and its owner
//! - Thread data: `ThreadModel` via `select` (no copies). The plan: `Provider<Rc<Plan>>`.
//! - Scroll: the thread's controller in `ThreadUi.follow` (survives a thread switch).
//! - Item addressing (jump/ensure N, visible range, (item, byte) ⇄ point, older rows joining):
//!   the thread's `ListController` (`ThreadUi.follow.list()`, apart from the scroll view's `follow.scroll()`), given to the list from its first
//!   build; the modes' `Doc`s and the header hold it, nothing wraps it.
//! - Modes and the `SelectionAreaController`: [`TranscriptModes`], made by the SessionPage State,
//!   given down by `Provider`. A mode's state is in `ValueNotifier`s (no `RefCell`).
//! - Marks: all go through `modes.area` — a Find match is `select_between`, select mode's caret
//!   and mark are `set_decorations` (rtwk's keyboard caret does not fit select mode: gap row
//!   `G-new-sel-visual-caret`; no widget of ours draws one), copy's target is `reversed(..)` around its cell.
//! - What is open: `modes.open` (the truth); a tile's controller follows it, a tap writes it.
//! - Keys of a mode: a table from the keymap (`crate::keymap`) to the page's intents, raised by
//!   the composer's mode layer (`intents::raise`); a mode's controller has methods, not a `key()`
//!   dispatcher. F4 walks folds by FOCUS: each fold/disclosure tile has a `FocusNode`; F4
//!   requests focus; ↑/↓ move focus (an unbuilt target: `list.jump_to_index` first, then focus).
//!
//! ## rtwk used (pin 9877)
//! ListView::lazy_window/region_text, SingleChildScrollView, ScrollController (stick_to_end),
//! SelectionArea + SelectionAreaController (select_between, start/end, set_decorations, caret
//! decorations), ExpansionTile/ExpansionController, FocusNode, BoxWidget + DefaultTextStyle
//! (copy's fill), parse_markdown (copy's blocks — the same blocks the cell draws), Static.
#![allow(dead_code, unused_variables)] // design gate: bodies come with the fill; removed then

pub mod activity;
pub mod calls;
pub mod copy;
pub mod find;
pub mod fold_tile;
pub mod footers;
pub mod modes;
pub mod plan;
pub mod prompt_header;
pub mod rows;
pub mod select;
pub mod view;

pub use modes::{Mode, TranscriptModes};
pub use view::Transcript;
