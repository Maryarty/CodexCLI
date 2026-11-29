//! `/rename`'s title suggestion (oracle `app/thread_title.rs` `suggest_thread_name`): a name prompt
//! opened is applied to the thread (`threads::naming`), and the model is asked for a title from the
//! thread's recent messages in one structured turn; the answer is a step of the same thread. The
//! prompt itself, its field and what the user typed are the UI's.

use super::structured::{self, Owner};
use super::{AppFx, CodexApp, apply_thread};
use crate::ids::ThreadId;
use crate::screens::{ScreenThreadIntent, chat};
use crate::threads::naming::{Step, title};
use crate::threads::structured::{Kind, StructuredTurn};
use crate::threads::{Item, MessagePhase, ThreadEv};
use codex_protocol::openai_models::ReasoningEffort;

/// A name prompt opened on `thread`: it holds the queue and its title is asked for.
pub(super) fn open(app: &mut CodexApp, thread: &ThreadId, fx: &mut AppFx) {
    step(app, thread, Step::Open, fx);
    let Some(held) = app.threads.get(thread) else {
        return;
    };
    let epoch = held.naming().epoch();
    match suggestion(app, thread) {
        Some(turn) => structured::begin(
            app,
            turn,
            Owner::Title {
                thread: thread.clone(),
                epoch,
            },
            fx,
        ),
        // nothing to ask: the suggestion is none (`apply_thread_name_suggestion`)
        None => step(app, thread, Step::Suggested { epoch, title: None }, fx),
    }
}

/// The model's answer to the title asked for prompt `epoch`: the title, none when the answer is
/// not one.
pub(super) fn title_done(
    app: &mut CodexApp,
    thread: &ThreadId,
    epoch: u64,
    answer: Option<String>,
    fx: &mut AppFx,
) {
    let title = answer.as_deref().and_then(title::parse);
    step(app, thread, Step::Suggested { epoch, title }, fx);
}

/// `/rename <name>`, a submitted prompt, `/new <name>` once the thread started: the name is
/// chosen.
pub(super) fn rename(app: &mut CodexApp, thread: &ThreadId, name: String, fx: &mut AppFx) {
    step(app, thread, Step::Rename(name), fx);
}

fn step(app: &mut CodexApp, thread: &ThreadId, step: Step, fx: &mut AppFx) {
    let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::Naming(step));
    apply_thread(app, thread, ThreadEv::ScreenIntent(intent), fx);
}

/// `generate_thread_title` for a rename suggestion: the structured turn that names `thread` from
/// its recent messages. None where the oracle suggests nothing: a conversation of a cloud
/// backend (the server owns its settings), or one with no message to name it by. The title
/// model is asked for (with a low effort) when the account is a ChatGPT one on the OpenAI
/// provider and the catalog has it; else the thread's own model answers.
fn suggestion(app: &CodexApp, thread: &ThreadId) -> Option<StructuredTurn> {
    let agents = &app.screens.agents;
    if agents.is_cloud(agents.owner_of(thread.as_str())) {
        return None;
    }
    let held = app.threads.get(thread)?;
    let entries: Vec<(String, Option<bool>)> = held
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
            None => title::Said::User(text),
            Some(commentary) => title::Said::Assistant {
                text,
                commentary: *commentary,
            },
        }))?;
    let provider = held.screen_slots().chat.provider.as_deref();
    let provider = provider.or(app.screens.chat.status.provider.as_deref());
    let account = &app.screens.status;
    let luna = provider == Some("openai")
        && account.has_chatgpt_account()
        && account
            .catalog
            .iter()
            .any(|model| model.model == title::MODEL);
    Some(StructuredTurn {
        kind: Kind::Title,
        source: thread.clone(),
        model: luna.then(|| title::MODEL.to_owned()),
        effort: luna.then_some(ReasoningEffort::Low),
        prompt: title::suggestion_prompt(&conversation),
        schema: title::output_schema(),
    })
}
