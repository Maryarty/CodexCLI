//! The pinned prompt over the list: the prompt of the turn whose rows are at the top, shown while
//! its own row is scrolled out (oracle `transcript_view/prompt_header.rs`). It is presentation
//! only: the list's text, Find and copy never see it. A plain primary press on it jumps to the
//! prompt's row and ends what the press interrupts (a held range, Find, copy mode, the F4 walk).
//!
//! # What is missing: the first row in the window
//!
//! Everything here is a function of one number, the first plan row the list shows, and rtwk gives
//! no public way to read it (`rtwk-4388-facts.md` §1): `ListController` has `item_of` and
//! `selection_point` (text points, not positions), `jump_to_index` and `ensure_index_visible`
//! (commands), `ScrollController::offset` (rows, not items); `RenderList::item_place` knows, but
//! only a `WidgetTree` reaches it (`ListView::list_object`), and no widget or handler is given
//! one. [`first_row`] is that one seam and answers `None` until rtwk has it, so the header is
//! never drawn yet. The minimal example, the wanted call marked:
//!
//! ```ignore
//! let list = ListController::new();
//! let view = ListView::builder(100, |i| Text::new(format!("row {i}")).into())
//!     .controller(list.clone());
//! // mount `view` in a 5-row tester, then `list.jump_to_index(40)` and pump a frame
//! let first: Option<usize> = list.first_visible_index(); // wanted: no such method
//! assert_eq!(first, Some(40));
//! ```

use std::rc::Rc;

use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::{BoxWidget, EdgeInsets, Padding, SizedBox};
use rtwk::provider::{read, select};
use rtwk::scroll::ListController;
use rtwk::style::{Attrs, Span};
use rtwk::text::{Text, TextOverflow};
use rtwk::{AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::threads::{Item, ThreadModel, voice_transcript::Role};

use super::modes::TranscriptModes;
use super::plan::{Plan, Row};
use crate::app::theme::Tokens;
use crate::oracle_strings::transcript::PROMPT_HEADER_ATTACHMENTS;
use crate::pages::session::strings as chat_strings;
use crate::widgets::thread_ui::ThreadUi;

/// Narrower than this the header is left out, and shorter than `MIN_HEIGHT` (oracle `enough_room`).
const MIN_WIDTH: i32 = 16;
const MIN_HEIGHT: i32 = 4;
/// What a pasted prompt is cut to before it is read (the oracle bounds the work).
const READ: usize = 512;

/// A prompt to pin: its one-line text, whether it was spoken, and its row in the plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinned {
    pub text: String,
    pub spoken: bool,
    pub row: usize,
}

/// The prompt to pin over `rows[first]`: the nearest prompt at or before it, none when `first` is
/// a prompt itself (it gives its own context) or when only the session heading is before it
/// (the compact transcript stops at it, as the oracle stops at the cleared screen's header).
pub fn pinned(t: &ThreadModel, rows: &[Row], first: usize, detailed: bool) -> Option<Pinned> {
    if prompt_of(t, rows.get(first)?).is_some() {
        return None;
    }
    let (row, (text, spoken)) = rows[..first]
        .iter()
        .enumerate()
        .rev()
        .take_while(|(_, row)| detailed || !matches!(row, Row::Header))
        .find_map(|(i, row)| Some((i, prompt_of(t, row)?)))?;
    let text = text
        .chars()
        .take(READ)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let text = if text.is_empty() {
        PROMPT_HEADER_ATTACHMENTS.to_owned()
    } else {
        text
    };
    Some(Pinned { text, spoken, row })
}

/// The text of a row that is a prompt with something to show, and whether it was spoken.
fn prompt_of(t: &ThreadModel, row: &Row) -> Option<(String, bool)> {
    let Row::Cell { at, .. } = row else {
        return None;
    };
    let first = at.first()?;
    let (_, item) = t
        .transcript()
        .get(first.index)
        .filter(|(k, _)| **k == first.key)?;
    match item {
        Item::User(prompt) => {
            let text = prompt.shown().text.into_owned();
            (!text.trim().is_empty() || !prompt.images.is_empty()).then_some((text, false))
        }
        Item::VoiceTranscript {
            role: Role::User,
            text,
        } => (!text.trim().is_empty()).then(|| (text.clone(), true)),
        _ => None,
    }
}

/// The first plan row (counted from the oldest) the list shows. The one thing rtwk does not tell:
/// see the module doc.
fn first_row(_list: &ListController, _rows: usize) -> Option<usize> {
    None
}

#[derive(Clone)]
pub struct PromptHeader {
    pub plan: Rc<Plan>,
    pub ui: Rc<ThreadUi>,
    /// The detailed transcript (Ctrl+T): the search for a prompt does not stop at the heading.
    pub detailed: bool,
}

impl PartialEq for PromptHeader {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.plan, &other.plan)
            && Rc::ptr_eq(&self.ui, &other.ui)
            && self.detailed == other.detailed
    }
}

pub struct PromptHeaderState;

impl StatefulWidget for PromptHeader {
    type State = PromptHeaderState;

    fn create_state(&self) -> PromptHeaderState {
        PromptHeaderState
    }
}

impl_widget!(stateful eq PromptHeader);

impl State for PromptHeaderState {
    type Widget = PromptHeader;
    type Msg = ();

    fn update(&mut self, _: (), _: &PromptHeader, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &PromptHeader, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let list = w.ui.follow.scroll();
        let rows = w.plan.rows.len();
        let Some(top) = first_row(&list, rows) else {
            return SizedBox::shrink().into();
        };
        let (plan, detailed) = (w.plan.clone(), w.detailed);
        let Some(pin) = select::<ThreadModel, Option<Pinned>, _>(cx, move |t| {
            pinned(t, &plan.rows, top, detailed)
        }) else {
            return SizedBox::shrink().into();
        };
        let tokens = Tokens::of(cx);
        let surface = tokens.prompt_surface(cx, true);
        let mark_style = if pin.spoken {
            tokens.error().attrs(Attrs::BOLD)
        } else {
            tokens.bold().attrs(Attrs::DIM)
        };
        let mark = chat_strings::of(cx).prompt;
        let line = Text::rich(vec![
            Span::styled(mark.to_owned(), mark_style),
            Span::new(pin.text.clone()),
        ])
        .max_lines(Some(1))
        .overflow(TextOverflow::Ellipsis);
        let (modes, row) = (read::<TranscriptModes, _>(cx), pin.row);
        // a plain primary press only: it ends the range, Find, copy mode and the F4 walk, then
        // goes to the prompt (the list is reversed: item 0 is the newest row)
        let jump: Handler<PointerEvent> = cx.callback(move |_, e: PointerEvent| {
            if e.button == 0 && e.modifiers.is_empty() {
                modes.area.clear();
                modes.activity.leave();
                modes.leave();
                list.jump_to_index(rows - 1 - row);
            }
        });
        LayoutBuilder::new(move |_, room| {
            if room.max_width < MIN_WIDTH || room.max_height < MIN_HEIGHT {
                return SizedBox::shrink().into();
            }
            let line = Padding::new(EdgeInsets::only(0, 0, 1, 0), line.clone());
            GestureDetector::new()
                .on_tap(jump.clone())
                .child(BoxWidget::new().style(surface.clone()).child(line))
                .into()
        })
        .into()
    }
}
