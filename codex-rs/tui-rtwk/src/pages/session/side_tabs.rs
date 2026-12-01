//! The workspace strip addresses every open child independently.

use std::rc::Rc;

use codex_tui_core::ids::ThreadId;
use codex_tui_core::threads::{Item, ThreadModel};
use rtwk::controls::{Button, Pressable};
use rtwk::focus::{AnyIntent, Focus, FocusNode, Shortcuts};
use rtwk::gestures::{Listener, PointerEvent};
use rtwk::input::MouseKind;
use rtwk::l10n::{Arg, Fmt};
use rtwk::layout::{Axis, BoxWidget, EdgeInsets, Expanded, MainAxisSize, Row};
use rtwk::prelude::HitTestBehavior;
use rtwk::provider::{Provider, select};
use rtwk::scroll::SingleChildScrollView;
use rtwk::style::Theme;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Handler, Key, Rebuild, State, StatefulWidget, Str, impl_widget};

use crate::pages::session::thread_ui::ThreadUi;

use super::side_pane::{ActivateTabIntent, Msg, Pane, StepTabIntent};

fn first_line(text: &str) -> Option<Str> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(Str::copy)
}

fn first_user_prompt(thread: &ThreadModel) -> Option<Str> {
    thread.transcript().iter().find_map(|(_, item)| match item {
        Item::User(prompt) => first_line(&prompt.shown().text),
        _ => None,
    })
}

/// Records the first non-empty user prompt on `ui.first_prompt` once, from a lifecycle hook.
pub(super) fn record_first_prompt(thread: &ThreadModel, ui: &ThreadUi) {
    if ui.first_prompt.0.borrow().is_some() {
        return;
    }
    if let Some(prompt) = first_user_prompt(thread) {
        *ui.first_prompt.0.borrow_mut() = Some(prompt);
    }
}

/// Pure tab name for `thread`: explicit name, else the cached first prompt from `ui`, else the
/// first user prompt in the transcript.
pub(super) fn tab_name(thread: &ThreadModel, ui: &ThreadUi) -> Option<Str> {
    let cached = ui.first_prompt.0.borrow().clone();
    tab_name_with_cached(thread, cached.as_ref())
}

fn tab_name_with_cached(thread: &ThreadModel, cached: Option<&Str>) -> Option<Str> {
    if let Some(name) = thread.name().and_then(first_line) {
        return Some(name);
    }
    if let Some(name) = cached {
        return Some(name.clone());
    }
    first_user_prompt(thread)
}

#[derive(Clone, PartialEq)]
struct ChatTab {
    child: ThreadId,
    index: usize,
    total: usize,
    selected: bool,
    on_msg: Handler<Msg>,
}

struct ChatTabState;

impl StatefulWidget for ChatTab {
    type State = ChatTabState;

    fn create_state(&self) -> Self::State {
        ChatTabState
    }
}

impl_widget!(stateful eq ChatTab);

impl State for ChatTabState {
    type Widget = ChatTab;
    type Msg = ();

    fn build(&self, w: &ChatTab, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let words = super::strings::of(cx);
        let cached = select::<ThreadUi, Option<Str>, _>(cx, |ui| ui.first_prompt.0.borrow().clone());
        let name = select::<ThreadModel, Option<Str>, _>(cx, move |thread| {
            tab_name_with_cached(thread, cached.as_ref())
        });
        let label = name.unwrap_or_else(|| {
            if w.total == 1 {
                Str::Static(words.side_chat.trim())
            } else {
                Fmt::new(words.side_tab, [Arg::Int(w.index as u64 + 1)], &words.num)
                    .to_string()
                    .into()
            }
        });
        let selected = w.selected;
        let on_select = w.on_msg.clone();
        let select_child = w.child.clone();
        let select = Pressable::new(move |cx, _| {
            let theme = Theme::of(cx);
            let style = if selected {
                &theme.selection
            } else {
                &theme.primary
            };
            BoxWidget::new()
                .padding(EdgeInsets::x(1))
                .child(Text::line(label.clone()).style(style.clone()))
                .into()
        })
        .can_request_focus(false)
        .behavior(HitTestBehavior::Opaque)
        .on_tap(cx.callback_with(move |_, _: PointerEvent, cx| {
            cx.emit(&on_select, Msg::SelectTab(select_child.clone()));
            Rebuild::No
        }));
        let on_close = w.on_msg.clone();
        let close_child = w.child.clone();
        let close = Button::new(words.side_close_tab_symbol)
            .can_request_focus(false)
            .on_pressed(cx.callback_with(move |_, (), cx| {
                cx.emit(&on_close, Msg::CloseTab(close_child.clone()));
                Rebuild::No
            }));
        let on_middle = w.on_msg.clone();
        let middle = w.child.clone();
        Listener::new()
            .behavior(HitTestBehavior::Translucent)
            .on_pointer_down(cx.callback_with(move |_, event: PointerEvent, cx| {
                if event.button == 1 {
                    cx.emit(&on_middle, Msg::CloseTab(middle.clone()));
                }
                Rebuild::No
            }))
            .child(
                Row::new()
                    .main_axis_size(MainAxisSize::Min)
                    .child(select)
                    .child(close),
            )
            .into()
    }
}

pub(super) fn view<S: State<Msg = Msg>>(
    cx: &mut Cx<'_, S>,
    focus: &FocusNode,
    selected: Option<&ThreadId>,
    open: &Rc<[Pane]>,
    docs: &[(u64, Str)],
    viewing: Option<u64>,
) -> AnyWidget {
    let words = super::strings::of(cx);
    let mut items = Row::new().main_axis_size(MainAxisSize::Min);
    let on_msg = cx.map(|msg: Msg| msg);
    let total = open.len();
    for (index, pane) in open.iter().enumerate() {
        let child = pane.model.id().clone();
        let tab = Provider::value_shared(pane.model.clone()).child(
            Provider::value_shared(pane.ui.clone()).child(ChatTab {
                child: child.clone(),
                index,
                total,
                selected: selected == Some(&child),
                on_msg: on_msg.clone(),
            }),
        );
        items = items.child(AnyWidget::from(tab).with_key(Key::value(child)));
    }
    for (id, name) in docs {
        let id = *id;
        let label = name.clone();
        let selected = viewing == Some(id);
        let select = Pressable::new(move |cx, _| {
            let theme = Theme::of(cx);
            let style = if selected {
                &theme.selection
            } else {
                &theme.primary
            };
            BoxWidget::new()
                .padding(EdgeInsets::x(1))
                .child(Text::line(label.clone()).style(style.clone()))
                .into()
        })
        .can_request_focus(false)
        .behavior(HitTestBehavior::Opaque)
        .on_tap(cx.map(move |_| Msg::SelectDocument(id)));
        let close = Button::new(words.side_close_tab_symbol)
            .can_request_focus(false)
            .on_pressed(cx.map(move |()| Msg::CloseDocument(id)));
        let item = Listener::new()
            .behavior(HitTestBehavior::Translucent)
            .on_pointer_down(cx.map(move |event: PointerEvent| {
                if event.button == 1 {
                    Msg::CloseDocument(id)
                } else {
                    Msg::Ignore
                }
            }))
            .child(
                Row::new()
                    .main_axis_size(MainAxisSize::Min)
                    .child(select)
                    .child(close),
            );
        items = items.child(AnyWidget::from(item).with_key(Key::value(("document", id))));
    }
    let list = SingleChildScrollView::new(items)
        .scroll_direction(Axis::Horizontal)
        .can_request_focus(false);
    let list = Shortcuts::new(
        [("enter", AnyIntent::new(ActivateTabIntent))],
        Shortcuts::new(
            [
                ("left", AnyIntent::new(StepTabIntent(-1))),
                ("right", AnyIntent::new(StepTabIntent(1))),
            ],
            Focus::new(list).focus_node(focus.clone()),
        )
        .debug_label("side-tabs"),
    )
    .include_repeats(false)
    .debug_label("side-tabs-activate");
    let add = Button::new(words.side_add_tab_symbol).on_pressed(cx.map(|()| Msg::FocusTabs));
    Listener::new()
        .behavior(HitTestBehavior::Opaque)
        .scroll_axis(Axis::Vertical)
        .on_scroll(cx.map(|event: PointerEvent| match event.kind {
            MouseKind::WheelUp => Msg::StepTab(-1),
            MouseKind::WheelDown => Msg::StepTab(1),
            _ => Msg::Ignore,
        }))
        .child(Row::new().child(Expanded::new(1, list)).child(add))
        .into()
}
