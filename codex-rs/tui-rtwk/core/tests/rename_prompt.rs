#![allow(clippy::expect_used, clippy::unwrap_used)]

//! `/rename` (oracle `chatwidget/interaction.rs` `show_rename_prompt`, `app/thread_title.rs`): an
//! ordinary typed action of the thread (`threads::naming`), not a feature slice. The dialog is the
//! UI's (its field, its prefill and whether the user typed are its own); it asks the thread for a
//! title when it shows and tells it the name chosen (the page decides between the dialog and a
//! name given: `/rename` is no app intent). A name renames through `thread/name/set`, a refusal
//! is the thread's failure, and a side conversation cannot be renamed (the dispatch says so). What
//! a queued `/rename` holds is the queue's (`queue.rs`). The words are the view's: these tests
//! read the data.

use codex_app_server_protocol::{ServerNotification, ThreadNameUpdatedNotification};
use codex_tui_core::app::{
    AppEv, AppFx, BackendEv, CodexApp, Command, Ingress, Intent, apply_app, apply_app_from,
};
use codex_tui_core::commands::{
    DispatchCx, Notice, Outcome, SessionIntent, SlashCommand, dispatch_command,
};
use codex_tui_core::features::Remote;
use codex_tui_core::ids::{ThreadId, Ticket};
use codex_tui_core::protocol::reply_from_server;
use codex_tui_core::rpc::{Address, Reply};
use codex_tui_core::screens::{ScreenCommand, ScreenEv, ScreenIntent, ScreenThreadIntent, chat};
use codex_tui_core::threads::naming::Step;
use codex_tui_core::threads::structured::Kind;
use codex_tui_core::threads::{Failure, ThreadAsk};
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::structured_turn::{
    TEMP, ends, ends_in, says, says_in, stream, the_ask, thread_asks, unsubscribes, walk, walk_in,
};

const T: &str = "thread-1";

fn run(app: &mut CodexApp, ev: AppEv) -> AppFx {
    let mut fx = AppFx::default();
    apply_app(app, ev, &mut fx);
    app.assert_consistent();
    fx
}

fn ready() -> CodexApp {
    let mut app = CodexApp::new();
    let fx = run(&mut app, AppEv::Connected);
    let ticket: Ticket = fx
        .commands()
        .iter()
        .find_map(|c| match c {
            Command::StartThread { ticket, .. } => Some(*ticket),
            _ => None,
        })
        .expect("a StartThread");
    run(
        &mut app,
        AppEv::Reply(ticket, Reply::thread_started(ThreadId::new(T))),
    );
    app
}

fn named(app: &mut CodexApp, name: &str) {
    let note = ServerNotification::ThreadNameUpdated(ThreadNameUpdatedNotification {
        thread_id: T.to_owned(),
        thread_name: Some(name.to_owned()),
    });
    run(app, AppEv::Backend(BackendEv::Notification(Box::new(note))));
}

/// `/rename <name>` typed in the thread: the page tells the thread the name.
fn rename(app: &mut CodexApp, name: &str) -> AppFx {
    tell(app, T, Step::Rename(name.to_owned()))
}

/// What the name dialog of the UI tells the thread.
fn tell(app: &mut CodexApp, thread: &str, step: Step) -> AppFx {
    run(
        app,
        AppEv::Intent(Intent::ThreadScreen {
            thread: ThreadId::new(thread),
            intent: ScreenThreadIntent::Chat(chat::ThreadIntent::Naming(step)),
        }),
    )
}

/// The dialog shows: the model is asked for a title.
fn open_prompt(app: &mut CodexApp) -> AppFx {
    tell(app, T, Step::Suggest)
}

/// What the thread keeps of the title for the newest ask.
fn suggestion(app: &CodexApp) -> Remote<Option<String>> {
    app.active_thread().naming().title().clone()
}

fn said(title: &str) -> Remote<Option<String>> {
    Remote::Ready(Some(title.to_owned()))
}

fn waiting() -> Remote<Option<String>> {
    Remote::loading()
}

fn nothing() -> Remote<Option<String>> {
    Remote::Ready(None)
}

/// A conversation to name the thread by: one exchange.
fn talked(app: &mut CodexApp) {
    stream(
        app,
        json!({"method": "item/completed", "params": {"threadId": T, "turnId": "turn-1",
        "completedAtMs": 0, "startedAtMs": 0,
        "item": {"type": "userMessage", "id": "u1", "clientId": null,
            "content": [{"type": "text", "text": "fix the login timeout", "text_elements": []}]}}}),
    );
    says_in(app, T, "turn-1", "I raised the timeout.");
}

/// An app whose thread has been talked in.
pub fn talked_app() -> CodexApp {
    let mut app = ready();
    talked(&mut app);
    app
}

/// The name prompt of the thread comes up: the run of the suggestion begins, and its first
/// step is what comes back.
pub fn open_title(app: &mut CodexApp) -> AppFx {
    open_prompt(app)
}

/// A thread that has been talked in, its name prompt up: the run of the suggestion has begun.
fn prompted() -> (CodexApp, AppFx) {
    let mut app = talked_app();
    let fx = open_title(&mut app);
    (app, fx)
}

/// The run of the suggestion goes through to the end with the model's `answer`.
fn suggested(app: &mut CodexApp, first: &AppFx, answer: &str) -> AppFx {
    walk(app, first, json!({}));
    says(app, answer);
    ends(app, "completed")
}

/// The `thread/name/set` of `thread` in `fx`: its ticket and the name.
fn renames(fx: &AppFx, thread: &str) -> Vec<(Ticket, String)> {
    fx.commands()
        .iter()
        .filter_map(|c| match c {
            Command::Screen {
                ticket,
                thread: asked,
                command: ScreenCommand::Chat(chat::Command::Rename(name)),
                ..
            } if asked.as_str() == thread => Some((*ticket, name.clone())),
            _ => None,
        })
        .collect()
}

fn renamed_to(fx: &AppFx) -> Option<String> {
    renames(fx, T).pop().map(|(_, name)| name)
}

fn rename_ticket(fx: &AppFx, thread: &str) -> Ticket {
    renames(fx, thread).pop().expect("a thread/name/set").0
}

fn thread_name<'a>(app: &'a CodexApp, id: &str) -> Option<&'a str> {
    app.thread(&ThreadId::new(id))?.name()
}

#[test]
fn the_dialog_showing_asks_for_a_suggestion() {
    let (app, fx) = prompted();
    assert!(
        matches!(the_ask(&fx).1, ThreadAsk::McpServers { .. }),
        "{:?}",
        fx.commands()
    );
    assert_eq!(suggestion(&app), waiting());
}

#[test]
fn the_suggestion_asks_the_threads_own_model_read_only_with_the_recent_conversation() {
    let (mut app, fx) = prompted();
    let asked = walk(&mut app, &fx, json!({"docs": {"command": "x"}}));
    let [
        _,
        ThreadAsk::StartTemporary(temporary),
        ThreadAsk::StructuredTurn {
            thread,
            kind,
            prompt,
            schema,
            effort,
        },
    ] = asked.as_slice()
    else {
        panic!("the requests of a run: {asked:?}");
    };
    // no catalog and no ChatGPT account: the thread's own model, the turn's own effort
    assert_eq!(
        (temporary.kind, temporary.model.as_deref()),
        (Kind::Title, None)
    );
    assert_eq!(temporary.mcp_servers.keys().collect::<Vec<_>>(), ["docs"]);
    assert_eq!((thread.as_str(), *kind, effort), (TEMP, Kind::Title, &None));
    assert!(
        prompt.ends_with(
            "<conversation>\n<message role=\"user\">fix the login timeout</message>\n\
<message role=\"assistant\">I raised the timeout.</message>\n</conversation>"
        ),
        "{prompt}"
    );
    assert_eq!(schema["properties"]["title"]["maxLength"], json!(36));
}

/// The title model is asked for, with a low effort, on a ChatGPT account of the OpenAI provider
/// whose catalog has it.
#[test]
fn a_chatgpt_account_with_the_title_model_asks_for_it() {
    use codex_tui_core::screens::status::{self, Account, CatalogModel};
    let mut app = ready();
    talked(&mut app);
    let facts = chat::StatusFacts {
        model: Some("gpt-5.5".into()),
        provider: Some("openai".into()),
        ..chat::StatusFacts::default()
    };
    run(
        &mut app,
        AppEv::Screen(ScreenEv::Chat(chat::Ev::Status(Box::new(facts)))),
    );
    run(
        &mut app,
        AppEv::Screen(ScreenEv::Status(status::Ev::Account(Some(
            Account::ChatGpt {
                email: None,
                plan: None,
                workspace: None,
            },
        )))),
    );
    run(
        &mut app,
        AppEv::Screen(ScreenEv::Status(status::Ev::Catalog(vec![CatalogModel {
            model: "gpt-5.6-luna".into(),
            display_name: "Luna".into(),
            default_effort: None,
        }]))),
    );
    let fx = open_prompt(&mut app);
    let asked = walk(&mut app, &fx, json!({}));
    let [
        _,
        ThreadAsk::StartTemporary(temporary),
        ThreadAsk::StructuredTurn { effort, .. },
    ] = asked.as_slice()
    else {
        panic!("the requests of a run: {asked:?}");
    };
    assert_eq!(temporary.model.as_deref(), Some("gpt-5.6-luna"));
    assert_eq!(
        effort,
        &Some(codex_protocol::openai_models::ReasoningEffort::Low)
    );
}

#[test]
fn the_suggestion_is_kept_for_the_prompt_and_answered_once() {
    let (mut app, fx) = prompted();
    let fx = suggested(&mut app, &fx, r#"{"title": "Fix the build."}"#);
    assert_eq!(unsubscribes(&fx), [TEMP], "the temporary thread is let go");
    assert_eq!(suggestion(&app), said("Fix the build"));
    // answered once: a second message of the thread finds nothing waiting
    says(&mut app, r#"{"title": "Another"}"#);
    ends(&mut app, "completed");
    assert_eq!(suggestion(&app), said("Fix the build"));
}

/// A title the schema does not allow, a run that fails, and a server that refuses are all an
/// answer without a title: the prompt keeps the name it has.
#[test]
fn a_generator_with_nothing_to_say_is_an_answer_without_a_title() {
    for answer in [
        "not json",
        r#"{"title": "  "}"#,
        r#"{"title": "a", "extra": 1}"#,
    ] {
        let (mut app, fx) = prompted();
        suggested(&mut app, &fx, answer);
        assert_eq!(suggestion(&app), nothing(), "{answer}");
    }
    let (mut app, fx) = prompted();
    walk(&mut app, &fx, json!({}));
    let fx = ends(&mut app, "failed");
    assert_eq!(unsubscribes(&fx), [TEMP]);
    assert_eq!(suggestion(&app), nothing());
    let (mut app, fx) = prompted();
    let (ticket, _) = the_ask(&fx);
    crate::structured_turn::refuse(&mut app, ticket, "no server");
    assert_eq!(suggestion(&app), nothing());
}

/// `suggest_thread_name`: a conversation with nothing to name it by has no suggestion, and the
/// door is not asked.
#[test]
fn a_conversation_with_nothing_to_name_it_by_has_no_suggestion() {
    let mut app = ready();
    let fx = open_prompt(&mut app);
    assert_eq!(thread_asks(&fx), vec![]);
    assert_eq!(suggestion(&app), nothing());
    // commentary is not a substantive message
    stream(
        &mut app,
        json!({"method": "item/completed", "params": {"threadId": T, "turnId": "turn-1",
        "completedAtMs": 0, "startedAtMs": 0,
        "item": {"type": "agentMessage", "id": "c1", "text": "thinking", "phase": "commentary"}}}),
    );
    let fx = open_prompt(&mut app);
    assert_eq!(thread_asks(&fx), vec![]);
    assert_eq!(suggestion(&app), nothing());
}

/// `cloud_conversations_skip_tui_generated_titles`: the cloud owns the name of its conversations.
#[test]
fn a_cloud_conversation_has_no_suggestion() {
    use codex_tui_core::ids::BackendId;
    use codex_tui_core::screens::agents::Ev;
    const CLOUD: BackendId = BackendId(1);
    let mut app = ready();
    run(
        &mut app,
        AppEv::Screen(ScreenEv::Agents(Ev::CloudBackend(CLOUD))),
    );
    let fx = run(&mut app, AppEv::Intent(Intent::CycleBackend));
    let ticket = fx
        .commands()
        .iter()
        .find_map(|c| match c {
            Command::StartThread { ticket, .. } => Some(*ticket),
            _ => None,
        })
        .expect("a StartThread");
    run(
        &mut app,
        AppEv::Reply(ticket, Reply::thread_started(ThreadId::new("cloud-1"))),
    );
    let mut fx = AppFx::default();
    let note: ServerNotification = serde_json::from_value(json!({"method": "item/completed",
        "params": {"threadId": "cloud-1", "turnId": "turn-1", "completedAtMs": 0,
        "startedAtMs": 0, "item": {"type": "userMessage", "id": "u1", "clientId": null,
        "content": [{"type": "text", "text": "fix it", "text_elements": []}]}}}))
    .unwrap();
    apply_app_from(
        &mut app,
        CLOUD,
        AppEv::Backend(BackendEv::Notification(Box::new(note))),
        &mut fx,
    );
    let fx = tell(&mut app, "cloud-1", Step::Suggest);
    assert_eq!(
        thread_asks(&fx),
        vec![],
        "the cloud names its own conversations"
    );
    let cloud = app.thread(&ThreadId::new("cloud-1")).expect("the thread");
    assert_eq!(cloud.naming().title(), &nothing());
}

/// O4: the answer of the first request is told from the second's by its epoch: a prompt closed and
/// opened again before the first answer does not take the stale one.
#[test]
fn a_prompt_opened_again_does_not_take_the_earlier_answer() {
    let (mut app, first) = prompted();
    walk_in(&mut app, &first, json!({}), "temp-a", "turn-a");
    let second = open_title(&mut app);
    walk_in(&mut app, &second, json!({}), "temp-b", "turn-b");
    says_in(&mut app, "temp-a", "turn-a", r#"{"title": "Stale"}"#);
    ends_in(&mut app, "temp-a", "turn-a", "completed");
    assert_eq!(suggestion(&app), waiting());
    says_in(&mut app, "temp-b", "turn-b", r#"{"title": "Fresh"}"#);
    ends_in(&mut app, "temp-b", "turn-b", "completed");
    assert_eq!(suggestion(&app), said("Fresh"));
}

#[test]
fn a_submit_renames_the_thread_with_the_trimmed_name() {
    let mut app = ready();
    open_prompt(&mut app);
    let fx = rename(&mut app, "  Fresh name \n");
    assert_eq!(renamed_to(&fx), Some("Fresh name".to_owned()));
}

#[test]
fn a_blank_name_renames_nothing() {
    let mut app = ready();
    open_prompt(&mut app);
    let fx = rename(&mut app, "   ");
    assert_eq!(renamed_to(&fx), None);
}

#[test]
fn a_side_conversation_cannot_be_renamed() {
    let cx = DispatchCx {
        side_conversation: true,
        thread_started: true,
        ..DispatchCx::default()
    };
    for args in ["", "Name"] {
        assert_eq!(
            dispatch_command(SlashCommand::Rename, args, &cx),
            Outcome::Notice(Notice::UnavailableInSide(SlashCommand::Rename)),
            "{args:?}"
        );
    }
}

#[test]
fn a_bare_rename_before_the_session_started_says_so() {
    let cx = DispatchCx::default();
    assert_eq!(
        dispatch_command(SlashCommand::Rename, "", &cx),
        Outcome::Notice(Notice::SessionStarting(SlashCommand::Rename))
    );
}

#[test]
fn a_rename_with_a_name_still_renames_directly() {
    let mut app = ready();
    let fx = rename(&mut app, "Direct");
    assert_eq!(renamed_to(&fx), Some("Direct".to_owned()));
}

fn new_conversation(app: &mut CodexApp, thread: &str, name: Option<&str>) -> AppFx {
    let fx = run(
        app,
        AppEv::Intent(Intent::Screen(ScreenIntent::Chat(chat::Intent::Session {
            thread: Some(ThreadId::new(T)),
            command: SlashCommand::New,
            intent: SessionIntent::New {
                name: name.map(str::to_owned),
            },
        }))),
    );
    assert_eq!(renamed_to(&fx), None, "nothing to name before it starts");
    let ticket = fx
        .commands()
        .iter()
        .find_map(|c| match c {
            Command::StartThread { ticket, .. } => Some(*ticket),
            _ => None,
        })
        .expect("a StartThread");
    run(
        app,
        AppEv::Reply(ticket, Reply::thread_started(ThreadId::new(thread))),
    )
}

#[test]
fn a_new_conversation_with_a_name_is_named_once_it_has_started() {
    let mut app = ready();
    let fx = new_conversation(&mut app, "thread-2", Some("Topic"));
    rename_ticket(&fx, "thread-2");
}

#[test]
fn a_rename_the_server_refused_is_the_threads_failure() {
    let mut app = ready();
    named(&mut app, "Kept name");
    let earlier = rename(&mut app, "Earlier");
    let (earlier, address) = dispatched_rename(&app, &earlier);
    let fx = rename(&mut app, "Direct");
    let ticket = rename_ticket(&fx, T);
    assert_eq!(app.active_thread().last_error(), None);
    run(
        &mut app,
        AppEv::Reply(ticket, Reply::failed("no such thread")),
    );
    assert_eq!(
        app.active_thread().last_error(),
        Some(&Failure::Message("no such thread".to_owned()))
    );
    let earlier_ack = wire_ack(&app, earlier, address);
    assert!(app.ingest(earlier_ack).is_some());
    assert_eq!(thread_name(&app, T), Some("Kept name"));
}

#[test]
fn an_accepted_rename_leaves_no_failure() {
    let mut app = ready();
    let fx = rename(&mut app, "Direct");
    let (command, address) = dispatched_rename(&app, &fx);
    let ack = wire_ack(&app, command, address);
    assert!(app.ingest(ack).is_some());
    assert_eq!(app.active_thread().last_error(), None);
    assert_eq!(thread_name(&app, T), Some("Direct"));
}

fn dispatched_rename<'a>(app: &CodexApp, fx: &'a AppFx) -> (&'a Command, Address) {
    let command = fx
        .commands()
        .iter()
        .find(|command| {
            matches!(
                command,
                Command::Screen {
                    command: ScreenCommand::Chat(chat::Command::Rename(_)),
                    ..
                }
            )
        })
        .expect("a typed rename command");
    let (_, Some(address)) = app
        .dispatch_route(command, None)
        .expect("rename is registered")
    else {
        panic!("a rename is stamped with its transport");
    };
    (command, address)
}

fn wire_ack(app: &CodexApp, command: &Command, address: Address) -> Ingress {
    let (ticket, reply) = reply_from_server(command, Ok(json!({}))).expect("decode wire ACK");
    Ingress::transport_event(
        address.backend,
        app.epoch_of(address.backend),
        address.epoch,
        AppEv::Reply(ticket, reply),
    )
}

#[test]
fn only_the_latest_ack_names_its_original_thread() {
    let mut app = ready();
    named(&mut app, "Initial");
    let earlier = rename(&mut app, "Earlier");
    let latest = rename(&mut app, "Latest");
    let (earlier, earlier_address) = dispatched_rename(&app, &earlier);
    let (latest, address) = dispatched_rename(&app, &latest);
    assert_eq!(thread_name(&app, T), Some("Initial"));

    let stale = Address {
        epoch: address.epoch.next(),
        ..address
    };
    assert!(app.ingest(wire_ack(&app, latest, stale)).is_none());
    assert_eq!(thread_name(&app, T), Some("Initial"));

    new_conversation(&mut app, "thread-2", None);
    assert_eq!(app.session().active, Some(ThreadId::new("thread-2")));
    let latest_ack = wire_ack(&app, latest, address);
    assert!(app.ingest(latest_ack).is_some());
    assert_eq!(thread_name(&app, "thread-2"), None);
    assert_eq!(thread_name(&app, T), Some("Latest"));

    let earlier_ack = wire_ack(&app, earlier, earlier_address);
    assert!(app.ingest(earlier_ack).is_some());
    assert_eq!(thread_name(&app, T), Some("Latest"));
    assert_eq!(thread_name(&app, "thread-2"), None);
    let duplicate = wire_ack(&app, latest, address);
    assert!(app.ingest(duplicate).is_none());
    app.assert_consistent();
}

#[test]
fn a_matching_notification_does_not_retire_the_pending_rename() {
    let mut app = ready();
    let latest = rename(&mut app, "Confirmed");
    let (command, address) = dispatched_rename(&app, &latest);
    named(&mut app, "Confirmed");
    named(&mut app, "External");
    assert_eq!(thread_name(&app, T), Some("External"));

    let ack = wire_ack(&app, command, address);
    assert!(app.ingest(ack).is_some());
    assert_eq!(thread_name(&app, T), Some("Confirmed"));
}
