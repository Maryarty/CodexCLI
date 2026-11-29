//! The thread's name and `/rename` (oracle `chatwidget/interaction.rs` `show_rename_prompt`,
//! `app/thread_title.rs`). The name is a fact of the conversation, so the thread keeps it, not a
//! screen. ADR-013: the dialog, its field and its words are the UI's (`pages/session/rename`);
//! the thread keeps what IO needs of them: that a name prompt is open (the queue waits), the
//! title the model suggested for the newest prompt, and the rename in flight (the queue waits for
//! the server to say the name; only the newest rename names the thread).
//!
//! The one writer is `threads::apply`: the chat's event door carries the server's name
//! (`chat::ThreadEv::Metadata`, `Name`: taken here before the screen sees them) and the chat's
//! intent door carries the typed `Step`s; the RPC is `thread/name/set` (`chat::Command::Rename`).

pub mod title;

use super::{Failure, ThreadEv, ThreadFx, ThreadModel};
use crate::rpc::RpcError;
use crate::screens::{ScreenThreadEv, ScreenThreadIntent, chat};

/// What the thread is told of naming.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// A name prompt opened: it holds the queue and the model is asked for a title.
    Open,
    /// A name prompt closed, submitted or not.
    Close,
    /// The name chosen (`/rename <name>`, a prompt's Enter): the server is told.
    Rename(String),
    /// The model's title for the prompt of `epoch`; none when nothing came out of it.
    Suggested { epoch: u64, title: Option<String> },
}

/// What the newest prompt shows of its title suggestion.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Suggestion {
    /// The model has not answered.
    #[default]
    Waiting,
    /// The answer: the title, or nothing.
    Said(Option<String>),
}

/// The thread's name and what naming it keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Naming {
    name: Option<String>,
    /// The name prompts that are open: while there is one the queue waits.
    prompts: u32,
    /// The newest prompt: a title asked for an earlier one is not for this one.
    epoch: u64,
    suggestion: Suggestion,
    /// The rename a prompt submitted: the queue waits until the server says its name or answers.
    awaited: Option<(u64, String)>,
    /// The renames asked so far: only the newest one names the thread.
    requests: u64,
}

impl Naming {
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn holds_queue(&self) -> bool {
        self.prompts > 0 || self.awaited.is_some()
    }

    /// The newest prompt (the title the app asks for is told it).
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn suggestion(&self) -> &Suggestion {
        &self.suggestion
    }
}

/// `normalize_thread_name`: the trimmed name, none when nothing is left.
pub fn normalize(name: &str) -> Option<String> {
    Some(name.trim().to_owned()).filter(|name| !name.is_empty())
}

/// The names the server says: the thread's opening and `thread/name/updated`. The server saying
/// the name a prompt submitted is the end of the queue's wait for it.
pub(super) fn observe(model: &mut ThreadModel, ev: &ThreadEv) {
    let ThreadEv::Screen(ScreenThreadEv::Chat(ev)) = ev else {
        return;
    };
    let naming = &mut model.core.naming;
    match ev {
        chat::ThreadEv::Metadata { name, .. } => naming.name.clone_from(name),
        chat::ThreadEv::Name(name) => {
            naming
                .awaited
                .take_if(|(_, asked)| Some(asked.as_str()) == name.as_deref());
            naming.name.clone_from(name);
        }
        _ => {}
    }
}

/// The transport is gone: what was asked of it will not be answered.
pub(super) fn connection_lost(model: &mut ThreadModel) {
    model.core.naming.awaited = None;
}

/// The naming steps of the chat's intents; the caller receives every other intent untouched
/// (ADR-012). A prompt that comes and goes lets the queue go even where another process writes
/// the thread; a rename is the writer's.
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
        Step::Open => {
            naming.prompts += 1;
            naming.epoch += 1;
            naming.suggestion = Suggestion::Waiting;
        }
        Step::Close => naming.prompts = naming.prompts.saturating_sub(1),
        Step::Suggested { epoch, title } => {
            if naming.prompts > 0 && epoch == naming.epoch {
                naming.suggestion = Suggestion::Said(title);
            }
        }
        Step::Rename(name) => {
            let Some(name) = normalize(&name) else {
                return;
            };
            naming.requests += 1;
            let request = naming.requests;
            if naming.prompts > 0 {
                naming.awaited = Some((request, name.clone()));
            }
            let ctx = chat::Ctx::Rename {
                request,
                name: name.clone(),
            };
            fx.request(ctx, chat::Command::Rename(name));
        }
    }
}

/// `thread/name/set` was answered: the queue stops waiting for it, and the thread has the name
/// when the server took it and no newer rename was asked since; a refusal is the thread's failure.
pub(super) fn answered(
    model: &mut ThreadModel,
    request: u64,
    name: String,
    result: Result<(), RpcError>,
) {
    let naming = &mut model.core.naming;
    naming.awaited.take_if(|(asked, _)| *asked == request);
    match result {
        Ok(()) if naming.requests == request => naming.name = Some(name),
        Ok(()) => {}
        Err(error) => model.core.last_error = Some(Failure::from(error)),
    }
}
