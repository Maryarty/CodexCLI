//! The note step (oracle `bottom_pane/feedback_note_view.rs`): the title, the disclosure of
//! the audience, a text field behind the accent gutter and the keys. The disclosure scrolls
//! via `SingleChildScrollView` + `ScrollController` when the pane is short, while `TextArea`
//! sizes itself (`min_lines(1).max_lines(..=8)`) so the field and the keys stay visible.

use std::cell::RefCell;
use std::rc::Rc;

use rtwk::LayoutBuilder;
use rtwk::binding::AppBinding;
use rtwk::editing::{EditingKeys, TextArea, TextEditingController};
use rtwk::focus::{Actions, CallbackAction, Focus, FocusNode, Intent, KeyPress};
use rtwk::foundation::ListenableBuilder;
use rtwk::layout::{
    BoxWidget, CellPainter, Column, CrossAxisAlignment, CustomPaint, EdgeInsets, Flexible,
    MainAxisSize, Padding, SizedBox,
};
use rtwk::overlay::Dialog;
use rtwk::render::Canvas;
use rtwk::scroll::{ScrollController, ScrollPosition, SingleChildScrollView};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{Text, TextWrap, segmenter_of};
use rtwk::{AnyWidget, Cx};

use codex_tui_core::features::feedback::{Audience, Destination};
use codex_tui_core::keymap::fixed;
use codex_tui_core::kit::paste_burst::PasteBurst;
use codex_tui_core::screens::dialogs::FeedbackCategory;

use super::sheet::{Msg, SheetState};
use super::strings::{self, Piece};
use crate::app::theme::Tokens;
use crate::keymap::{at_most_shift, bind_fixed, pressed_fixed, unmodified};
use crate::widgets::page_keys::{Variant, footer_with};

/// What the note step draws from.
pub(super) struct NoteView {
    pub category: FeedbackCategory,
    /// Who the report is for; none when uploads are disabled.
    pub audience: Option<Audience>,
    pub can_save: bool,
    pub text: TextEditingController,
    pub node: FocusNode,
    pub scroll: ScrollController,
    /// The detector of a paste that arrives as keys.
    pub burst: Rc<RefCell<PasteBurst>>,
}

const GUTTER_CHAR: char = '\u{258c}';
const SEPARATOR: &str = " \u{b7} ";

/// Intent raised by `EditingKeys` when PageUp/PageDown scroll the disclosure above the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScrollDisclosure(i32);

impl Intent for ScrollDisclosure {}

/// Paints the left accent gutter (`▌ `) on every row of its child.
#[derive(Clone, Debug, PartialEq)]
struct Gutter(Style);

impl CellPainter for Gutter {
    fn paint(&self, canvas: &mut Canvas<'_>, _width: i32, height: i32) {
        let pen = self.0.pen_in(canvas.styles_mut());
        canvas.fill_char(0, 0, 1, height, pen, GUTTER_CHAR);
        canvas.fill_char(1, 0, 1, height, pen, ' ');
    }

    fn should_repaint(&self, old: &dyn CellPainter) -> bool {
        old.downcast_ref::<Self>().is_none_or(|old| old != self)
    }
}

fn guttered(accent: Style, child: impl Into<AnyWidget>) -> AnyWidget {
    CustomPaint::new()
        .painter(Gutter(accent))
        .child(Padding::new(EdgeInsets::only(2, 0, 0, 0), child))
        .into()
}

pub(super) fn build(view: NoteView, cx: &mut Cx<'_, SheetState>) -> AnyWidget {
    let tokens = Tokens::of(cx);
    let surface = tokens.prompt_surface(cx, false);
    let dim = tokens.dim();
    let bold = tokens.bold();
    let accent = tokens.accent();
    let (title, placeholder) = strings::title_and_placeholder(view.category);
    let url = match view.audience {
        Some(Audience::OpenAiEmployee) => strings::EMPLOYEE_FAQ_URL,
        _ => strings::POLICY_URL,
    };
    let link = accent.clone().attrs(Attrs::UNDERLINE).link(url);
    let send = view.audience.is_some();
    let on_submitted = send.then(|| cx.map(|_| Msg::Submit(Destination::OpenAi)));
    let paragraphs = strings::disclosure(view.audience, view.can_save);
    let NoteView {
        audience,
        can_save,
        text,
        node,
        scroll,
        burst,
        ..
    } = view;
    // the app's clock is the time, so the kit's fake clock drives the detector; with no app
    // (a bare widget test) the keys are the field's own
    let clock = AppBinding::maybe_of(cx).map(|binding| binding.clock());
    let body = LayoutBuilder::new(move |_, constraints| {
        let room = usize::try_from(constraints.max_height).unwrap_or(usize::MAX);
        let footer_rows = if room > 4 { 2 } else { 1 };
        let show_title = room != 4;
        // Reserve 1 blank row above the field, the footer rows, and at least 1 disclosure row
        // when the pane is short, while letting `TextArea` grow naturally up to 8 lines.
        let max_lines = room.saturating_sub(footer_rows + 2).clamp(1, 8);

        let mut intro = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch);
        if show_title {
            intro = intro
                .child(Text::rich([Span::styled(title, bold.clone())]).wrap(TextWrap::Word))
                .child(SizedBox::new(None, Some(1), None));
        }
        for paragraph in &paragraphs {
            let spans: Vec<Span> = paragraph
                .iter()
                .map(|(words, piece)| {
                    let style = match piece {
                        Piece::Dim => dim.clone(),
                        Piece::Bold => bold.clone(),
                        Piece::Link => link.clone(),
                    };
                    Span::styled(*words, style)
                })
                .collect();
            intro = intro.child(Text::rich(spans).wrap(TextWrap::Word));
        }
        let disclosure = SingleChildScrollView::new(guttered(accent.clone(), intro))
            .controller(scroll.clone())
            .can_request_focus(false);

        let mut area = TextArea::new()
            .controller(text.clone())
            .placeholder(placeholder)
            .placeholder_style(dim.clone())
            .min_lines(1)
            .max_lines(max_lines)
            .focus_node(node.clone())
            .autofocus(true);
        if let Some(submitted) = &on_submitted {
            area = area.on_submitted(submitted.clone());
        }
        let (clock, burst, pasted) = (clock.clone(), burst.clone(), burst.clone());
        let area = area.on_paste(move |_| {
            pasted.borrow_mut().clear_after_explicit_paste();
            false
        });
        // The keys the note reads before its field: a page of the disclosure (the field would
        // take PageUp/PageDown for its own caret) via `KeyCx::invoke`, and the burst detector's.
        let field: AnyWidget = EditingKeys::new(
            crate::keymap::press::yielding(move |c, key, kcx| {
                if pressed_fixed(fixed::FEEDBACK_SCROLL_UP, key) {
                    kcx.invoke(ScrollDisclosure(-1));
                    return true;
                }
                if pressed_fixed(fixed::FEEDBACK_SCROLL_DOWN, key) {
                    kcx.invoke(ScrollDisclosure(1));
                    return true;
                }
                clock
                    .as_ref()
                    .is_some_and(|clock| take_key(&burst, c, key, clock.now()))
            }),
            area,
        )
        .controller(text.clone())
        .into();
        let input = guttered(
            accent.clone(),
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .child(SizedBox::new(None, Some(1), None))
                .child(field),
        );

        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(Flexible::new(1, disclosure))
            .child(input);

        if room > 4 {
            let (scroll_read, dim) = (scroll.clone(), dim.clone());
            let scrolls = ListenableBuilder::new(Rc::new(scroll.clone()), move |_, _| {
                let overflows = scroll_read
                    .try_position()
                    .ok()
                    .filter(ScrollPosition::has_extents)
                    .is_some_and(|position| position.max_scroll_extent() > 0);
                let line = if overflows {
                    let (key, words) = strings::SCROLL_HINT;
                    Text::rich(vec![
                        Span::styled(key, dim.clone()),
                        Span::styled(words, dim.clone()),
                    ])
                } else {
                    Text::new(String::new())
                };
                SizedBox::new(None, Some(1), Some(line.into())).into()
            });
            column = column.child(scrolls);
        }

        let variant = |hints: &strings::Hints| {
            let mut entries = Vec::new();
            if can_save {
                entries.push(("\u{2303}s".to_owned(), hints.save.to_owned()));
            }
            if audience.is_some() {
                entries.push(("enter".to_owned(), hints.send.to_owned()));
            }
            entries.push(("esc".to_owned(), hints.cancel.to_owned()));
            Variant {
                min_width: 0,
                entries,
            }
        };
        // The long spelling when it fits, else the short one, drawn clipped when that does
        // not fit either (the oracle's `hints.width() > area.width` fallback).
        let variants = [
            variant(&strings::HINTS_LONG),
            variant(&strings::HINTS_SHORT),
        ];
        let (key_style, hint_style) = (dim.clone(), dim.clone());
        column = column.child(LayoutBuilder::new(move |cx, constraints| {
            let seg = segmenter_of(cx);
            let room = constraints.max_width;
            let chosen = variants
                .iter()
                .find(|v| v.width(seg, SEPARATOR) <= room)
                .unwrap_or(&variants[1]);
            let bar = footer_with(
                chosen.entries.clone(),
                key_style.clone(),
                hint_style.clone(),
                SEPARATOR,
            );
            SizedBox::new(None, Some(1), Some(bar.into())).into()
        }));
        column.into()
    });
    let panel = BoxWidget::new().style(surface).child(body);
    let mut focus = Focus::new(Dialog::bare(panel)).can_request_focus(false);
    focus = bind_fixed(focus, fixed::DISMISS, cx.send(Msg::Close));
    focus = bind_fixed(focus, fixed::FEEDBACK_SCROLL_UP, cx.send(Msg::Scroll(-1)));
    focus = bind_fixed(focus, fixed::FEEDBACK_SCROLL_DOWN, cx.send(Msg::Scroll(1)));
    if can_save {
        focus = bind_fixed(
            focus,
            fixed::FEEDBACK_SAVE,
            cx.send(Msg::Submit(Destination::LocalZip)),
        );
    }
    Actions::new(focus)
        .action(CallbackAction::new(
            cx.map(|intent: ScrollDisclosure| Msg::Scroll(intent.0)),
        ))
        .into()
}

/// Whether the note takes `key` before its field (oracle `FeedbackNoteView::handle_key_event_at`):
/// an Enter inside a burst is a newline of the note and not the send; a plain char or a Tab
/// keeps the burst's window; any other key ends it. The field takes the rest as it does.
fn take_key(
    burst: &RefCell<PasteBurst>,
    c: &TextEditingController,
    key: &KeyPress,
    now: std::time::Duration,
) -> bool {
    let mut burst = burst.borrow_mut();
    if pressed_fixed(fixed::ENTER, key) {
        if burst.direct_insert_newline_should_insert(now) {
            burst.extend_window(now);
            c.insert("\n");
            return true;
        }
        return false;
    }
    if key.ch.is_some() && at_most_shift(key) {
        if burst.on_plain_char_no_hold(now).is_some() {
            burst.extend_window(now);
        }
    } else if pressed_fixed(fixed::TAB, key) && unmodified(key) {
        if burst.direct_insert_newline_should_insert(now) {
            burst.extend_window(now);
        }
    } else {
        burst.clear_after_explicit_paste();
    }
    false
}
