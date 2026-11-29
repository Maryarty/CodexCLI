//! The `/rename` dialog (oracle `chatwidget/interaction.rs` `show_rename_prompt`; ADR-013: the
//! dialog and what is typed in it are UI state). The shared text prompt over the thread's name: in
//! Flutter a `TextField` sheet with a `FutureBuilder` for the model's title suggestion, which the
//! prompt puts in the field once, while the user has not typed. The thread keeps what IO needs
//! (`codex_tui_core::threads::naming`): the dialog tells it when it is open (the queue waits and
//! the title is asked for), when it is gone, and the name chosen; the suggestion is read from the
//! thread.

use std::rc::Rc;

use rtwk::Cx;
use rtwk::overlay::show_dialog;
use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::commands::SlashCommand;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::screens::{ScreenThreadIntent, chat};
use codex_tui_core::threads::naming::{Step, Suggestion};
use codex_tui_core::threads::{Ran, ThreadModel};

use super::strings;
use crate::app::view::Hs;
use crate::features::prompt::{Suggest, TextPrompt};
use crate::sheets::sheet_options;

/// A bare `/rename`: shows the name prompt of `thread` over the chat, at the bottom like the
/// oracle's pane. The queue waits until the prompt is gone (the thread hears of it once it is
/// mounted, so the line says so now).
pub(super) fn open<S: 'static>(
    cx: &mut Cx<'_, S>,
    thread: &ThreadModel,
    command: SlashCommand,
) -> Ran {
    let dialog = RenameDialog {
        thread: thread.id().clone(),
        existing: thread.name().unwrap_or_default().to_owned(),
    };
    drop(show_dialog::<(), S>(
        cx,
        move |_| dialog.clone().into(),
        sheet_options(),
    ));
    super::composer::queue::opened_by(command)
}

/// The name prompt of a thread, whose current name (empty: none) fills the field.
#[derive(Clone, Debug, PartialEq)]
struct RenameDialog {
    thread: ThreadId,
    existing: String,
}

impl StatefulWidget for RenameDialog {
    type State = RenameState;

    fn create_state(&self) -> RenameState {
        RenameState { opened: None }
    }
}

impl_widget!(stateful eq RenameDialog);

struct RenameState {
    /// The door to the app and the thread told of this dialog, kept from the mount: the
    /// unmounting element cannot read them (`dispose_with`).
    opened: Option<(Rc<Hs>, ThreadId)>,
}

impl RenameState {
    fn say(&self, cx: &mut Cx<'_, Self>, step: Step) {
        if let Some((hs, thread)) = &self.opened {
            let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::Naming(step));
            cx.emit(&hs.thread_screen, (thread.clone(), intent));
        }
    }
}

impl State for RenameState {
    type Widget = RenameDialog;
    /// The name submitted.
    type Msg = Rc<str>;

    // Not `init_state`: the door is read from above, which is allowed from here on.
    fn did_change_dependencies(&mut self, w: &RenameDialog, cx: &mut Cx<'_, Self>) {
        if self.opened.is_none() {
            self.opened = Some((read::<Hs, _>(cx), w.thread.clone()));
            self.say(cx, Step::Open);
        }
    }

    /// The prompt closes itself after the submit: the thread hears the name, then that it is gone.
    fn update(&mut self, name: Rc<str>, _: &RenameDialog, cx: &mut Cx<'_, Self>) -> Rebuild {
        self.say(cx, Step::Rename(name.to_string()));
        Rebuild::No
    }

    fn dispose_with(&mut self, cx: &mut Cx<'_, Self>) {
        self.say(cx, Step::Close);
    }

    fn build(&self, w: &RenameDialog, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let thread = w.thread.clone();
        let suggest = select::<ThreadModel, Suggest, _>(cx, move |model| {
            if *model.id() != thread {
                return Suggest::Off;
            }
            match model.naming().suggestion() {
                Suggestion::Waiting => Suggest::Waiting,
                Suggestion::Said(title) => Suggest::Ready(title.clone()),
            }
        });
        let words = strings::of(cx);
        let title = if w.existing.is_empty() {
            words.name_prompt
        } else {
            words.rename_prompt
        };
        TextPrompt::new(
            title,
            words.name_placeholder,
            w.existing.clone(),
            suggest,
            cx.map(std::convert::identity),
        )
        .into()
    }
}
