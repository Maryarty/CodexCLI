//! What the chat shows of its transcript's reader (oracle
//! `transcript_view/follow_control.rs`, `composer_gap.rs`, `footer.rs`): the
//! row reserved above the composer, with the "back to bottom" control in it
//! while the reader is away from the last row, and the footer's hint for the
//! way back.
//!
//! Flutter's `ListenableBuilder` over the reader's controller (`Follow`) and,
//! for the control, a `MouseRegion` (hover) over a `GestureDetector` (tap)
//! over a `Text` the width picks the spelling of (`LayoutBuilder` +
//! `segmenter_of`, as `widgets/dots.rs`). Nothing here takes the focus: the
//! composer keeps its caret.

use std::rc::Rc;
use std::sync::Arc;

use rtwk::editing::TextEditingController;
use rtwk::focus::KeyPress;
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::gestures::{
    GestureDetector, Listener, MouseRegion, PointerEvent, SelectionAreaController,
};
use rtwk::input::Mods;
use rtwk::layout::{Align, Alignment, Center, Column, EdgeInsets, MainAxisSize, Padding, SizedBox};
use rtwk::navigation::Route;
use rtwk::provider::{select, watch};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{Text, segmenter_of};
use rtwk::{
    AnyWidget, Cx, LayoutBuilder, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget,
    map_static,
};

use codex_tui_core::data::links::web_destination;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::keymap::actions::PAGER_JUMP_BOTTOM;
use codex_tui_core::keymap::fixed;
use codex_tui_core::screens::composer::trigger;
use codex_tui_core::threads::{HistoryState, ThreadModel};

use crate::app::copy::Shown;
use crate::app::theme;
use crate::keymap::{pressed_fixed, unmodified};
use crate::pages::session::thread_ui::Follow;

use super::copy_feedback::CopyFeedback;
use super::history;
use super::modes::Held;
use super::pager;
use super::strings::{self, Strings};

/// The row above the composer, there while the window has the room (the oracle
/// reserves it, so the composer does not move when the control appears; the
/// bottom pane limits its height along with the inline banner):
/// the control while the reader is away, or the result of the last copy (the oracle's
/// `composer_gap.rs`: it wins over the control). With `status_above` (the working line
/// or the previews are above), a blank row precedes the control to set it
/// apart.
pub fn gap<S>(
    cx: &mut Cx<'_, S>,
    follow: Follow,
    selection: SelectionAreaController,
    status_above: bool,
    notice: Option<AnyWidget>,
) -> AnyWidget {
    let table = strings::of(cx);
    let tokens = theme::Tokens::of(cx);
    // the user message's surface, in the accent
    let surface = tokens.prompt_surface(cx, true);
    let style = match tokens.accent().fg {
        Some(fg) => surface.fg(fg),
        None => surface,
    };
    let listenable = Rc::new(<dyn Listenable>::merge([
        Some(follow.listenable()),
        Some(Rc::new(Held(selection.clone())) as Rc<dyn Listenable>),
    ]));
    ListenableBuilder::new(listenable, move |_, _| {
        let blank: AnyWidget = SizedBox::new(None, Some(1), None).into();
        let selected = selection.has_selection();
        // The selection at the retained tail has its own copy and navigation hints.
        // A reader physically above it can still return with this control.
        let selected_at_tail = selected && follow.at_tail();
        let plain = if !selected_at_tail && follow.show_latest() {
            let control = FollowControl {
                follow: follow.clone(),
                unseen: follow.unseen(),
                table,
                style: style.clone(),
            };
            let row: AnyWidget =
                SizedBox::new(None, Some(1), Some(Center::new(control).into())).into();
            if status_above {
                Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .child(blank)
                    .child(row)
                    .into()
            } else {
                row
            }
        } else if !selected && let Some(notice) = &notice {
            // the usage notice (`composer_hint`) has the row while the reader is at the end, set
            // apart from the working line as the control is
            if status_above {
                Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .child(blank)
                    .child(notice.clone())
                    .into()
            } else {
                notice.clone()
            }
        } else {
            blank
        };
        GapFeedback {
            lead: status_above,
            fallback: plain,
        }
        .into()
    })
    .into()
}

/// Leaf watcher of `Shown` so copy feedback updates only rebuild the gap overlay, not `ComposerGap`.
#[derive(Clone, PartialEq)]
struct GapFeedback {
    lead: bool,
    fallback: AnyWidget,
}

impl_widget!(stateless eq GapFeedback);

impl StatelessWidget for GapFeedback {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        match &watch::<Shown, _>(cx).0 {
            Some(feedback) => CopyFeedback {
                feedback: feedback.clone(),
                lead: self.lead,
                fallback: self.fallback.clone(),
            }
            .into(),
            None => self.fallback.clone(),
        }
    }
}

/// A composer-gap hint fits on one line with a cell free at each edge. Native
/// text owns the linked cells and reports the destination on a complete tap.
pub fn gap_hint(cx: &mut Cx<'_>, width: i32, mut spans: Vec<Span>) -> AnyWidget {
    for span in &mut spans {
        if let Some(url) = span.style.link.take() {
            span.style.link = web_destination(&url).map(Arc::from);
        }
    }
    let segmenter = segmenter_of(cx);
    let cells: usize = spans.iter().map(|span| segmenter.width(&span.text)).sum();
    let room = usize::try_from(width.saturating_sub(2)).unwrap_or_default();
    if cells == 0 || cells > room {
        return SizedBox::shrink().into();
    }
    let linked = spans.iter().any(|span| span.style.link.is_some());
    let text = Text::rich_line(spans);
    let hint = if linked {
        AnyWidget::from(LinkedGapHint {
            text,
            thread: select::<ThreadModel, ThreadId, _>(cx, |t| t.id().clone()),
        })
    } else {
        text.into()
    };
    SizedBox::new(
        Some(width),
        Some(1),
        Some(
            Padding::new(
                EdgeInsets::only(0, 0, 1, 0),
                Align::new(Alignment::CENTER_RIGHT, hint),
            )
            .into(),
        ),
    )
    .into()
}

#[derive(Clone, PartialEq)]
struct LinkedGapHint {
    text: Text,
    thread: ThreadId,
}

#[derive(Default)]
struct GapHintState {
    press: Option<(i32, i32)>,
    released: bool,
}

enum GapHintMsg {
    Press(PointerEvent),
    Release(PointerEvent),
    Cancel,
    Link(Arc<str>),
}

impl StatefulWidget for LinkedGapHint {
    type State = GapHintState;

    fn create_state(&self) -> GapHintState {
        GapHintState::default()
    }
}

impl_widget!(stateful eq LinkedGapHint);

impl State for GapHintState {
    type Widget = LinkedGapHint;
    type Msg = GapHintMsg;

    fn did_update_widget(&mut self, old: &LinkedGapHint, w: &LinkedGapHint, _: &mut Cx<'_, Self>) {
        if old != w {
            *self = Self::default();
        }
    }

    fn update(&mut self, msg: GapHintMsg, w: &LinkedGapHint, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            GapHintMsg::Press(event) => {
                let modified = event.ctrl() || event.modifiers.contains(Mods::SUPER);
                self.press =
                    (event.button == 0 && modified).then_some((event.screen_x, event.screen_y));
                self.released = false;
            }
            GapHintMsg::Release(event) => {
                let origin = self.press.take();
                self.released =
                    event.button == 0 && origin == Some((event.screen_x, event.screen_y));
            }
            GapHintMsg::Cancel => *self = Self::default(),
            GapHintMsg::Link(url) => {
                if std::mem::take(&mut self.released) && Route::is_current_of(cx) {
                    crate::features::open_transcript_link(cx, w.thread.clone(), url.to_string());
                }
            }
        }
        Rebuild::No
    }

    fn build(&self, w: &LinkedGapHint, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let text = w.text.clone().on_link_tap(cx.map(GapHintMsg::Link));
        let cancel = map_static!(cx, PointerEvent => GapHintMsg, |_| GapHintMsg::Cancel);
        let listener = Listener::new()
            .on_pointer_down(map_static!(cx, PointerEvent => GapHintMsg, GapHintMsg::Press))
            .on_pointer_up(map_static!(cx, PointerEvent => GapHintMsg, GapHintMsg::Release))
            .on_pointer_hover(cancel.clone())
            .on_pointer_move(cancel.clone())
            .child(text);
        MouseRegion::new().on_exit(cancel).child(listener).into()
    }
}

/// The control: a label in the surface of the user's messages, the widest
/// that fits the row; reversed and bold under the pointer; a tap returns to
/// the last row.
#[derive(Clone)]
struct FollowControl {
    follow: Follow,
    unseen: bool,
    table: &'static Strings,
    style: Style,
}

impl PartialEq for FollowControl {
    fn eq(&self, other: &Self) -> bool {
        self.follow == other.follow
            && self.unseen == other.unseen
            && std::ptr::eq(self.table, other.table)
            && self.style == other.style
    }
}

struct FollowControlState {
    hovered: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Msg {
    Hover(bool),
    Tap,
}

impl StatefulWidget for FollowControl {
    type State = FollowControlState;

    fn create_state(&self) -> FollowControlState {
        FollowControlState { hovered: false }
    }
}

impl_widget!(stateful eq FollowControl);

impl State for FollowControlState {
    type Widget = FollowControl;
    type Msg = Msg;

    fn update(&mut self, msg: Msg, w: &FollowControl, _: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Hover(on) => {
                self.hovered = on;
                Rebuild::Yes
            }
            Msg::Tap => {
                w.follow.jump_to_latest();
                Rebuild::No
            }
        }
    }

    fn build(&self, w: &FollowControl, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let labels = if w.unseen {
            w.table.follow_new
        } else {
            w.table.follow_back
        };
        let style = if self.hovered {
            w.style.clone().attrs(Attrs::REVERSE | Attrs::BOLD)
        } else {
            w.style.clone()
        };
        let enter = cx.map(|_: PointerEvent| Msg::Hover(true));
        let exit = cx.map(|_: PointerEvent| Msg::Hover(false));
        let tap = cx.map(|_: PointerEvent| Msg::Tap);
        LayoutBuilder::new(move |cx, constraints| {
            let segmenter = segmenter_of(cx);
            let label = labels
                .into_iter()
                .find(|label| {
                    i32::try_from(segmenter.width(label)).unwrap_or(i32::MAX)
                        <= constraints.max_width
                })
                .unwrap_or("");
            // a blank label draws nothing and takes no click
            if label.is_empty() {
                return SizedBox::new(Some(0), Some(0), None).into();
            }
            MouseRegion::new()
                .on_enter(enter.clone())
                .on_exit(exit.clone())
                .child(
                    GestureDetector::new()
                        .on_tap(tap.clone())
                        .child(Text::line(label).style(style.clone())),
                )
                .into()
        })
        .into()
    }
}

/// The key the footer names for the way back to the latest row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    /// Esc: the composer has text, or is a draft the reader may not leave.
    Esc,
    /// Enter or Esc: the composer is empty, and its shortcuts' key follows the row when it fits.
    Enter,
    /// The pager's End: the page only reads.
    End,
}

/// The footer while something is selected (the keys of the selection), the reader is away (the
/// keys that return) or an older page is on its way or was refused (`history`): `keys` (the
/// footer of the page) otherwise. `back`: the key that returns. The row is the one `history`
/// spells for the width: the news named first, then in short, then dropped (`footer.rs`).
pub fn footer<S: 'static>(
    cx: &mut Cx<'_, S>,
    follow: Follow,
    selection: SelectionAreaController,
    back: Back,
    keys: AnyWidget,
) -> AnyWidget {
    let table = strings::of(cx);
    let tokens = theme::Tokens::of(cx);
    let (key_style, dim) = (tokens.bold(), history::plain_dim());
    let look = history::Look {
        accent: tokens.accent(),
        dim: dim.clone(),
        key: key_style.clone(),
    };
    let state = select::<ThreadModel, _, _>(cx, ThreadModel::history_state);
    // the key of the way back: the pager's End where the page only reads (rebindable)
    let way_back: Option<String> = match back {
        Back::End => pager::hint(&crate::keymap::keymap(cx), PAGER_JUMP_BOTTOM, table.key_end),
        Back::Enter => Some(table.latest_keys_enter.to_owned()),
        Back::Esc => Some(table.latest_keys.to_owned()),
    };
    let enter = back == Back::Enter;
    let listenable = Rc::new(<dyn Listenable>::merge([
        Some(follow.listenable()),
        Some(Rc::new(Held(selection.clone())) as Rc<dyn Listenable>),
    ]));
    ListenableBuilder::new(listenable, move |_, _| {
        let selected = selection.has_selection();
        let pending = history::pending(state);
        let latest = follow.show_latest();
        if !latest && !selected && !pending {
            return keys.clone();
        }
        let unseen = follow.unseen();
        let at_tail = follow.at_tail();
        let (key_style, dim, look) = (key_style.clone(), dim.clone(), look.clone());
        let way_back = way_back.clone();
        let hint: AnyWidget = LayoutBuilder::new(move |cx, constraints| {
            let segmenter = segmenter_of(cx);
            // the way back, once the reader is away
            let latest: Vec<Span> = match way_back.clone() {
                Some(key) if latest => vec![
                    Span::styled(key, key_style.clone()),
                    Span::styled(table.latest_action, dim.clone()),
                ],
                _ => Vec::new(),
            };
            let fits = |spans: &[Span]| {
                let cells: usize = spans.iter().map(|span| segmenter.width(&span.text)).sum();
                i32::try_from(cells).unwrap_or(i32::MAX) <= constraints.max_width
            };
            let candidates: Vec<Vec<Span>> = if selected {
                selection_candidates(table, &look, state, unseen, at_tail)
            } else {
                history::candidates(
                    table,
                    &look,
                    &history::Say {
                        history: state,
                        news: unseen,
                        navigation: &latest,
                        selected: false,
                    },
                    &fits,
                )
            };
            // none fits: the shortest, clipped
            let mut chosen = candidates
                .iter()
                .find(|spans| fits(spans))
                .or(candidates.last())
                .cloned()
                .unwrap_or_default();
            // an empty composer adds the key of its shortcuts when it fits
            if enter && !selected {
                let shortcuts = [
                    Span::styled(table.footer_joiner, dim.clone()),
                    Span::styled(table.shortcuts_key, key_style.clone()),
                    Span::styled(table.shortcuts_action, dim.clone()),
                ];
                let both: Vec<Span> = chosen.iter().cloned().chain(shortcuts).collect();
                if fits(&both) {
                    chosen = both;
                }
            }
            Text::rich(chosen).into()
        })
        .into();
        // two cells in, as the footer's own row
        Padding::new(EdgeInsets::only(2, 0, 0, 0), hint).into()
    })
    .into()
}

fn selection_candidates(
    table: &Strings,
    look: &history::Look,
    state: HistoryState,
    news: bool,
    at_tail: bool,
) -> Vec<Vec<Span>> {
    let hint = |pairs: &[(&'static str, &'static str)]| {
        let mut spans = Vec::new();
        for (index, (keys, action)) in pairs.iter().enumerate() {
            if index > 0 {
                spans.push(Span::styled(table.footer_joiner, look.dim.clone()));
            }
            spans.push(Span::styled(*keys, look.key.clone()));
            if !action.is_empty() {
                spans.push(Span::styled(*action, look.dim.clone()));
            }
        }
        spans
    };
    // When above the tail (or with unseen news or a pending history load), prefix history/news
    // before falling back to selection hints alone (oracle `footer.rs:123-139`).
    let mut candidates = Vec::new();
    if !at_tail || news || history::pending(state) {
        candidates.push(history::whole(
            table,
            look,
            &history::Say {
                history: state,
                news,
                navigation: &hint(table.selection_hints[0]),
                selected: true,
            },
        ));
    }
    candidates.extend(table.selection_hints.iter().map(|pairs| hint(pairs)));
    candidates
}

/// The pages PageUp (-1) and PageDown (1) turn the transcript, wherever the
/// caret is (`handle_scroll_key`; the field would move its caret): none for
/// another key, or while the text before the caret opens the popup of
/// suggestions, whose list the keys are.
pub fn pager_key(key: &KeyPress, composer: &TextEditingController) -> Option<i8> {
    let pages = if pressed_fixed(fixed::TRANSCRIPT_PAGE_UP, key) {
        -1
    } else if pressed_fixed(fixed::TRANSCRIPT_PAGE_DOWN, key) {
        1
    } else {
        return None;
    };
    if !unmodified(key) {
        return None;
    }
    let text = composer.text();
    let selection = composer.selection();
    let before = text.get(..selection.extent_offset).unwrap_or("");
    (selection.is_collapsed() && trigger(before).is_none()).then_some(pages)
}
