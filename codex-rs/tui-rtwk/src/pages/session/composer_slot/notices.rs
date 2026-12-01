//! The notices that stand in the composer's place: the external writer's (read-only, `r` retries,
//! `f` forks) and the provider's lock. Each holds the composer's focus node: the keys that go back
//! to the composer come to it.

use std::rc::Rc;

use rtwk::focus::Focus;
use rtwk::gestures::PointerEvent;
use rtwk::layout::SizedBox;
use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::ids::BackendId;
use codex_tui_core::keymap::fixed;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::chat::ModelProviderName;
use codex_tui_core::threads::ThreadModel;

use crate::app::theme::Tokens;
use crate::app::view::Hs;
use crate::pages::session::external_writer;
use crate::pages::session::live::provider_error::{self, Lock, LockKey};
use crate::pages::session::strings as chat_strings;
use crate::pages::session::thread_ui::ThreadUi;

use super::{lock_of, send};

/// A key of the external writer's notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadOnlyKey {
    Retry,
    Fork,
    Quit,
    Center,
}

// ------------------------------------------------------------- read-only notice --

/// The external writer's notice in the composer's place, or its footer: it takes its keys itself.
#[derive(Clone)]
pub(super) struct ReadOnlyNotice {
    pub ui: Rc<ThreadUi>,
    pub footer: bool,
}

impl PartialEq for ReadOnlyNotice {
    fn eq(&self, other: &ReadOnlyNotice) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.footer == other.footer
    }
}

pub(super) struct ReadOnlyNoticeState;

impl StatefulWidget for ReadOnlyNotice {
    type State = ReadOnlyNoticeState;
    fn create_state(&self) -> ReadOnlyNoticeState {
        ReadOnlyNoticeState
    }
}

impl_widget!(stateful eq ReadOnlyNotice);

impl State for ReadOnlyNoticeState {
    type Widget = ReadOnlyNotice;
    type Msg = ();

    fn update(&mut self, (): (), _: &ReadOnlyNotice, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &ReadOnlyNotice, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (strings, tokens) = (chat_strings::of(cx), Tokens::of(cx));
        let archived = select::<ThreadModel, bool, _>(cx, ThreadModel::archived);
        if w.footer {
            return external_writer::footer(cx, strings, &tokens, archived);
        }
        let key = |cx: &Cx<'_, Self>, key: ReadOnlyKey| {
            let ui = w.ui.clone();
            cx.callback_with(move |_, (): (), cx| {
                let hs = read::<Hs, _>(cx);
                send::read_only(key, &ui, cx, &hs);
                Rebuild::No
            })
        };
        let ui = w.ui.clone();
        let retry = cx.callback_with(move |_, _: PointerEvent, cx| {
            let hs = read::<Hs, _>(cx);
            send::read_only(ReadOnlyKey::Retry, &ui, cx, &hs);
            Rebuild::No
        });
        let notice = external_writer::notice(cx, strings, &tokens, archived, retry);
        let keymap = crate::keymap::keymap(cx);
        // the notice stands where the composer stands: it holds the composer's node, so the
        // keys that go back to the composer (a walk of the disclosures ending, a mode leaving)
        // come to it
        let mut focus = Focus::new(notice)
            .focus_node(w.ui.composer.node.clone())
            .can_request_focus(true)
            .autofocus();
        for (id, which) in [
            (fixed::RETRY_WRITER, ReadOnlyKey::Retry),
            (fixed::FORK_WRITER, ReadOnlyKey::Fork),
            (fixed::QUIT_READ_ONLY, ReadOnlyKey::Quit),
            (fixed::ESCAPE, ReadOnlyKey::Center),
        ] {
            for press in crate::keymap::presses(&keymap, id) {
                focus = focus.bind(press, key(cx, which));
            }
        }
        focus.into()
    }
}

// ------------------------------------------------------------------ provider lock --

/// The provider's lock of the thread in the composer's place (`footer` false) or as its footer.
pub(super) fn lock_notice(cx: &mut Cx<'_>, ui: &Rc<ThreadUi>, footer: bool) -> AnyWidget {
    let thread = read::<ThreadModel, _>(cx);
    let Some(lock) = lock_of(&thread) else {
        return SizedBox::shrink().into();
    };
    let id = thread.id().clone();
    let (owner, names, address) = select::<
        ScreenStates,
        (BackendId, Vec<ModelProviderName>, Option<String>),
        _,
    >(cx, move |states| {
        let remote = states
            .status
            .remote
            .as_ref()
            .filter(|remote| !remote.local_daemon)
            .map(|remote| remote.address.clone());
        (
            states.agents.owner_of(id.as_str()),
            states.chat.status.provider_names.clone(),
            remote,
        )
    });
    ProviderLock {
        ui: ui.clone(),
        lock,
        can_continue: thread.screen_slots().chat.path.is_some(),
        location: address.filter(|_| owner == BackendId::default()),
        names,
        footer,
    }
    .into()
}

/// The provider's lock in the composer's place (or its footer): `c` continues in a new chat, `n`
/// starts one, Esc and the rest open the resume picker.
#[derive(Clone)]
pub(super) struct ProviderLock {
    pub ui: Rc<ThreadUi>,
    pub lock: Lock,
    pub can_continue: bool,
    pub location: Option<String>,
    pub names: Vec<ModelProviderName>,
    pub footer: bool,
}

impl PartialEq for ProviderLock {
    fn eq(&self, other: &ProviderLock) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.lock == other.lock
            && self.can_continue == other.can_continue
            && self.location == other.location
            && self.names == other.names
            && self.footer == other.footer
    }
}

pub(super) struct ProviderLockState;

impl StatefulWidget for ProviderLock {
    type State = ProviderLockState;
    fn create_state(&self) -> ProviderLockState {
        ProviderLockState
    }
}

impl_widget!(stateful eq ProviderLock);

impl State for ProviderLockState {
    type Widget = ProviderLock;
    type Msg = ();

    fn update(&mut self, (): (), _: &ProviderLock, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &ProviderLock, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (strings, tokens) = (chat_strings::of(cx), Tokens::of(cx));
        let keymap = crate::keymap::keymap(cx);
        let show_center =
            crate::pages::session::composer::edit_keys::agents_key_available(&w.ui.composer, &keymap);
        let ui = w.ui.clone();
        let sends = move |cx: &Cx<'_, Self>, key: LockKey| {
            let ui = ui.clone();
            cx.callback_with(move |_, (): (), cx| {
                let hs = read::<Hs, _>(cx);
                send::lock(key, &ui, cx, &hs);
                Rebuild::No
            })
        };
        if w.footer {
            return provider_error::footer(strings, &tokens, w.can_continue, show_center, |key| {
                let tap = sends(cx, key);
                cx.callback_with(move |_, _: PointerEvent, cx| {
                    cx.emit(&tap, ());
                    Rebuild::No
                })
            });
        }
        let notice = provider_error::notice(
            cx,
            strings,
            &tokens,
            &w.lock,
            w.can_continue,
            w.location.as_deref(),
            &w.names,
        );
        // the notice stands where the composer stands: it holds the composer's node, so the
        // keys that go back to the composer (a walk of the disclosures ending, a mode leaving)
        // come to it
        let mut focus = Focus::new(notice)
            .focus_node(w.ui.composer.node.clone())
            .can_request_focus(true)
            .autofocus();
        for (press, key) in provider_error::keys(&keymap, w.can_continue, show_center) {
            focus = focus.bind(press, sends(cx, key));
        }
        for press in crate::keymap::presses(&keymap, fixed::ESCAPE) {
            focus = focus.bind(press, sends(cx, LockKey::Others));
        }
        focus.into()
    }
}

/// Footer hint overrides when the composer is standing: presets overlay, failed `/new` draft
/// return, or confirmed startup draft waiting for the first session.
pub(super) fn composer_hint_override(
    strings: &chat_strings::Strings,
    presets: bool,
    new_failed: bool,
    startup_waiting: bool,
) -> Option<Vec<(String, String)>> {
    presets
        .then(Vec::new)
        .or_else(|| {
            new_failed.then(|| {
                vec![(
                    strings.new_session_failed.to_owned(),
                    strings.cloud_failed_action.to_owned(),
                )]
            })
        })
        .or_else(|| {
            startup_waiting.then(|| {
                vec![
                    (strings.startup_waiting.to_owned(), String::new()),
                    (
                        strings.startup_cancel_key.to_owned(),
                        strings.startup_cancel.to_owned(),
                    ),
                ]
            })
        })
}
