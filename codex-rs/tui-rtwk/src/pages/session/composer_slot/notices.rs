//! The notices that stand in the composer's place: the external writer's (read-only, `r` retries,
//! `f` forks) and the provider's lock. Each holds the composer's focus node: the keys that go back
//! to the composer come to it.

use std::rc::Rc;

use rtwk::focus::{Actions, AnyIntent, CallbackAction, Focus, Intent, KeyCombo, Shortcuts};
use rtwk::foundation::ListenableBuilder;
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

/// A key of the external writer's or archived thread's notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadOnlyKey {
    Retry,
    Fork,
    Unarchive,
    Quit,
    Center,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReadOnlyRetryIntent;
impl Intent for ReadOnlyRetryIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReadOnlyForkIntent;
impl Intent for ReadOnlyForkIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReadOnlyUnarchiveIntent;
impl Intent for ReadOnlyUnarchiveIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReadOnlyQuitIntent;
impl Intent for ReadOnlyQuitIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReadOnlyCenterIntent;
impl Intent for ReadOnlyCenterIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProviderNewIntent;
impl Intent for ProviderNewIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProviderContinueIntent;
impl Intent for ProviderContinueIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProviderOthersIntent;
impl Intent for ProviderOthersIntent {}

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
        let ui = w.ui.clone();
        let tap_key = if archived {
            ReadOnlyKey::Unarchive
        } else {
            ReadOnlyKey::Retry
        };
        let retry = cx.callback_with(move |_, _: PointerEvent, cx| {
            let hs = read::<Hs, _>(cx);
            send::read_only(tap_key, &ui, cx, &hs);
            Rebuild::No
        });
        let notice = external_writer::notice(cx, strings, &tokens, archived, retry);
        let keymap = crate::keymap::keymap(cx);
        // the notice stands where the composer stands: it holds the composer's node, so the
        // keys that go back to the composer (a walk of the disclosures ending, a mode leaving)
        // come to it
        let focus = Focus::new(notice)
            .focus_node(w.ui.composer.node.clone())
            .can_request_focus(true)
            .autofocus();
        let mut combos = Vec::new();
        for (id, intent) in [
            (fixed::RETRY_WRITER, AnyIntent::new(ReadOnlyRetryIntent)),
            (fixed::FORK_WRITER, AnyIntent::new(ReadOnlyForkIntent)),
            (fixed::QUIT_READ_ONLY, AnyIntent::new(ReadOnlyQuitIntent)),
            (fixed::ESCAPE, AnyIntent::new(ReadOnlyCenterIntent)),
        ] {
            for press in crate::keymap::presses(&keymap, id) {
                combos.push((KeyCombo::of(press), intent.clone()));
            }
        }
        for spec in ["u", "shift+u"] {
            if let Ok(combo) = KeyCombo::parse(spec) {
                combos.push((combo, AnyIntent::new(ReadOnlyUnarchiveIntent)));
            }
        }
        let shortcuts = Shortcuts::combos(combos, focus)
            .include_repeats(false)
            .debug_label("read-only-notice");
        let on_retry = {
            let ui = w.ui.clone();
            cx.callback_with(move |_, _: ReadOnlyRetryIntent, cx| {
                let hs = read::<Hs, _>(cx);
                send::read_only(ReadOnlyKey::Retry, &ui, cx, &hs);
                Rebuild::No
            })
        };
        let on_fork = {
            let ui = w.ui.clone();
            cx.callback_with(move |_, _: ReadOnlyForkIntent, cx| {
                let hs = read::<Hs, _>(cx);
                send::read_only(ReadOnlyKey::Fork, &ui, cx, &hs);
                Rebuild::No
            })
        };
        let on_unarchive = {
            let ui = w.ui.clone();
            cx.callback_with(move |_, _: ReadOnlyUnarchiveIntent, cx| {
                let hs = read::<Hs, _>(cx);
                send::read_only(ReadOnlyKey::Unarchive, &ui, cx, &hs);
                Rebuild::No
            })
        };
        let on_quit = {
            let ui = w.ui.clone();
            cx.callback_with(move |_, _: ReadOnlyQuitIntent, cx| {
                let hs = read::<Hs, _>(cx);
                send::read_only(ReadOnlyKey::Quit, &ui, cx, &hs);
                Rebuild::No
            })
        };
        let on_center = {
            let ui = w.ui.clone();
            cx.callback_with(move |_, _: ReadOnlyCenterIntent, cx| {
                let hs = read::<Hs, _>(cx);
                send::read_only(ReadOnlyKey::Center, &ui, cx, &hs);
                Rebuild::No
            })
        };
        Actions::new(shortcuts)
            .action(CallbackAction::new(on_retry).enabled(!archived))
            .action(CallbackAction::new(on_fork).enabled(!archived))
            .action(CallbackAction::new(on_unarchive).enabled(archived))
            .action(CallbackAction::new(on_quit))
            .action(CallbackAction::new(on_center))
            .into()
    }
}

// ------------------------------------------------------------------ provider lock --

/// The provider's lock of the thread in the composer's place (`footer` false) or as its footer.
pub(super) fn lock_notice(cx: &mut Cx<'_>, ui: &Rc<ThreadUi>, footer: bool) -> AnyWidget {
    let (lock, id, can_continue) = select::<ThreadModel, _, _>(cx, |thread| {
        (
            lock_of(thread),
            thread.id().clone(),
            thread.screen_slots().chat.path.is_some(),
        )
    });
    let Some(lock) = lock else {
        return SizedBox::shrink().into();
    };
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
        can_continue,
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
        if w.footer {
            let tap = |key: LockKey| {
                let ui = w.ui.clone();
                cx.callback_with(move |_, _: PointerEvent, cx| {
                    let hs = read::<Hs, _>(cx);
                    send::lock(key, &ui, cx, &hs);
                    Rebuild::No
                })
            };
            let on_continue = tap(LockKey::Continue);
            let on_new = tap(LockKey::New);
            let on_center = tap(LockKey::Center);
            let on_others = tap(LockKey::Others);
            let ui = w.ui.clone();
            let can_continue = w.can_continue;
            return ListenableBuilder::new(w.ui.composer.vim.listenable(), move |_, _| {
                let show_center =
                    crate::pages::session::composer::edit_keys::agents_key_available(
                        &ui.composer,
                        &keymap,
                    );
                provider_error::footer(strings, &tokens, can_continue, show_center, |key| match key
                {
                    LockKey::Continue => on_continue.clone(),
                    LockKey::New => on_new.clone(),
                    LockKey::Center => on_center.clone(),
                    LockKey::Others => on_others.clone(),
                })
            })
            .into();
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
        let focus = Focus::new(notice)
            .focus_node(w.ui.composer.node.clone())
            .can_request_focus(true)
            .autofocus();
        let mut combos = Vec::new();
        for (id, intent) in [
            (fixed::PROVIDER_NEW, AnyIntent::new(ProviderNewIntent)),
            (
                fixed::PROVIDER_CONTINUE,
                AnyIntent::new(ProviderContinueIntent),
            ),
            (fixed::ESCAPE, AnyIntent::new(ProviderOthersIntent)),
        ] {
            for press in crate::keymap::presses(&keymap, id) {
                combos.push((KeyCombo::of(press), intent.clone()));
            }
        }
        let shortcuts = Shortcuts::combos(combos, focus)
            .include_repeats(false)
            .debug_label("provider-lock");
        let on_new = {
            let ui = w.ui.clone();
            cx.callback_with(move |_, _: ProviderNewIntent, cx| {
                let hs = read::<Hs, _>(cx);
                send::lock(LockKey::New, &ui, cx, &hs);
                Rebuild::No
            })
        };
        let on_continue = {
            let ui = w.ui.clone();
            cx.callback_with(move |_, _: ProviderContinueIntent, cx| {
                let hs = read::<Hs, _>(cx);
                send::lock(LockKey::Continue, &ui, cx, &hs);
                Rebuild::No
            })
        };
        let on_others = {
            let ui = w.ui.clone();
            cx.callback_with(move |_, _: ProviderOthersIntent, cx| {
                let hs = read::<Hs, _>(cx);
                send::lock(LockKey::Others, &ui, cx, &hs);
                Rebuild::No
            })
        };
        Actions::new(shortcuts)
            .action(CallbackAction::new(on_new))
            .action(CallbackAction::new(on_continue).enabled(w.can_continue))
            .action(CallbackAction::new(on_others))
            .into()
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
