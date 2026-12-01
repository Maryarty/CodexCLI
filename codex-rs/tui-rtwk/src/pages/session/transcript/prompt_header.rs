//! The pinned prompt over the list: the prompt of the turn whose rows are at the top, shown while
//! its own row is scrolled out (oracle `transcript_view/prompt_header.rs`). It is presentation
//! only: the list's text, Find and copy never see it. A plain primary press on it jumps to the
//! prompt's row and ends what the press interrupts (a held range, Find, copy mode, the F4 walk).
//!
//! [`PromptHeader`] listens to the list's visible items (`ListController::
//! visible_items_listenable`) and, for the first row they name, asks the thread for the prompt to
//! pin: when the range moves the header rebuilds, and not when a delta streams in. Before the
//! list is laid out the controller names no items and nothing is drawn.

use std::rc::Rc;

use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::{BoxWidget, EdgeInsets, Padding, SizedBox};
use rtwk::provider::{read, select};
use rtwk::scroll::ListController;
use rtwk::style::{Attrs, Span};
use rtwk::text::{Text, TextOverflow, segmenter_of};
use rtwk::{
    AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State, StatefulWidget, StatelessWidget,
    impl_widget,
};

use codex_tui_core::threads::{Item, ThreadModel, voice_transcript::Role};

use super::modes::{Mode, TranscriptModes};
use super::plan::{Plan, Row};
use crate::app::theme::Tokens;
use crate::oracle_strings::transcript::PROMPT_HEADER_ATTACHMENTS;
use crate::pages::session::strings as chat_strings;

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
    pinned_at(t, rows, first, 0, None, detailed)
}

/// Like [`pinned`], also pinning `rows[first]` itself when it is a prompt whose own content rows
/// have all scrolled above the viewport (leaving only its trailing turn completion separator in
/// view).
fn pinned_at(
    t: &ThreadModel,
    rows: &[Row],
    first: usize,
    first_rows_above: usize,
    viewport: Option<(usize, crate::widgets::measure::Measure)>,
    detailed: bool,
) -> Option<Pinned> {
    let first_row = rows.get(first)?;
    let search_end = if prompt_of(t, first_row).is_some() {
        let has_completion = matches!(
            first_row,
            Row::Cell { end: Some(end), .. } if t.transcript().timing_after(*end).is_some()
        );
        let scrolled_past_prompt = first_rows_above > 0
            && has_completion
            && viewport
                .and_then(|(w, seg)| super::copy::prompt_own_rows(t.transcript(), first_row, w, seg))
                .is_some_and(|own| first_rows_above >= own);
        if scrolled_past_prompt {
            first + 1
        } else {
            return None;
        }
    } else {
        first
    };
    let (row, (text, spoken)) = rows[..search_end]
        .iter()
        .enumerate()
        .rev()
        .take_while(|(_, row)| detailed || !matches!(row, Row::Header))
        .find_map(|(i, row)| Some((i, prompt_of(t, row)?)))?;
    let bounded: String = text.chars().take(READ).collect();
    let text = codex_tui_core::kit::paste::sanitize_paste(&bounded)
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

/// The pinned prompt over the list. The plan is the one the list shows (`Provider`), the range
/// the list's own.
#[derive(Clone, PartialEq)]
pub struct PromptHeader {
    /// The list's controller (the thread's `follow`): the items on screen are its.
    pub list: ListController,
    /// The detailed transcript (Ctrl+T): the search for a prompt does not stop at the heading.
    pub detailed: bool,
}

impl_widget!(stateless eq PromptHeader);

impl StatelessWidget for PromptHeader {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        let (list, detailed) = (self.list.clone(), self.detailed);
        LayoutBuilder::new(move |_, room| {
            if room.max_width < MIN_WIDTH || room.max_height < MIN_HEIGHT {
                return SizedBox::shrink().into();
            }
            let width = usize::try_from(room.max_width).unwrap_or(0);
            let list = list.clone();
            ListenableBuilder::new(
                Rc::new(list.visible_items_listenable()),
                move |_, _| match list.visible_items() {
                    Some(seen) => Pinning {
                        list: list.clone(),
                        top: seen.first,
                        rows_above: usize::try_from(seen.first_rows_above).unwrap_or(0),
                        width,
                        detailed,
                    }
                    .into(),
                    None => SizedBox::shrink().into(),
                },
            )
            .into()
        })
        .into()
    }
}

/// The header for the list whose first visible row is `top`.
#[derive(Clone, PartialEq)]
struct Pinning {
    list: ListController,
    top: usize,
    rows_above: usize,
    width: usize,
    detailed: bool,
}

impl_widget!(stateful eq Pinning);

impl StatefulWidget for Pinning {
    type State = PinState;

    fn create_state(&self) -> PinState {
        PinState
    }
}

struct PinState;

impl State for PinState {
    type Widget = Pinning;
    type Msg = ();

    fn update(&mut self, _: (), _: &Pinning, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &Pinning, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let plan = read::<Plan, _>(cx);
        let (top, rows_above, width, detailed, list) =
            (w.top, w.rows_above, w.width, w.detailed, w.list.clone());
        let viewport = (rows_above > 0 && width > 0).then(|| (width, segmenter_of(cx)));
        let Some(pin) = select::<ThreadModel, Option<Pinned>, _>(cx, move |t| {
            pinned_at(t, &plan.rows, top, rows_above, viewport, detailed)
        }) else {
            return SizedBox::shrink().into();
        };
        let tokens = Tokens::of(cx);
        let surface = tokens.prompt_surface(cx, true);
        let mark_style = if pin.spoken {
            match surface.bg {
                Some(bg) => crate::app::theme::voice::recording().bg(bg),
                None => crate::app::theme::voice::recording(),
            }
        } else {
            surface.clone().attrs(Attrs::BOLD | Attrs::DIM)
        };
        let mark = chat_strings::of(cx).prompt;
        let line = Text::rich(vec![
            Span::styled(mark.to_owned(), mark_style),
            Span::styled(pin.text.clone(), surface.clone()),
        ])
        .max_lines(Some(1))
        .overflow(TextOverflow::Ellipsis);
        let (modes, row) = (read::<TranscriptModes, _>(cx), pin.row);
        // a plain primary press only: it ends the range, Find, copy mode and the F4 walk (every
        // mode but select, whose mouse is the selection's: `handle_selection_mouse`), then goes
        // to the prompt
        let jump: Handler<PointerEvent> = cx.callback(move |_, e: PointerEvent| {
            if e.button == 0 && e.modifiers.is_empty() && modes.mode.value() != Mode::Select {
                modes.leave();
                list.jump_to_index(row);
            }
        });
        let line = Padding::new(EdgeInsets::only(0, 0, 1, 0), line);
        GestureDetector::new()
            .on_tap(jump)
            .child(BoxWidget::new().style(surface).child(line))
            .into()
    }
}
