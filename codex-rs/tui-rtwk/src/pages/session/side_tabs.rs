//! The workspace strip addresses every open child independently.

use std::rc::Rc;

use codex_tui_core::ids::ThreadId;
use codex_tui_core::threads::{Item, ThreadModel};
use rtwk::controls::{Button, Pressable};
use rtwk::focus::{AnyIntent, Focus, FocusNode, Shortcuts};
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::{Listener, PointerEvent};
use rtwk::input::MouseKind;
use rtwk::l10n::{Arg, Fmt};
use rtwk::layout::{Axis, BoxWidget, EdgeInsets, Expanded, MainAxisSize, Row};
use rtwk::prelude::HitTestBehavior;
use rtwk::provider::{Provider, read, select};
use rtwk::scroll::SingleChildScrollView;
use rtwk::style::Theme;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Handler, Key, State, StatelessWidget, Str, impl_widget};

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
    if let Some(prompt) = first_user_prompt(thread) {
        ui.first_prompt.record_once(prompt);
    }
}

/// Pure tab name for `thread`: explicit name, else the cached first prompt from `ui`, else the
/// first user prompt in the transcript.
pub(super) fn tab_name(thread: &ThreadModel, ui: &ThreadUi) -> Option<Str> {
    let cached = ui.first_prompt.get();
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

/// Shared closable tab chip for both side chats and document tabs.
#[derive(Clone, PartialEq)]
struct ClosableTab {
    label: Str,
    selected: bool,
    on_select: Handler<PointerEvent>,
    on_close: Handler<()>,
    on_pointer_down: Handler<PointerEvent>,
}

impl_widget!(stateless eq ClosableTab);

impl StatelessWidget for ClosableTab {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let words = super::strings::of(cx);
        let label = self.label.clone();
        let selected = self.selected;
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
        .on_tap(self.on_select.clone());
        let close = Button::new(words.side_close_tab_symbol)
            .can_request_focus(false)
            .on_pressed(self.on_close.clone());
        Listener::new()
            .behavior(HitTestBehavior::Translucent)
            .on_pointer_down(self.on_pointer_down.clone())
            .child(
                Row::new()
                    .main_axis_size(MainAxisSize::Min)
                    .child(select)
                    .child(close),
            )
            .into()
    }
}

#[derive(Clone, PartialEq)]
struct ChatTab {
    index: usize,
    total: usize,
    selected: bool,
    on_select: Handler<PointerEvent>,
    on_close: Handler<()>,
    on_pointer_down: Handler<PointerEvent>,
}

impl_widget!(stateless eq ChatTab);

impl StatelessWidget for ChatTab {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let words = super::strings::of(cx);
        let explicit = select::<ThreadModel, Option<Str>, _>(cx, |t| t.name().and_then(first_line));
        let model_prompt = select::<ThreadModel, Option<Str>, _>(cx, first_user_prompt);
        let first_prompt = read::<ThreadUi, _>(cx).first_prompt.clone();
        let fallback = if self.total == 1 {
            Str::Static(words.side_chat.trim())
        } else {
            Fmt::new(words.side_tab, [Arg::Int(self.index as u64 + 1)], &words.num)
                .to_string()
                .into()
        };
        let (selected, on_select, on_close, on_pointer_down) = (
            self.selected,
            self.on_select.clone(),
            self.on_close.clone(),
            self.on_pointer_down.clone(),
        );
        ListenableBuilder::new(Rc::new(first_prompt.listenable()), move |_, _| {
            let label = explicit
                .clone()
                .or_else(|| first_prompt.get())
                .or_else(|| model_prompt.clone())
                .unwrap_or_else(|| fallback.clone());
            ClosableTab {
                label,
                selected,
                on_select: on_select.clone(),
                on_close: on_close.clone(),
                on_pointer_down: on_pointer_down.clone(),
            }
            .into()
        })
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
    let total = open.len();
    for (index, pane) in open.iter().enumerate() {
        let child = pane.model.id().clone();
        let select_child = child.clone();
        let close_child = child.clone();
        let middle_child = child.clone();
        let tab = Provider::value_shared(pane.model.clone()).child(
            Provider::value_shared(pane.ui.clone()).child(ChatTab {
                index,
                total,
                selected: selected == Some(&child),
                on_select: cx.map(move |_: PointerEvent| Msg::SelectTab(select_child.clone())),
                on_close: cx.map(move |()| Msg::CloseTab(close_child.clone())),
                on_pointer_down: cx.map(move |event: PointerEvent| {
                    if event.button == 1 {
                        Msg::CloseTab(middle_child.clone())
                    } else {
                        Msg::Ignore
                    }
                }),
            }),
        );
        items = items.child(AnyWidget::from(tab).with_key(Key::value(child)));
    }
    for (id, name) in docs {
        let id = *id;
        let item = ClosableTab {
            label: name.clone(),
            selected: viewing == Some(id),
            on_select: cx.map(move |_: PointerEvent| Msg::SelectDocument(id)),
            on_close: cx.map(move |()| Msg::CloseDocument(id)),
            on_pointer_down: cx.map(move |event: PointerEvent| {
                if event.button == 1 {
                    Msg::CloseDocument(id)
                } else {
                    Msg::Ignore
                }
            }),
        };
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
