//! The transcript of a thread: rows of its cells in a lazy list, selected, found and copied
//! through one `SelectionArea`, with the reader's modes as controllers.
//!
//! ## Tree (model B, person 2026-11-30)
//! ```text
//! PlanScope(detailed) — Provider<Rc<Plan>>, above the transcript AND the composer's mode
//! │                      layers and the page's actions: ONE plan for list, F4, Find, Copy  plan.rs
//! Transcript (StatelessWidget, ui)                                                   view.rs
//! ├ fullscreen: Stack
//! │ ├ Selectable(modes) → SelectionArea(controller: modes.area)               selection.rs
//! │ │ └ SingleChildScrollView(controller: follow's ScrollController — stick_to_end is its)
//! │ │   └ ListView::builder(plan.rows.len() + 1, RowView).lazy_window()
//! │ │       .region_text(|i, width, out| text of row i, multi-line, as it is NOW)
//! │ │       the item past the rows is of no height (`G-new-list-tall-last`)
//! │ │     └ RowView → the cells/ widget; its Text/Markdown select natively       rows.rs
//! │ │       folds → ExpansionTile(controller follows modes.open, one way)      fold_tile.rs
//! │ └ PromptHeader: listens to the list's visible_items_listenable()          prompt_header.rs
//! └ inline: Static(rows that are final) + live rows; scrollback and selection are the terminal's inline.rs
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
//! - The mouse's selection is rtwk's `SelectionArea` configured by [`selection::Selectable`]
//!   (the highlight, copy on release or PRIMARY, a click on a link, a clicked point that holds
//!   Enter); a copy it asks carries the reading surface's epoch (`modes.epoch()`), and one asked
//!   on a surface the reader has left (a press, a scroll, a covered page) does nothing to the
//!   page when the host confirms it.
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

pub mod activity;
pub mod browsing;
pub mod calls;
pub mod copy;
pub mod copy_feedback;
pub mod find;
pub mod fold_tile;
pub mod follow;
pub mod footers;
pub mod history;
pub mod inline;
pub mod markdown_copy;
pub mod markdown_text;
pub mod modes;
pub mod pager;
pub mod plan;
pub mod prompt_header;
pub mod rows;
pub mod select;
pub mod selection;
pub mod slot;
pub mod strings;
pub mod view;

pub use modes::{Mode, TranscriptModes};
pub use slot::{ID, KIND, NAME, Screen, debug_entries, open_empty};
pub use view::Transcript;
