//! The rows the transcript's modes put above the composer: Find's query and status, browsing's
//! hint, the follow gap. Each a widget listening to its controller; spellings via `footer_fit`.

use std::rc::Rc;

use rtwk::editing::TextField;
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::layout::{
    Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisSize, Padding, Row, SizedBox,
};
use rtwk::provider::{read, select};
use rtwk::style::Style;
use rtwk::text::{Text, segmenter_of};
use rtwk::{AnyWidget, Cx, LayoutBuilder, StatelessWidget, impl_widget};

use codex_tui_core::threads::{HistoryState, ThreadModel};

use super::find::{Phase, Progress};
use super::modes::TranscriptModes;
use crate::app::theme::Tokens;
use crate::oracle_strings::transcript as words;

/// The query's key labels as the oracle writes them in its hints.
const PREVIOUS: &str = "⌃p";
const NEXT: &str = "⌃n";
/// The most characters the query holds.
const QUERY_CHARS: usize = 4096;

/// What the status row says: in full and compact, by where the search is.
fn status(
    phase: Phase,
    progress: Progress,
    typed: bool,
    shown: bool,
    history: HistoryState,
) -> (String, String) {
    let retry = words::SEARCH_FOOTER_RETRY.replace("{previous}", PREVIOUS);
    let accept = words::SEARCH_FOOTER_ENTER_ACCEPT_OLDER_NEWER
        .replace("{previous}", PREVIOUS)
        .replace("{next}", NEXT);
    let reading = phase == Phase::Reading;
    let say = |full: &str, compact: &str| (full.to_owned(), compact.to_owned());
    match progress {
        Progress::Idle | Progress::Found if reading => say(
            words::SEARCH_FOOTER_CTRL_P_OLDER_CTRL_N_NEWER,
            words::SEARCH_FOOTER_CTRL_P_OLDER,
        ),
        Progress::Idle if typed => say(&accept, words::SEARCH_FOOTER_ENTER_ACCEPT),
        Progress::Idle => say(
            words::SEARCH_FOOTER_TYPE_TO_FIND,
            words::SEARCH_FOOTER_TYPE_TO_FIND,
        ),
        Progress::Awaiting if history == HistoryState::Failed => (
            words::SEARCH_FOOTER_HISTORY_UNAVAILABLE.replace("{retry_hint}", &retry),
            retry,
        ),
        Progress::Awaiting => say(words::SEARCH_FOOTER_SEARCHING_EARLIER_HISTORY, "Loading…"),
        Progress::Found => say(&accept, words::SEARCH_FOOTER_ENTER_ACCEPT),
        Progress::Exhausted if reading && shown => say(
            words::SEARCH_FOOTER_NO_MORE_MATCHES_CTRL_P_OLDER,
            words::SEARCH_FOOTER_CTRL_P_OLDER,
        ),
        Progress::Exhausted if shown => (
            words::SEARCH_FOOTER_NO_MORE_MATCHES.replace("{next_hint}", &accept),
            words::SEARCH_FOOTER_ENTER_ACCEPT.to_owned(),
        ),
        Progress::Exhausted => say(
            words::SEARCH_FOOTER_NO_MATCHES,
            words::SEARCH_FOOTER_NO_MATCHES,
        ),
    }
}

/// The spellings of the status row, the fullest first; each fits or the next is tried.
fn spellings(phase: Phase, (full, compact): (String, String), limited: bool) -> Vec<String> {
    let limit = if limited {
        words::SEARCH_FOOTER_QUERY_LIMITED_TO_4_KIB
    } else {
        ""
    };
    if phase == Phase::Reading {
        return vec![
            words::SEARCH_FOOTER_FIND_ESC_LATEST.replace("{status}", &full),
            words::SEARCH_FOOTER_FIND_ESC_LATEST_2.replace("{compact}", &compact),
            words::SEARCH_FOOTER_ESC_LATEST.to_owned(),
        ];
    }
    vec![
        words::SEARCH_FOOTER_FULL_TRANSCRIPT_ESC_CANCEL
            .replace("{status}", &full)
            .replace("{limit}", limit),
        words::SEARCH_FOOTER_ESC_CANCEL
            .replace("{status}", &full)
            .replace("{limit}", limit),
        words::SEARCH_FOOTER_ESC_CANCEL_2.replace("{compact}", &compact),
        words::SEARCH_FOOTER_ESC.replace("{compact}", &compact),
        words::SEARCH_FOOTER_ESC_CANCEL_3.to_owned(),
    ]
}

/// Find's two rows (query field, status); reading a match, the status alone. The field is the
/// query's own `TextField` and takes the focus when it appears.
#[derive(Clone, PartialEq)]
pub struct FindFooter;

impl_widget!(stateless eq FindFooter);

impl StatelessWidget for FindFooter {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let find = read::<TranscriptModes, _>(cx).find.clone();
        let history = select::<ThreadModel, HistoryState, _>(cx, ThreadModel::history_state);
        let dim: Style = Tokens::of(cx).dim();
        let changes: [Rc<dyn Listenable>; 4] = [
            find.phase.clone(),
            find.progress.clone(),
            find.current.clone(),
            Rc::new(find.query.listenable()),
        ];
        let any = <dyn Listenable>::merge(changes.map(Some));
        ListenableBuilder::new(Rc::new(any), move |_, _| {
            let phase = find.phase.value();
            if phase == Phase::Closed {
                return SizedBox::shrink().into();
            }
            let query = find.query.text();
            let said = status(
                phase,
                find.progress.value(),
                !query.is_empty(),
                find.current.value().is_some(),
                history,
            );
            let limited = query.len() >= QUERY_CHARS;
            let variants = spellings(phase, said, limited);
            let style = dim.clone();
            // the first spelling that fits, two cells in; none: an empty row
            let row = LayoutBuilder::new(move |cx, constraints| {
                let seg = segmenter_of(cx);
                let fits = |text: &&String| seg.width(text) as i32 + 2 <= constraints.max_width;
                match variants.iter().find(fits) {
                    Some(text) => Padding::new(
                        EdgeInsets::only(2, 0, 0, 0),
                        Text::line(text.clone()).style(style.clone()),
                    )
                    .into(),
                    None => SizedBox::new(None, Some(1), None).into(),
                }
            });
            let mut rows = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch);
            if phase == Phase::Editing {
                let field = TextField::new()
                    .controller(find.query.clone())
                    .focus_node(find.field.clone())
                    .style(Style::new())
                    .focused_style(Style::new())
                    .max_length(QUERY_CHARS)
                    .key_hints(false)
                    .autofocus(true);
                let line = Row::new()
                    .child(SizedBox::new(Some(2), None, None))
                    .child(Text::line(words::SEARCH_FOOTER_FIND).style(dim.clone()))
                    .child(Expanded::new(1, field));
                rows = rows.child(SizedBox::new(None, Some(1), Some(line.into())));
            }
            rows.child(row).into()
        })
        .into()
    }
}
