//! What stands where the composer is, and the footer slot under it: the composer with
//! `FooterSlot` (FindBar, reverse search, Vim query, or `Footer` of self-selecting indicators),
//! or, in its place, the fork's wait, the provider lock's notice or the read-only notice of a
//! thread another process writes.

use std::rc::Rc;

use rtwk::layout::{EdgeInsets, Padding, SizedBox};
use rtwk::provider::select;
use rtwk::style::Theme;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, map_static};

use codex_tui_core::app::Session;
use codex_tui_core::ids::BackendId;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::composer::restricted::Restricted;
use codex_tui_core::threads::composer::{ComposerState, composer_state};

use crate::pages::session::composer::draft_keys::{DraftAction, DraftKeysConfig};
use crate::pages::session::composer::strings as composer_strings;
use crate::pages::session::composer::{Composer, Placeholder};
use crate::pages::session::external_writer;
use crate::pages::session::footer::FooterSlot;
use crate::pages::session::live::provider_error;
use crate::widgets::status_line::{Notice, with_warning_notice};
use crate::widgets::thread_scope::thread_scope;

use super::cloud_wait;
use super::frame::Frame;
use super::{Chat, ChatMsg, ChatState, Presentation};

/// The composer's place and the footer slot under it.
pub(super) struct Slot {
    pub composer: AnyWidget,
    pub footer: AnyWidget,
    /// What the empty draft says (the sparkle keeps its dots off the words).
    pub placeholder: &'static str,
    /// The composer's place is the editor of the model's questions (it brings its own surface
    /// and no footer).
    pub editing: bool,
}

pub(super) fn slot(state: &ChatState, w: &Chat, cx: &mut Cx<'_, ChatState>, frame: &Frame) -> Slot {
    let (tokens, thread, chat_strings) = (&frame.tokens, &frame.thread, frame.chat_strings);
    let searching = &frame.searching;
    let mut placeholder = frame.strings.chat.placeholder;
    let editing = w.presentation.focused()
        && !frame.forking
        && frame.provider.is_none()
        && !thread.read_only()
        && frame.run.asking > 0
        && state.editing(frame.run.asking);
    let (composer, footer): (AnyWidget, AnyWidget) = if frame.forking {
        // `bottom_pane_renderable` while `fork_in_progress`
        (
            Padding::new(
                EdgeInsets::only(2, 1, 2, 1),
                Text::new(chat_strings.forking).style(tokens.dim()),
            )
            .into(),
            FooterSlot::replaced(w.ui.clone(), SizedBox::shrink().into()).into(),
        )
    } else if let Some(lock) = &frame.provider {
        let location = (frame.drawn.owner == BackendId::default())
            .then(|| {
                select::<ScreenStates, Option<String>, _>(cx, |states| {
                    states
                        .status
                        .remote
                        .as_ref()
                        .filter(|remote| !remote.local_daemon)
                        .map(|remote| remote.address.clone())
                })
            })
            .flatten();
        (
            provider_error::notice(
                cx,
                chat_strings,
                tokens,
                lock,
                frame.can_continue,
                location.as_deref(),
                &frame.drawn.status.provider_names,
            ),
            FooterSlot::replaced(
                w.ui.clone(),
                provider_error::footer(cx, chat_strings, tokens, frame.can_continue),
            )
            .into(),
        )
    } else if thread.read_only() {
        let base = external_writer::footer(cx, chat_strings, tokens);
        // `⚠ N warnings · f2 to view` at the right of the read-only footer; the
        // composer's footer holds its own.
        let base = if searching.is_none() {
            let data = Theme::of(cx);
            with_warning_notice(
                base,
                frame.drawn.warnings,
                Notice {
                    badge: chat_strings.warning_badge,
                    singular: chat_strings.warning_singular,
                    plural: chat_strings.warning_plural,
                    key: chat_strings.warning_key,
                    view: chat_strings.warning_view,
                    accent: data.warning.clone(),
                    secondary: tokens.dim(),
                    key_style: tokens.bold(),
                },
            )
        } else {
            base
        };
        (
            external_writer::notice(cx, chat_strings, tokens),
            FooterSlot::replaced(w.ui.clone(), base).into(),
        )
    } else if editing && let Some(editor) = state.editor(cx, thread, &w.ui) {
        (
            editor,
            FooterSlot::replaced(w.ui.clone(), SizedBox::shrink().into()).into(),
        )
    } else {
        let edit_queued = !editing
            && !state.banner.quick_menu.get()
            && !state.shortcuts
            && (frame.run.asking > 0
                || !thread.queue().is_empty()
                || !thread.rejected_steers().is_empty());
        let mut composer = Composer::new(w.ui.clone(), state.node.clone())
            .passive(!w.presentation.focused())
            .workspace(w.presentation != Presentation::Solo)
            .draft_keys(DraftKeysConfig {
                banner: state.banner.clone(),
                running: thread.task_running(),
                overlay: state.shortcuts,
                edit_queued,
                on_action: cx.map(|action| match action {
                    DraftAction::Page(pages) => ChatMsg::Page(pages),
                    DraftAction::Beginning => ChatMsg::Beginning,
                    DraftAction::Latest => ChatMsg::Latest,
                    DraftAction::BannerPick(row) => ChatMsg::BannerPick(row),
                    DraftAction::BannerDismiss => ChatMsg::BannerDismiss,
                    DraftAction::EditQueued => ChatMsg::EditQueued,
                    DraftAction::CtrlD => ChatMsg::CtrlD,
                    DraftAction::Shortcuts => ChatMsg::Shortcuts,
                    DraftAction::Agents => ChatMsg::Agents,
                }),
            })
            .on_changed(cx.map(ChatMsg::Changed))
            .on_submitted(cx.map(ChatMsg::Submit))
            .on_picked(cx.map(ChatMsg::Picked))
            // the queue key when it is not Tab (`composer.queue`): Tab is the page's
            .on_queue(cx.send(ChatMsg::QueueDraft))
            .queueing(thread.task_running());
        let closing = select::<ScreenStates, bool, _>(cx, |states| states.chat.facts.shutting_down);
        let held = composer_state(thread, closing);
        match held {
            ComposerState::ParentOwned => composer = composer.worded(Placeholder::ParentOwned),
            ComposerState::ShuttingDown => composer = composer.disabled(Placeholder::ShuttingDown),
            ComposerState::Unavailable => {
                composer = composer.restricted(Restricted::UnavailableThread)
            }
            ComposerState::Open if frame.setting_up => {
                composer = composer.disabled(Placeholder::SetupRunning);
            }
            // a side conversation asks for a follow-up (`set_side_conversation_active`)
            ComposerState::Open if frame.drawn.flags.side_conversation_active => {
                composer = composer.worded(Placeholder::Side);
                placeholder = Placeholder::Side.text(composer_strings::of(cx));
            }
            ComposerState::ReadOnly | ComposerState::Disabled | ComposerState::Open => {}
        }
        if held == ComposerState::Open
            && let Some(mode) = cloud_wait::restricted(&frame.session)
        {
            composer = composer.restricted(mode);
        }
        if held != ComposerState::ShuttingDown && searching.is_some() {
            composer = composer.with_history_field(true);
        }
        let footer: AnyWidget = if held == ComposerState::ShuttingDown {
            // `show_shutdown_in_progress`: the empty hint override takes the footer away
            FooterSlot::replaced(w.ui.clone(), SizedBox::shrink().into()).into()
        } else {
            // the menu of `/presets` takes the hints away (`set_footer_hint_override`);
            // startup confirmation shows the waiting hint while the session starts
            let startup_waiting =
                w.ui.draft.is_confirmed() && frame.session.status == Session::Starting;
            let hint_override = state.banner.quick_menu.get().then(Vec::new).or_else(|| {
                startup_waiting.then(|| {
                    vec![
                        (chat_strings.startup_waiting.to_owned(), String::new()),
                        (
                            chat_strings.startup_cancel_key.to_owned(),
                            chat_strings.startup_cancel.to_owned(),
                        ),
                    ]
                })
            });
            FooterSlot::new(w.ui.clone())
                .shortcuts(state.shortcuts)
                .hint_override(hint_override)
                .search_hooks(
                    state.node.clone(),
                    map_static!(cx, Rc<str> => ChatMsg, ChatMsg::Changed),
                )
                .into()
        };
        let composer = AnyWidget::from(composer);
        let composer = if w.presentation == Presentation::Solo {
            composer
        } else {
            thread_scope(thread.id(), composer)
        };
        (composer, footer)
    };
    Slot {
        composer,
        footer,
        placeholder,
        editing,
    }
}
