//! The thread's name and `/rename` (oracle `chatwidget/interaction.rs` `show_rename_prompt`,
//! `app/thread_title.rs`). The name is a fact of the conversation, so the thread keeps it, not a
//! screen. ADR-013: the dialog, its field and its words are the UI's (`pages/session/rename`);
//! the thread keeps what IO needs of them: the title the model suggested for the newest ask (a
//! request record, `Remote`, under its ask number) and the rename in flight (only the newest
//! rename names the thread). What waits for the dialog is not here: a queued `/rename` holds the
//! queue as every queued modal does (`queue::ModalKind::Rename`).
//!
//! The one writer is `threads::apply`: the chat's event door carries the server's name
//! (`chat::ThreadEv::Metadata`, `Name`: taken here before the screen sees them) and the chat's
//! intent door carries the typed `Step`s; the RPC is `thread/name/set` (`chat::Command::Rename`).

pub mod title;

use super::{Failure, ThreadEv, ThreadFx, ThreadModel};
use crate::features::Remote;
use crate::rpc::RpcError;
use crate::screens::{ScreenThreadEv, ScreenThreadIntent, chat};

/// What the thread is told of naming.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// The name dialog is about to show: the model is asked for a title.
    Suggest,
    /// The name chosen (`/rename <name>`, the dialog's Enter): the server is told.
    Rename(String),
    /// The model's title for the ask of `epoch`; none when nothing came out of it.
    Suggested { epoch: u64, title: Option<String> },
}

/// The thread's name and what naming it keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Naming {
    name: Option<String>,
    /// The newest ask for a title: an answer to an earlier one is not for this one.
    epoch: u64,
    /// The title of the newest ask: loading until the model answers, then the title or none.
    title: Remote<Option<String>>,
    /// The renames asked so far: only the newest one names the thread.
    requests: u64,
}

impl Default for Naming {
    fn default() -> Self {
        Self {
            name: None,
            epoch: 0,
            title: Remote::loading(),
            requests: 0,
        }
    }
}

impl Naming {
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The newest ask for a title (the title the app asks for is told it).
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The title the model suggested for the newest ask.
    pub fn title(&self) -> &Remote<Option<String>> {
        &self.title
    }
}

/// `normalize_thread_name`: the trimmed name, none when nothing is left.
pub fn normalize(name: &str) -> Option<String> {
    Some(name.trim().to_owned()).filter(|name| !name.is_empty())
}

/// The names the server says: the thread's opening and `thread/name/updated`.
pub(super) fn observe(model: &mut ThreadModel, ev: &ThreadEv) {
    if let ThreadEv::Screen(ScreenThreadEv::Chat(
        chat::ThreadEv::Metadata { name, .. } | chat::ThreadEv::Name(name),
    )) = ev
    {
        model.core.naming.name.clone_from(name);
    }
}

/// The naming steps of the chat's intents; the caller receives every other intent untouched
/// (ADR-012). A title is asked for wherever another process writes the thread; a rename is the
/// writer's.
pub(super) fn take(
    model: &mut ThreadModel,
    intent: ScreenThreadIntent,
    fx: &mut ThreadFx<'_>,
) -> Result<(), ScreenThreadIntent> {
    let ScreenThreadIntent::Chat(chat::ThreadIntent::Naming(step)) = intent else {
        return Err(intent);
    };
    if model.has_writer() || !matches!(step, Step::Rename(_)) {
        apply(model, step, fx);
    }
    Ok(())
}

fn apply(model: &mut ThreadModel, step: Step, fx: &mut ThreadFx<'_>) {
    let naming = &mut model.core.naming;
    match step {
        Step::Suggest => {
            naming.epoch += 1;
            naming.title = Remote::loading();
        }
        Step::Suggested { epoch, title } => {
            if epoch == naming.epoch {
                naming.title = Remote::Ready(title);
            }
        }
        Step::Rename(name) => {
            let Some(name) = normalize(&name) else {
                return;
            };
            naming.requests += 1;
            let ctx = chat::Ctx::Rename {
                request: naming.requests,
                name: name.clone(),
            };
            fx.request(ctx, chat::Command::Rename(name));
        }
    }
}

/// `thread/name/set` was answered: the thread has the name when the server took it and no newer
/// rename was asked since; a refusal is the thread's failure. The one place the reply is read.
pub(super) fn answered(
    model: &mut ThreadModel,
    request: u64,
    name: String,
    result: Result<(), RpcError>,
) {
    let naming = &mut model.core.naming;
    match result {
        Ok(()) if naming.requests == request => naming.name = Some(name),
        Ok(()) => {}
        Err(error) => model.core.last_error = Some(Failure::from(error)),
    }
}
