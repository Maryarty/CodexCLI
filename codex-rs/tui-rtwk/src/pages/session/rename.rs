//! `/rename` (oracle `chatwidget/interaction.rs` `show_rename_prompt`; ADR-013: the dialog and
//! what is typed in it are UI state). The page decides here, once: a name given is the thread's
//! name; none shows the name dialog. The dialog is the shared text prompt over the thread's
//! name, with the model's title suggestion put in the field once while the user has not typed.
//!
//! The thread keeps what IO needs (`codex_tui_core::threads::naming`): the title asked for (a
//! request record the dialog reads) and the rename in flight. The dialog holds the queue no more
//! than the oracle's does (`show_rename_prompt` suppresses nothing): a queued `/rename` is
//! reported as a command that opened a dialog, so the queue waits until the page is in front
//! again (`queue::opened_by`, `Edge::Front`).

use std::rc::Rc;

use rtwk::Cx;
use rtwk::overlay::show_dialog;
use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::commands::SlashCommand;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::screens::{ScreenThreadIntent, chat};
use codex_tui_core::threads::naming::Step;
use codex_tui_core::threads::{Ran, ThreadModel};

use super::composer::queue;
use super::session_page::ChatState;
use super::strings;
use crate::app::view::Hs;
use crate::features::prompt::{Suggest, TextPrompt};
use crate::sheets::sheet_options;

/// `/rename [name]` on `thread`, run typed or by the queue (`deferred`). With a name the thread
/// is told it. Without, the title is asked for and the dialog shows over the chat at the bottom
/// like the oracle's pane. What the queue is told of the command: that it opened a dialog, or
/// that it ran.
pub(super) fn run(
    cx: &mut Cx<'_, ChatState>,
    hs: &Hs,
    thread: &ThreadModel,
    name: Option<String>,
    command: SlashCommand,
) -> Option<Ran> {
    let id = thread.id().clone();
    let Some(name) = name else {
        say(cx, hs, &id, chat::ThreadIntent::Naming(Step::Suggest));
        let dialog = RenameDialog {
            thread: id,
            existing: thread.name().unwrap_or_default().to_owned(),
        };
        drop(show_dialog::<(), ChatState>(
            cx,
            move |_| dialog.clone().into(),
            sheet_options(),
        ));
        return Some(queue::opened_by(command));
    };
    say(cx, hs, &id, chat::ThreadIntent::Naming(Step::Rename(name)));
    Some(queue::session_ran(command))
}

fn say<S: 'static>(cx: &mut Cx<'_, S>, hs: &Hs, thread: &ThreadId, intent: chat::ThreadIntent) {
    let intent = ScreenThreadIntent::Chat(intent);
    cx.emit(&hs.thread_screen, (thread.clone(), intent));
}

/// The name dialog of a thread, whose current name (empty: none) fills the field.
#[derive(Clone, Debug, PartialEq)]
struct RenameDialog {
    thread: ThreadId,
    existing: String,
}

impl StatefulWidget for RenameDialog {
    type State = RenameState;

    fn create_state(&self) -> RenameState {
        RenameState { hs: None }
    }
}

impl_widget!(stateful eq RenameDialog);

struct RenameState {
    /// The door to the thread, read from above once the dialog is mounted.
    hs: Option<Rc<Hs>>,
}

impl State for RenameState {
    type Widget = RenameDialog;
    /// The name submitted.
    type Msg = Rc<str>;

    // Not `init_state`: the door is read from above, which is allowed from here on.
    fn did_change_dependencies(&mut self, _: &RenameDialog, cx: &mut Cx<'_, Self>) {
        self.hs.get_or_insert_with(|| read::<Hs, _>(cx));
    }

    /// The prompt closes itself after the submit: the thread hears the name.
    fn update(&mut self, name: Rc<str>, w: &RenameDialog, cx: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(hs) = &self.hs {
            let step = Step::Rename(name.to_string());
            say(cx, hs, &w.thread, chat::ThreadIntent::Naming(step));
        }
        Rebuild::No
    }

    fn build(&self, w: &RenameDialog, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let thread = w.thread.clone();
        let suggest = select::<ThreadModel, Suggest, _>(cx, move |model| {
            if *model.id() != thread {
                return Suggest::Off;
            }
            match model.naming().title().value() {
                Some(title) => Suggest::Ready(title.clone()),
                None => Suggest::Waiting,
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
