//! `/rename` as a feature slice (ADR-012; oracle `chatwidget/interaction.rs` `show_rename_prompt`,
//! `app/thread_title.rs` `suggest_thread_name`). `/rename <name>` renames the thread; a bare
//! `/rename` checks that it can be renamed and says it wants the name prompt (`Wish`, prefilled
//! with the thread's name), whose UI half (`src/features/rename/`) raises `Interest` while it is
//! open: the title the model suggests (`title`, one structured turn) is asked for then, and kept
//! for the prompt to put in the field. The thread's queue waits while the prompt is open and,
//! once it submitted, until the server says the name. The rename is the feature's RPC
//! (`thread/name/set`); a refusal is the thread's last failure, set by the framework
//! (`threads::feature_reply`). `/new <name>` reaches it as `/rename <name>` typed in the new thread.
//!
//! What is kept is what IO needs: the title asked for (by prompt) and, per thread, whether a
//! prompt holds the queue and the rename in flight (only the latest one names the thread).

pub mod title;

use codex_app_server_protocol::{
    ClientRequest, RequestId, ThreadSetNameParams, ThreadSetNameResponse,
};

use super::{
    AppCx, Remote, Slash, StructuredFailure, StructuredKind, StructuredTurn, ThreadCx, ThreadView,
};
use crate::commands::SlashCommand;
use crate::ids::ThreadId;
use crate::rpc::RpcError;
use crate::threads::{Item, MessagePhase, Tone};
use codex_protocol::openai_models::ReasoningEffort;
use title::Said;

/// Which prompt or request an answer belongs to.
pub type Gen = u64;

/// The marker type of the feature.
pub struct Rename;

/// What `thread/name/set` answers: nothing the feature reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ack;

crate::rpc_list! {
    /// The one ask: `thread/name/set` of the thread the ask is about.
    pub enum Command => Ack, request thread: &ThreadId;
    SetName(String), Self::SetName(name)
        => ThreadSetName(ThreadSetNameParams { thread_id: thread.to_string(), name: name.clone() })
        -> ThreadSetNameResponse, |_| Ack;
}

/// The name the user submitted in prompt `generation` of `thread`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intent {
    pub thread: ThreadId,
    pub generation: Gen,
    pub name: String,
}

/// What is asked of one thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadIntent {
    /// Prompt `Gen` is open: it owns the queue until it closes or submits.
    Prompt(Gen),
    /// Prompt `Gen` closed unanswered.
    Closed(Gen),
    /// Rename the thread; `prompt` is the prompt that submitted the name.
    Rename { name: String, prompt: Option<Gen> },
}

/// What an ask was for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ctx {
    /// One rename, by its number in the thread.
    SetName(Gen),
    /// The title asked for prompt `Gen`: the answer of a prompt that was closed and opened again
    /// belongs to the earlier ask and is dropped.
    Title(Gen),
}

/// What `/rename` says in the transcript; all of them are errors in the oracle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// `Session is still starting; try /rename again in a moment.`
    SessionStarting,
    /// `Side conversations cannot be renamed.` (`ensure_thread_rename_allowed`)
    SideRename,
    /// `Thread name cannot be empty.` (a submitted prompt)
    NameEmpty,
}

/// The name prompt of `thread`, shown once: `Rename thread` over a thread that has a name, `Name
/// thread` over one that has none (`existing`, empty then).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wish {
    pub generation: Gen,
    pub existing: String,
}

/// A name prompt is open: its title suggestion is asked for and kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interest {
    pub thread: ThreadId,
    pub generation: Gen,
}

/// The title asked for the prompt that is open: a request record (none when nothing came out).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    prompts: Gen,
    title: Option<(Gen, Remote<Option<String>>)>,
}

impl State {
    /// What is known of the suggestion for prompt `generation`: none when it was not asked for.
    pub fn title(&self, generation: Gen) -> Option<&Remote<Option<String>>> {
        let (asked, title) = self.title.as_ref()?;
        (*asked == generation).then_some(title)
    }
}

/// What the rename keeps of one thread: a rename is `(request, name)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadPart {
    prompt: Option<Gen>,
    /// The one a prompt submitted: the queue waits until the server says its name or answers.
    awaited: Option<(Gen, String)>,
    /// The latest one asked, until it is answered: only it names the thread.
    latest: Option<(Gen, String)>,
    requests: Gen,
}

impl ThreadPart {
    pub(crate) fn holds_queue(&self) -> bool {
        self.prompt.is_some() || self.awaited.is_some()
    }

    /// The server said the thread's name: true when it is the one the queue waited for.
    pub(crate) fn name_updated(&mut self, name: Option<&str>) -> bool {
        let said = self
            .awaited
            .as_ref()
            .is_some_and(|(_, asked)| Some(asked.as_str()) == name);
        if said {
            self.awaited = None;
        }
        said
    }

    /// Only the submitted RPC depends on the transport.
    pub(crate) fn connection_lost(&mut self) {
        self.awaited = None;
        self.latest = None;
    }
}

/// The thread's name, when it has one.
pub fn name<'a>(thread: ThreadView<'a>) -> Option<&'a str> {
    thread.slots().chat.name.as_deref()
}

/// `normalize_thread_name`: the trimmed name, none when nothing is left.
pub fn normalize_thread_name(name: &str) -> Option<String> {
    Some(name.trim().to_owned()).filter(|name| !name.is_empty())
}

/// `ensure_thread_rename_allowed`: a side conversation cannot be renamed.
fn blocked(cx: &AppCx<'_>) -> bool {
    cx.view().screens().chat.flags.side_conversation_active
}

/// A bare `/rename`: the thread's queue waits and the prompt is wished, prefilled with its name.
fn open(state: &mut State, cx: &mut AppCx<'_>, source: Option<ThreadId>) {
    let Some(thread) = source.filter(|id| cx.view().thread(id).is_some()) else {
        return cx.note(None, Note::SessionStarting);
    };
    if blocked(cx) {
        return cx.note(Some(thread), Note::SideRename);
    }
    let existing = cx.view().thread(&thread).and_then(name);
    let existing = existing.map(str::to_owned).unwrap_or_default();
    state.prompts += 1;
    let generation = state.prompts;
    cx.thread(&thread, ThreadIntent::Prompt(generation));
    cx.wish(
        thread,
        Wish {
            generation,
            existing,
        },
    );
}

/// The thread is renamed; an empty name is the error line.
fn rename(cx: &mut AppCx<'_>, thread: ThreadId, name: &str, prompt: Option<Gen>) {
    match normalize_thread_name(name) {
        None => cx.note(Some(thread), Note::NameEmpty),
        Some(_) if blocked(cx) => cx.note(Some(thread), Note::SideRename),
        Some(name) => cx.thread(&thread, ThreadIntent::Rename { name, prompt }),
    }
}

/// `generate_thread_title` for a rename suggestion: the structured turn that names `thread` from
/// its recent messages. None where the oracle suggests nothing: a conversation of a cloud
/// backend (the server owns its settings), or one with no message to name it by. The title
/// model is asked for (with a low effort) when the account is a ChatGPT one on the OpenAI
/// provider and the catalog has it; else the thread's own model answers.
fn suggestion(cx: &AppCx<'_>, thread: &ThreadId) -> Option<StructuredTurn> {
    let view = cx.view();
    let agents = &view.screens().agents;
    if agents.is_cloud(agents.owner_of(thread.as_str())) {
        return None;
    }
    let held = view.thread(thread)?;
    let entries: Vec<(String, Option<bool>)> = held
        .core()
        .transcript()
        .iter()
        .filter_map(|(_, item)| match item {
            Item::User(prompt) => Some((prompt.shown().text.into_owned(), None)),
            Item::Agent { text, phase, .. } => {
                Some((text.clone(), Some(*phase == Some(MessagePhase::Commentary))))
            }
            _ => None,
        })
        .collect();
    let conversation =
        title::recent_conversation(entries.iter().map(|(text, commentary)| match commentary {
            None => Said::User(text),
            Some(commentary) => Said::Assistant {
                text,
                commentary: *commentary,
            },
        }))?;
    let provider = held.slots().chat.provider.as_deref();
    let provider = provider.or(view.screens().chat.status.provider.as_deref());
    let account = view.facts().status();
    let luna = provider == Some("openai")
        && account.has_chatgpt_account()
        && account
            .catalog
            .iter()
            .any(|model| model.model == title::MODEL);
    Some(StructuredTurn {
        kind: StructuredKind::Title,
        source: thread.clone(),
        model: luna.then(|| title::MODEL.to_owned()),
        effort: luna.then_some(ReasoningEffort::Low),
        prompt: title::suggestion_prompt(&conversation),
        schema: title::output_schema(),
    })
}

feature! {
    impl Feature for Rename {
        const NAME: &'static str = "rename";
        const RUNS: &'static [SlashCommand] = &[SlashCommand::Rename];
        type State = State;
        type ThreadPart = ThreadPart;
        type Intent = Intent;
        type ThreadIntent = ThreadIntent;
        type Command = Command;
        type Reply = Ack;
        type Ctx = Ctx;
        type Note = Note;
        type Wish = Wish;
        type Interest = Interest;
        {
            /// `/rename` and `/rename <name>`.
            fn slash(state: &mut State, slash: Slash, cx: &mut AppCx<'_>) {
                let source = slash.source.clone();
                match (slash.into_args(), source) {
                    (None, source) => open(state, cx, source),
                    (Some(name), Some(thread)) => rename(cx, thread, &name, None),
                    (Some(_), None) => {}
                }
            }

            /// The name prompt submitted.
            fn intent(_state: &mut State, intent: Intent, cx: &mut AppCx<'_>) {
                rename(cx, intent.thread, &intent.name, Some(intent.generation));
            }

            /// The model's answer to the prompt's ask: the title it generated, none when the
            /// answer is not one; kept for the prompt that waits for it.
            fn structured_done(
                state: &mut State,
                ctx: Ctx,
                result: Result<String, StructuredFailure>,
                _cx: &mut AppCx<'_>,
            ) {
                if let Ctx::Title(at) = ctx
                    && let Some((current, slot)) = &mut state.title
                    && *current == at
                {
                    *slot = Remote::Ready(result.ok().as_deref().and_then(title::parse));
                }
            }

            /// A name prompt is open: the model is asked for a title from the thread's
            /// conversation, once; the one that closes forgets it and lets the queue go.
            fn on_interest(state: &mut State, interest: &Interest, open: bool, cx: &mut AppCx<'_>) {
                let Interest { thread, generation } = interest;
                if !open {
                    if state.title(*generation).is_some() {
                        state.title = None;
                    }
                    return cx.thread(thread, ThreadIntent::Closed(*generation));
                }
                let asked = match suggestion(cx, thread) {
                    Some(turn) => {
                        cx.structured_turn(turn, Ctx::Title(*generation));
                        Remote::loading()
                    }
                    // nothing to ask: the suggestion is none (`apply_thread_name_suggestion`)
                    None => Remote::Ready(None),
                };
                state.title = Some((*generation, asked));
            }

            fn thread_fact(part: &mut ThreadPart, intent: ThreadIntent) -> Option<ThreadIntent> {
                match intent {
                    ThreadIntent::Prompt(generation) => part.prompt = Some(generation),
                    ThreadIntent::Closed(generation) if part.prompt == Some(generation) => {
                        part.prompt = None;
                    }
                    ThreadIntent::Rename { prompt: None, .. } => return Some(intent),
                    // a prompt that is gone submits nothing
                    ThreadIntent::Rename { prompt, .. } if part.prompt == prompt => {
                        part.prompt = None;
                        return Some(intent);
                    }
                    ThreadIntent::Closed(_) | ThreadIntent::Rename { .. } => {}
                }
                None
            }

            fn thread_intent(part: &mut ThreadPart, intent: ThreadIntent, cx: &mut ThreadCx<'_, '_>) {
                let ThreadIntent::Rename { name, prompt } = intent else {
                    return;
                };
                let request = part.requests + 1;
                if cx.request(Ctx::SetName(request), Command::SetName(name.clone())).is_some() {
                    part.requests = request;
                    if prompt.is_some() {
                        part.awaited = Some((request, name.clone()));
                    }
                    part.latest = Some((request, name));
                }
            }

            /// Only the latest rename names the thread, when the server took it.
            fn thread_answered(
                part: &mut ThreadPart,
                ctx: Ctx,
                result: Result<Ack, RpcError>,
                cx: &mut ThreadCx<'_, '_>,
            ) {
                let Ctx::SetName(request) = ctx else {
                    return;
                };
                part.awaited.take_if(|(asked, _)| *asked == request);
                if let Some((_, name)) = part.latest.take_if(|(asked, _)| *asked == request)
                    && result.is_ok()
                {
                    cx.publish_name(name);
                }
            }

            fn note_tone(_note: &Note) -> Tone {
                Tone::Error
            }

            fn wire(command: &Command, thread: &ThreadId, id: RequestId) -> ClientRequest {
                command.request(thread, id)
            }

            fn decode(command: &Command, result: serde_json::Value) -> Result<Ack, RpcError> {
                command.reply(result)
            }
        }
    }
}
