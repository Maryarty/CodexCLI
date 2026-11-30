//! Find (oracle `transcript_view/search.rs`): the incremental literal search over the whole
//! transcript, its one match and the position it came from.
//!
//! The search is a controller (Flutter's `ValueNotifier<FindState>` of a `SearchDelegate`) that
//! lives in `widgets::finder`, one per thread's `ThreadUi` (`ThreadUi::find`, and `Input::Find`
//! while it is open): the page's key action begins it, the footer's field edits its query and the
//! keys of the footer step and end it, the transcript's pane reads its match (it scrolls the list
//! to it, and the selection area shows it by selecting it, REVERSED as the oracle draws a match)
//! and runs the scan the query asked for. This file is Find's door for the transcript: the names
//! it has always had (`Finder`, `Mode`, `Hit`, `Key`, `key`), the entry that reads the finder of
//! a thread's controllers, and the rows the scan reads. The words of the footer are
//! `find_footer`'s.
//!
//! What the search reads is the rows of the transcript as text (`RowTexts`, in the order they
//! are read: the oldest first), through the same `ItemTexts` model the list's selection reads
//! (`item_text`); a row whose text the cells do not model yet (`cells::text::Gap::Rows`) has
//! none, so nothing is found in it. A row's text is its `Text`s' own texts joined by a line
//! break, and nothing between the blocks of a Markdown body: the offsets of a row are a node and
//! an offset in the node's text (`item_text::mounted_parts`), and what lies between two blocks
//! is in a copy of a selection across them, which the area derives from the layout.
//!
//! Where the oracle reads one entry per frame, bounded, the scan here reads the whole transcript
//! in the frame the query changed: the rows are in memory and a literal scan of them is the
//! cost of laying out one screen.

use std::rc::Rc;

use codex_tui_core::threads::ThreadModel;

use crate::widgets::finder::search;
pub use crate::widgets::finder::{Direction, Finder, Hit, Key, Mode, QUERY_BYTES, Rows, fold, key};
use crate::widgets::thread_ui::ThreadUi;
pub(in crate::pages::session) use crate::widgets::transcript_ui::SelectedTool;
pub use crate::widgets::transcript_ui::{Flat, HeldFind as Held, RowTexts};

/// The next match of `query` (folded, as the finder holds it: `finder::fold`) from `from`, a row
/// and a byte of its text, in `direction`, never wrapping: select mode's `n` and `N` look from the
/// caret, where the finder's own step goes on from its match. The finder's scan
/// (`widgets::finder::search`) over the rows of the transcript.
pub fn repeat(
    rows: &RowTexts,
    query: &str,
    from: (usize, usize),
    direction: Direction,
) -> Option<Hit> {
    search(rows, query, from, direction)
}

impl Held {
    /// The thread as it was matched, if a live match is held.
    pub fn thread(&self) -> Option<Rc<ThreadModel>> {
        self.0.borrow().as_ref().map(|(thread, _)| thread.clone())
    }

    /// The match is in the live tail of `thread`, and the reader had moved the view `moves`
    /// times.
    pub fn set(&self, thread: Rc<ThreadModel>, moves: u64) {
        *self.0.borrow_mut() = Some((thread, moves));
    }

    /// The reader moved the view since the match was held: what they page to is the transcript as
    /// it is.
    pub fn moved(&self, moves: u64) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_some_and(|(_, held)| *held != moves)
    }

    /// Nothing is held: the next frame reads the thread as it is.
    pub fn clear(&self) {
        self.0.borrow_mut().take();
    }
}

impl SelectedTool {
    pub(in crate::pages::session) fn read(
        &self,
        live: &Rc<ThreadModel>,
        selecting: bool,
    ) -> Option<Rc<ThreadModel>> {
        use codex_tui_core::threads::{Item, ToolStatus};

        let mut selected = self.0.borrow_mut();
        if !selecting {
            selected.take();
            return None;
        }
        let transcript = live.transcript();
        // New rows at the tail do not change the selected revision. A
        // prepend or replacement changes the first item and lets paging work
        // on the new physical list.
        if selected.as_ref().is_some_and(|before| {
            before.id() != live.id()
                || before.transcript().get(0).map(|(key, _)| key)
                    != transcript.get(0).map(|(key, _)| key)
        }) {
            selected.take();
        }
        if selected.is_none()
            && transcript.get(transcript.len().saturating_sub(1))
                .is_some_and(|(_, item)| matches!(item, Item::Tool(tool) if tool.status == ToolStatus::Running))
        {
            *selected = Some(live.clone());
        }
        selected.clone()
    }
}

/// The finder of a thread's controllers (the one `begin` opens and the pane reads).
pub fn finder(ui: &ThreadUi) -> Finder {
    ui.find.clone()
}

/// The finder of a thread's controllers while it reads an accepted match: the page's keys
/// (`Ctrl+P`, `Ctrl+N`, Esc) are its while it does.
pub fn reading(ui: &ThreadUi) -> Option<Finder> {
    ui.find.reading().then(|| ui.find.clone())
}
