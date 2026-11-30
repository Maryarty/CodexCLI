//! The read-only notice in place of the composer when another process holds the writer, and the
//! `ForkWait` state shown while a fork requested from it is in flight (oracle
//! `chatwidget/read_only.rs`, `session_lock`).
//!
//! Tree §1 & §8.3: `ReadOnlyNotice` is a `StatefulWidget` keyed by thread id. It owns its own
//! `Focus` + `KeyBindings` (`RETRY_WRITER`, `FORK_WRITER`, `QUIT_READ_ONLY`, `ESCAPE`, `left`),
//! keeps `forking: bool` in its `State`, swallows all keys while forking, and listens for
//! `Edge::ForkFailed` via `directives::Listener` to restore the notice if the server refuses the
//! fork.

use std::rc::Rc;
use std::time::Duration;

use rtwk::binding::AppBinding;
use rtwk::focus::{Focus, FocusNode, KeyEventResult};
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::GestureDetector;
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisSize, Padding, Row,
    SizedBox,
};
use rtwk::provider::read;
use rtwk::style::Span;
use rtwk::widgets::Text;
use rtwk::{
    AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State, StatefulWidget, StatelessWidget,
    impl_widget,
};

use codex_tui_core::commands::Target;
use codex_tui_core::keymap::actions::GLOBAL_OPEN_TRANSCRIPT;
use codex_tui_core::keymap::fixed;
use codex_tui_core::screens::ScreenIntent;
use codex_tui_core::threads::ThreadModel;

use crate::app::theme::Tokens;
use crate::app::view::Hs;
use crate::pages::session::open::open;
use crate::pages::session::strings::{self as chat_strings, Strings};
use crate::widgets::directives::{Edge, Listener};
use crate::widgets::finder::Mode as FindMode;
use crate::widgets::thread_ui::ThreadUi;

/// What stands in the composer's place while a fork of a read-only thread is in flight
/// (oracle `bottom_pane_renderable` while `fork_in_progress`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ForkWait;

impl_widget!(stateless eq ForkWait);

impl StatelessWidget for ForkWait {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let strings = chat_strings::of(cx);
        let tokens = Tokens::of(cx);
        Padding::new(
            EdgeInsets::only(2, 1, 2, 1),
            Text::new(strings.forking).style(tokens.dim()),
        )
        .into()
    }
}

/// The notice shown when another process holds the writer for this thread.
#[derive(Clone)]
pub(super) struct ReadOnlyNotice {
    pub ui: Rc<ThreadUi>,
    pub focused: bool,
}

impl PartialEq for ReadOnlyNotice {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.focused == other.focused
    }
}

pub(super) struct ReadOnlyNoticeState {
    /// A fork requested from this notice is in flight (`fork_in_progress`).
    forking: bool,
    node: FocusNode,
    on_edge: Option<Handler<Edge>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Msg {
    Focus,
    Retry,
    Fork,
    Quit,
    Escape,
    Edge(Edge),
}

impl StatefulWidget for ReadOnlyNotice {
    type State = ReadOnlyNoticeState;

    fn create_state(&self) -> Self::State {
        ReadOnlyNoticeState {
            forking: false,
            node: FocusNode::new(),
            on_edge: None,
        }
    }
}

impl_widget!(stateful eq ReadOnlyNotice);

impl ReadOnlyNoticeState {
    fn schedule_focus(&self, cx: &mut Cx<'_, Self>) {
        if let Some(binding) = AppBinding::maybe_of(cx) {
            binding.add_post_frame_callback(cx.map(|_: Duration| Msg::Focus));
        }
    }
}

impl State for ReadOnlyNoticeState {
    type Widget = ReadOnlyNotice;
    type Msg = Msg;

    fn init_state(&mut self, w: &ReadOnlyNotice, cx: &mut Cx<'_, Self>) {
        self.on_edge = Some(cx.map(Msg::Edge));
        if w.focused {
            self.schedule_focus(cx);
        }
    }

    fn did_update_widget(
        &mut self,
        old: &ReadOnlyNotice,
        w: &ReadOnlyNotice,
        cx: &mut Cx<'_, Self>,
    ) {
        if !old.focused && w.focused {
            self.schedule_focus(cx);
        }
    }

    fn update(&mut self, msg: Msg, w: &ReadOnlyNotice, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Focus => {
                if w.focused {
                    self.node.request_focus();
                }
                Rebuild::No
            }
            Msg::Edge(Edge::ForkFailed) => {
                if self.forking {
                    self.forking = false;
                    Rebuild::Yes
                } else {
                    Rebuild::No
                }
            }
            Msg::Edge(_) => Rebuild::No,
            // A fork in flight takes no key (`handle_key_event` while `fork_in_progress`).
            _ if self.forking => Rebuild::No,
            Msg::Retry => {
                let thread = read::<ThreadModel, _>(cx);
                if thread.read_only() {
                    let hs = read::<Hs, _>(cx);
                    cx.emit(&hs.open_thread, thread.id().clone());
                }
                Rebuild::No
            }
            Msg::Fork => {
                let thread = read::<ThreadModel, _>(cx);
                if thread.read_only() {
                    let hs = read::<Hs, _>(cx);
                    let intent =
                        codex_tui_core::screens::agents::Intent::Fork(thread.id().to_string());
                    cx.emit(&hs.screen, ScreenIntent::from(intent));
                    self.forking = true;
                    return Rebuild::Yes;
                }
                Rebuild::No
            }
            Msg::Quit => {
                let hs = read::<Hs, _>(cx);
                cx.emit(&hs.quit, ());
                Rebuild::No
            }
            Msg::Escape => {
                w.ui.modes.close();
                open(cx, Target::Agents);
                Rebuild::Yes
            }
        }
    }

    fn build(&self, w: &ReadOnlyNotice, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start);
        if let Some(on_edge) = &self.on_edge {
            column = column.child(Listener {
                on_edge: on_edge.clone(),
            });
        }
        if self.forking {
            // While forking, the notice gives way to `ForkWait`, no footer shows, and every key is
            // swallowed by the focused wait node.
            let mut focus = Focus::new(ForkWait)
                .focus_node(self.node.clone())
                .on_key_event(|_, _| KeyEventResult::Handled);
            if w.focused {
                focus = focus.autofocus();
            }
            return column.child(focus).into();
        }
        let strings = chat_strings::of(cx);
        let tokens = Tokens::of(cx);
        let card = notice_card(cx, strings, &tokens);
        if !w.focused {
            return column.child(card).into();
        }
        let focus = Focus::new(card).focus_node(self.node.clone()).autofocus();
        let mut table = crate::keymap::fixed_keys([
            (fixed::RETRY_WRITER, Msg::Retry),
            (fixed::FORK_WRITER, Msg::Fork),
            (fixed::QUIT_READ_ONLY, Msg::Quit),
            (fixed::ESCAPE, Msg::Escape),
        ]);
        if let Some(left) = crate::keymap::fixed_name(fixed::OPEN_AGENTS_FROM_LEFT) {
            table.push((left, Msg::Escape));
        }
        let interactive = crate::keymap::bind_table(cx, table, focus);
        // Warnings belong to the footer's single `Warnings` indicator (`FooterSlot`), not a
        // duplicate `with_warning_notice` wrapper here.
        let footer = notice_footer(cx, strings, &tokens);
        // Yield the footer row to the page's Find bar while Find is active.
        let finder = w.ui.find.clone();
        let footer = ListenableBuilder::new(finder.listenable(), move |_, _| {
            if finder.mode() == FindMode::Closed {
                footer.clone()
            } else {
                SizedBox::shrink().into()
            }
        });
        column.child(interactive).child(footer).into()
    }
}

fn notice_card(
    cx: &mut Cx<'_, ReadOnlyNoticeState>,
    strings: &'static Strings,
    tokens: &Tokens,
) -> AnyWidget {
    let panel_style = tokens.prompt_surface(cx, false);
    let bold = tokens.bold();
    let dim = tokens.dim();
    let key_style = tokens.info();
    let retry = cx.map(|_| Msg::Retry);
    LayoutBuilder::new(move |_, room| {
        let retry = GestureDetector::new()
            .child(Text::rich(vec![
                Span::styled(strings.writer_retry_key, key_style.clone()),
                Span::styled(strings.writer_retry_detail, dim.clone()),
            ]))
            .on_tap(retry.clone());
        let title = Text::new(strings.read_only_title).style(bold.clone());
        let header: AnyWidget = if room.max_width >= 60 {
            Row::new()
                .spacing(1)
                .child(Expanded::new(1, title))
                .child(retry)
                .into()
        } else {
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(title)
                .child(retry)
                .into()
        };
        let body = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(header)
            .child(Text::new(strings.read_only_hint).style(dim.clone()));
        BoxWidget::new()
            .style(panel_style.clone())
            .padding(EdgeInsets::only(2, 1, 2, 1))
            .child(
                Row::new()
                    .spacing(2)
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .child(Text::line("🔒"))
                    .child(Expanded::new(1, body)),
            )
            .into()
    })
    .into()
}

/// The hints under the card, wrapped at the word like the oracle's `footer_lines`; the transcript
/// entry names the key the keymap binds and is left out while none is.
fn notice_footer(
    cx: &mut Cx<'_, ReadOnlyNoticeState>,
    strings: &Strings,
    tokens: &Tokens,
) -> AnyWidget {
    let keymap = crate::keymap::keymap(cx);
    let transcript = crate::keymap::label(&keymap, GLOBAL_OPEN_TRANSCRIPT);
    let mut entries = vec![
        (strings.writer_retry_key.to_owned(), strings.writer_retry),
        ("f".to_owned(), strings.writer_fork),
        ("←/esc".to_owned(), strings.writer_center),
        ("⌃c/q".to_owned(), strings.writer_exit),
    ];
    if let Some(key) = transcript {
        entries.push((key, strings.writer_transcript));
    }
    let key_style = tokens.bold();
    let dim = tokens.dim();
    let mut spans = vec![Span::styled(strings.writer_pad, dim.clone())];
    for (index, (key, label)) in entries.into_iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(strings.writer_gap, dim.clone()));
        }
        spans.push(Span::styled(key, key_style.clone()));
        spans.push(Span::styled(strings.writer_pad, dim.clone()));
        spans.push(Span::styled(label, dim.clone()));
    }
    Padding::new(EdgeInsets::only(2, 0, 0, 0), Text::rich(spans)).into()
}
