//! Terminal effects for the root, delivered through rtwk's binding: the desktop notifications
//! (`tui.notifications`) and the stop for the shell on Ctrl+Z (`tui/job_control.rs`).
//!
//! The oracle stops the process on Ctrl+Z in its event stream, before any view reads the key, so
//! it works in a text field and in a modal alike. rtwk's host stops the app on a Ctrl+Z that
//! nothing took (`stop_on_ctrl_z`), but a text field takes it for its undo, and the host has no
//! hook before the focus tree: so the root has the outermost door of `EditingKeys` that takes it
//! for the app, and every nearer door lets it by (`press::yielding`).

use std::rc::Rc;

use rtwk::binding::{AppBinding, InputListener};
use rtwk::editing::EditingKeys;
use rtwk::focus::KeyPress;
use rtwk::input::InputEvent;
use rtwk::provider::ChangeNotifierProvider;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::screens::chat::{DesktopNotice, NoticeKind};

use crate::keymap::press;
use crate::l10n::{Tables, lang};
use crate::sheets::pets::ambient::TerminalFocus;

#[derive(Clone, Copy)]
struct NotifyTitles {
    turn_complete: &'static str,
    command_approval: &'static str,
    edit_approval: &'static str,
    elicitation: &'static str,
    question: &'static str,
}

const EN: NotifyTitles = NotifyTitles {
    turn_complete: "Agent turn complete",
    command_approval: "Approval requested",
    edit_approval: "Codex wants to edit files",
    elicitation: "Approval requested by a tool",
    question: "Input requested",
};

static TABLES: Tables<NotifyTitles> = Tables::english(&EN);

#[derive(Clone)]
pub(super) struct TerminalEffects {
    pub child: AnyWidget,
    pub notice: Option<Rc<DesktopNotice>>,
    pub always: bool,
}

impl PartialEq for TerminalEffects {
    fn eq(&self, other: &Self) -> bool {
        self.child == other.child
            && self.always == other.always
            && same_notice(&self.notice, &other.notice)
    }
}

fn same_notice(left: &Option<Rc<DesktopNotice>>, right: &Option<Rc<DesktopNotice>>) -> bool {
    match (left, right) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

pub(super) struct TerminalEffectsState {
    focused: Rc<TerminalFocus>,
    titles: &'static NotifyTitles,
}

impl StatefulWidget for TerminalEffects {
    type State = TerminalEffectsState;

    fn create_state(&self) -> Self::State {
        TerminalEffectsState {
            focused: Rc::new(TerminalFocus::new(true)),
            titles: &EN,
        }
    }
}

impl State for TerminalEffectsState {
    type Widget = TerminalEffects;
    type Msg = ();

    fn did_change_dependencies(&mut self, _: &TerminalEffects, cx: &mut Cx<'_, Self>) {
        self.titles = TABLES.pick(lang(cx));
    }

    fn did_update_widget(
        &mut self,
        old: &TerminalEffects,
        w: &TerminalEffects,
        cx: &mut Cx<'_, Self>,
    ) {
        if same_notice(&old.notice, &w.notice) || self.focused.is_focused() && !w.always {
            return;
        }
        if let Some(notice) = &w.notice
            && let Some(binding) = AppBinding::maybe_of(cx)
        {
            let title = match notice.kind {
                NoticeKind::TurnComplete => self.titles.turn_complete,
                NoticeKind::CommandApproval => self.titles.command_approval,
                NoticeKind::EditApproval => self.titles.edit_approval,
                NoticeKind::Elicitation => self.titles.elicitation,
                NoticeKind::Question => self.titles.question,
            };
            binding.notify(title, notice.preview.as_deref().unwrap_or(""));
        }
    }

    fn dispose(&mut self) {
        self.focused.dispose();
    }

    fn update(&mut self, (): (), _w: &TerminalEffects, _cx: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &TerminalEffects, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let provided = ChangeNotifierProvider::value(self.focused.clone()).child(w.child.clone());
        let listener = InputListener::new(provided, focus_listener(self.focused.clone()));
        let binding = AppBinding::maybe_of(cx);
        EditingKeys::new(move |_, key, _| suspends(binding.as_ref(), key), listener).into()
    }
}

fn focus_listener(focused: Rc<TerminalFocus>) -> impl Fn(&InputEvent<'_>) -> bool + 'static {
    move |event| {
        if let InputEvent::Focus(value) = event {
            focused.set_focused(*value);
        }
        false
    }
}

/// Ctrl+Z in a text field: the shell has the terminal until it continues the app (`fg`), the
/// terminal as the app found it (`SuspendContext::suspend`: the alternate screen restored, the
/// inline viewport realigned). The stop runs after the frame the key asked for is drawn, and
/// fails at once while another program has the terminal (the key is dropped).
fn suspends(binding: Option<&AppBinding>, key: &KeyPress) -> bool {
    let Some(binding) = binding.filter(|_| press::is_suspend(key)) else {
        return false;
    };
    drop(binding.suspend_to_shell());
    true
}

impl_widget!(stateful eq TerminalEffects);
