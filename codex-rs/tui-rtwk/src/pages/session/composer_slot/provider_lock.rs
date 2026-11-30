//! The notice that stands in place of the composer when the server refused the chat for its model
//! provider (oracle `chatwidget/provider_error.rs`, `bottom_pane_renderable`): the history stays
//! readable, the draft waits in the thread's composer controller, and three keys leave (`c`
//! continues in a new chat, `n` starts fresh, Esc opens the chats to resume).
//!
//! Tree §1 & §3: `ProviderLock` is a focused `StatefulWidget` keyed by thread id with its own
//! `Focus` + `KeyBindings` (`PROVIDER_CONTINUE`, `PROVIDER_NEW`, `ESCAPE`) and tappable action
//! hints in the footer.

use std::rc::Rc;
use std::time::Duration;

use rtwk::binding::AppBinding;
use rtwk::focus::{Focus, FocusNode};
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::GestureDetector;
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisSize, Padding, Row,
    SizedBox, Wrap,
};
use rtwk::provider::{read, select};
use rtwk::style::Span;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::commands::{SessionIntent, SlashCommand, Target};
use codex_tui_core::ids::BackendId;
use codex_tui_core::keymap::fixed;
use codex_tui_core::screens::{ScreenIntent, ScreenStates, chat};
use codex_tui_core::threads::ThreadModel;

use crate::app::theme::Tokens;
use crate::app::view::Hs;
use crate::pages::session::live::provider_error::Lock;
use crate::pages::session::open::open;
use crate::pages::session::strings::{self as chat_strings, Strings};
use crate::widgets::finder::Mode as FindMode;
use crate::widgets::thread_ui::ThreadUi;

pub(super) fn lock_of_thread(thread: &ThreadModel) -> Option<Lock> {
    thread
        .provider_error()
        .and_then(|error| Lock::of(&serde_json::to_value(error).ok()?))
}

/// The provider-error lock in the composer's place.
#[derive(Clone)]
pub(super) struct ProviderLock {
    pub ui: Rc<ThreadUi>,
    pub lock: Lock,
    pub focused: bool,
}

impl PartialEq for ProviderLock {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.lock == other.lock && self.focused == other.focused
    }
}

pub(super) struct ProviderLockState {
    node: FocusNode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Msg {
    Focus,
    Continue,
    New,
    Others,
}

impl StatefulWidget for ProviderLock {
    type State = ProviderLockState;

    fn create_state(&self) -> Self::State {
        ProviderLockState {
            node: FocusNode::new(),
        }
    }
}

impl_widget!(stateful eq ProviderLock);

impl ProviderLockState {
    fn schedule_focus(&self, cx: &mut Cx<'_, Self>) {
        if let Some(binding) = AppBinding::maybe_of(cx) {
            binding.add_post_frame_callback(cx.map(|_: Duration| Msg::Focus));
        }
    }
}

impl State for ProviderLockState {
    type Widget = ProviderLock;
    type Msg = Msg;

    fn init_state(&mut self, w: &ProviderLock, cx: &mut Cx<'_, Self>) {
        if w.focused {
            self.schedule_focus(cx);
        }
    }

    fn did_update_widget(&mut self, old: &ProviderLock, w: &ProviderLock, cx: &mut Cx<'_, Self>) {
        if !old.focused && w.focused {
            self.schedule_focus(cx);
        }
    }

    fn update(&mut self, msg: Msg, w: &ProviderLock, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Focus => {
                if w.focused {
                    self.node.request_focus();
                }
                Rebuild::No
            }
            Msg::Continue => {
                let thread = read::<ThreadModel, _>(cx);
                let slots = thread.screen_slots();
                if thread.provider_error().is_some()
                    && let Some(path) = &slots.chat.path
                {
                    let hs = read::<Hs, _>(cx);
                    let message =
                        chat_strings::of(cx).provider_continue_message(thread.name(), path);
                    cx.emit(
                        &hs.screen,
                        ScreenIntent::from(chat::Intent::Session {
                            thread: Some(thread.id().clone()),
                            command: SlashCommand::New,
                            intent: SessionIntent::ContinueChat { message },
                        }),
                    );
                }
                Rebuild::No
            }
            Msg::New => {
                let thread = read::<ThreadModel, _>(cx);
                if thread.provider_error().is_some() {
                    let hs = read::<Hs, _>(cx);
                    cx.emit(
                        &hs.screen,
                        ScreenIntent::from(chat::Intent::Session {
                            thread: Some(thread.id().clone()),
                            command: SlashCommand::New,
                            intent: SessionIntent::New { name: None },
                        }),
                    );
                }
                Rebuild::No
            }
            Msg::Others => {
                if read::<ThreadModel, _>(cx).provider_error().is_some() {
                    w.ui.modes.close();
                    open(cx, Target::Resume);
                    return Rebuild::Yes;
                }
                Rebuild::No
            }
        }
    }

    fn build(&self, w: &ProviderLock, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let strings = chat_strings::of(cx);
        let tokens = Tokens::of(cx);
        let (thread_id, can_continue) = select::<ThreadModel, _, _>(cx, |thread| {
            (
                thread.id().clone(),
                thread.screen_slots().chat.path.is_some(),
            )
        });
        let (provider_names, remote_address) = select::<ScreenStates, _, _>(cx, move |states| {
            let owner = states.agents.owner_of(thread_id.as_str());
            let remote = (owner == BackendId::default())
                .then(|| {
                    states
                        .status
                        .remote
                        .as_ref()
                        .filter(|remote| !remote.local_daemon)
                        .map(|remote| remote.address.clone())
                })
                .flatten();
            (states.chat.status.provider_names.clone(), remote)
        });
        let card = notice_card(
            cx,
            strings,
            &tokens,
            &w.lock,
            can_continue,
            remote_address.as_deref(),
            &provider_names,
        );
        if !w.focused {
            return card;
        }
        let focus = Focus::new(card).focus_node(self.node.clone()).autofocus();
        let mut actions = Vec::with_capacity(3);
        if can_continue {
            actions.push((fixed::PROVIDER_CONTINUE, Msg::Continue));
        }
        actions.push((fixed::PROVIDER_NEW, Msg::New));
        actions.push((fixed::ESCAPE, Msg::Others));
        let interactive = crate::keymap::bind_table(cx, crate::keymap::fixed_keys(actions), focus);
        let footer = notice_footer(cx, strings, &tokens, can_continue);
        // Yield the footer row to the page's Find bar while Find is active.
        let finder = w.ui.find.clone();
        let footer = ListenableBuilder::new(finder.listenable(), move |_, _| {
            if finder.mode() == FindMode::Closed {
                footer.clone()
            } else {
                SizedBox::shrink().into()
            }
        });
        Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(interactive)
            .child(footer)
            .into()
    }
}

fn notice_card(
    cx: &mut Cx<'_, ProviderLockState>,
    strings: &'static Strings,
    tokens: &Tokens,
    lock: &Lock,
    can_continue: bool,
    location: Option<&str>,
    provider_names: &[chat::ModelProviderName],
) -> AnyWidget {
    let dim = tokens.dim();
    let mut body = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .child(Text::new(strings.provider_title(lock, can_continue)).style(tokens.bold()))
        .child(Text::new(strings.provider_message(lock, provider_names)).style(dim.clone()));
    if let Some(address) = location {
        body = body.child(Text::new(strings.provider_location(address)).style(dim));
    }
    BoxWidget::new()
        .style(tokens.prompt_surface(cx, false))
        .padding(EdgeInsets::only(2, 1, 2, 1))
        .child(
            Row::new()
                .spacing(2)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(Text::line(strings.provider_lock))
                .child(Expanded::new(1, body)),
        )
        .into()
}

fn notice_footer(
    cx: &mut Cx<'_, ProviderLockState>,
    strings: &Strings,
    tokens: &Tokens,
    can_continue: bool,
) -> AnyWidget {
    let (key_style, dim) = (tokens.bold(), tokens.dim());
    let mut entries = Vec::new();
    if can_continue {
        entries.push((
            strings.provider_continue_key,
            strings.provider_continue,
            Msg::Continue,
        ));
    }
    entries.push((strings.provider_new_key, strings.provider_new, Msg::New));
    entries.push((
        strings.provider_other_key,
        strings.provider_other,
        Msg::Others,
    ));
    let mut hints = Wrap::new().spacing(1).run_spacing(0);
    for (index, (key, label, msg)) in entries.into_iter().enumerate() {
        let mut spans = Vec::new();
        if index > 0 {
            spans.push(Span::styled(strings.provider_separator, dim.clone()));
        }
        spans.push(Span::styled(key, key_style.clone()));
        spans.push(Span::styled(label, dim.clone()));
        hints = hints.child(
            GestureDetector::new()
                .child(Text::rich(spans))
                .on_tap(cx.map(move |_| msg)),
        );
    }
    Padding::new(EdgeInsets::only(2, 0, 0, 0), hints).into()
}
