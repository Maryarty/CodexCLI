//! `Transcript`: SelectionArea over a reverse ListView of the thread's rows, the pinned prompt
//! over it. Reads the thread with `select`; the modes from `Provider<TranscriptModes>`.

use std::rc::Rc;

use rtwk::gestures::SelectionArea;
use rtwk::layout::{Stack, StackFit};
use rtwk::provider::{Provider, read, select};
use rtwk::scroll::{ItemText, ListView};
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::threads::ThreadModel;

use super::modes::TranscriptModes;
use super::prompt_header::PromptHeader;
use super::rows::{self, RowView};
use crate::pages::session::blossom;
use crate::widgets::thread_ui::ThreadUi;

#[derive(Clone)]
pub struct Transcript {
    pub ui: Rc<ThreadUi>,
    /// The startup draft in inline mode: the list fits its rows.
    pub inline_draft: bool,
    /// The welcome blossom may show over an empty chat.
    pub blossom: bool,
}

impl PartialEq for Transcript {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.inline_draft == other.inline_draft
            && self.blossom == other.blossom
    }
}

impl_widget!(stateless eq Transcript);

impl StatelessWidget for Transcript {
    /// Stack[ SelectionArea(modes.area) → ListView::builder(reverse, ui.follow's list,
    /// item_text = rows::text_of, builder = RowView), PromptHeader, the blossom ]. The rows are
    /// planned again when the thread's layout changes, not on a streamed delta: each row selects
    /// its own items.
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let modes = read::<TranscriptModes, _>(cx);
        let fold = Provider::<TuiSettings>::maybe_of(cx, true)
            .is_some_and(|_| select::<TuiSettings, bool, _>(cx, |s| s.collapse_turn_details));
        // plan again when the layout changes
        let _layout = select::<ThreadModel, (u64, u64), _>(cx, |t| {
            (
                t.transcript().reset_revision(),
                t.transcript().layout_revision(),
            )
        });
        let thread = read::<ThreadModel, _>(cx);
        let rows = Rc::new(rows::plan(thread.transcript(), fold));
        let count = rows.len();
        // item 0 is the newest row, at the bottom
        let newest_first = move |i: usize| count - 1 - i;
        let (built, open) = (rows.clone(), modes.open.clone());
        let (known, texts, startup) = (rows.clone(), rows, thread.clone());
        let list = ListView::builder(count, move |i| {
            let row = built[newest_first(i)].clone();
            let key = row.key();
            AnyWidget::from(RowView {
                row,
                open: open.clone(),
            })
            .with_key(key)
        })
        .reverse(true)
        .shrink_wrap(self.inline_draft)
        .controller(self.ui.follow.scroll())
        .find_item_index_callback(move |key| {
            known
                .iter()
                .position(|row| row.key() == *key)
                .map(newest_first)
        })
        .item_text(move |i, sink| {
            let text = rows::text_of(thread.transcript(), &texts[newest_first(i)]);
            sink.give(ItemText::new(&text))
        });
        let area = SelectionArea::new(list).controller(modes.area.clone());
        let mut stack = Stack::new()
            .fit(StackFit::Passthrough)
            .child(area)
            .child(PromptHeader);
        if self.blossom && blossom::startup_only(startup.transcript()) {
            stack = stack.child(blossom::welcome());
        }
        stack.into()
    }
}
