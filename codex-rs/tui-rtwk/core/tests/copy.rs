#![allow(clippy::expect_used, clippy::unwrap_used)]

//! `/copy` and Ctrl+O (oracle `chatwidget/copy_picker.rs`, `interaction.rs`
//! `prepare_last_response_copy`, `show_copy_result`): the verbs `Command`, `Last` and picker results,
//! what a copy holds of the last response, the picker's wish and the host's answers as notes. The
//! picker's rows and the words are the UI's: these tests read data.

use codex_tui_core::app::effects::{Ask, CopyDestination, CopyFormat, CopyStatus, Done};
use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::app::{AppEv, AppFx, CodexApp, Command, Intent, apply_app};
use codex_tui_core::commands::{SessionIntent, SlashCommand};
use codex_tui_core::features::copy::{Intent as CopyIntent, Note as CopyNote, Response, Wish};
use codex_tui_core::features::{FeatureIntent, FeatureNote, FeatureWish};
use codex_tui_core::fixtures::script::build;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::screens::{ScreenIntent, ScreenThreadIntent, chat};
use codex_tui_core::threads::queue::{CopyChoice, ModalOperation, ModalReceipt, QueueEvent};
use codex_tui_core::threads::{Item as Entry, Note, NoteKey};
use pretty_assertions::assert_eq;
use serde_json::json;

const T: &str = "thread-1";

fn line(value: serde_json::Value) -> String {
    json!({"step": "notify", "message": value}).to_string()
}

fn said(id: &str, text: &str) -> String {
    line(
        json!({"method": "item/completed", "params": {"threadId": T, "turnId": "turn-1",
        "completedAtMs": 0, "startedAtMs": 0,
        "item": {"type": "agentMessage", "id": id, "text": text, "phase": null}}}),
    )
}

/// An app whose thread has said `messages`.
fn app(messages: &[&str]) -> CodexApp {
    let mut script = vec![r#"{"step":"seed","seed":"session","thread":"thread-1"}"#.to_owned()];
    script.extend(
        messages
            .iter()
            .enumerate()
            .map(|(i, m)| said(&format!("a{i}"), m)),
    );
    build(&script.join("\n")).expect("plays").app
}

fn run(app: &mut CodexApp, ev: AppEv) -> AppFx {
    let mut fx = AppFx::default();
    apply_app(app, ev, &mut fx);
    app.assert_consistent();
    fx
}

fn verb(app: &mut CodexApp, intent: CopyIntent) -> AppFx {
    run(
        app,
        AppEv::Intent(Intent::Feature(FeatureIntent::Copier(intent))),
    )
}

fn command(app: &mut CodexApp) -> AppFx {
    run(
        app,
        AppEv::Intent(Intent::Screen(ScreenIntent::Chat(chat::Intent::Session {
            thread: Some(ThreadId::new(T)),
            command: SlashCommand::Copy,
            intent: SessionIntent::Feature {
                args: String::new(),
            },
        }))),
    )
}

fn status(app: &mut CodexApp) -> AppFx {
    run(
        app,
        AppEv::Intent(Intent::Screen(ScreenIntent::Chat(chat::Intent::Session {
            thread: Some(ThreadId::new(T)),
            command: SlashCommand::Status,
            intent: SessionIntent::Status,
        }))),
    )
}

fn modal_event(app: &mut CodexApp, event: QueueEvent) -> AppFx {
    run(
        app,
        AppEv::Intent(Intent::ThreadScreen {
            thread: ThreadId::new(T),
            intent: ScreenThreadIntent::Chat(chat::ThreadIntent::QueueEvent(event)),
        }),
    )
}

fn choose(app: &mut CodexApp, choice: CopyChoice) -> AppFx {
    command(app);
    let wish = app.wishes().pending().last().expect("the copy picker wish");
    let seq = wish.seq;
    let operation = wish.queue_operation.clone().expect("the copy picker token");
    modal_event(app, QueueEvent::ModalOpened(operation.clone()));
    run(app, AppEv::Intent(Intent::WishShown(seq)));
    let ModalOperation::Copy(token) = operation else {
        panic!("a Copy token belongs to the copy picker");
    };
    let receipt = ModalReceipt::Copy(token, Some(choice));
    let fx = modal_event(app, QueueEvent::ModalFinished(receipt.clone()));
    assert!(asks(&modal_event(app, QueueEvent::ModalFinished(receipt))).is_empty());
    fx
}

fn asks(fx: &AppFx) -> Vec<(u64, Ask)> {
    fx.commands()
        .iter()
        .filter_map(|c| match c {
            Command::Effect { request, ask, .. } => Some((*request, ask.clone())),
            _ => None,
        })
        .collect()
}

fn notes(app: &CodexApp) -> Vec<CopyNote> {
    app.active_thread()
        .transcript()
        .iter()
        .filter_map(|(_, item)| match item {
            Entry::Note(Note {
                key: NoteKey::Feature(FeatureNote::Copier(note)),
                ..
            }) => Some(note.clone()),
            _ => None,
        })
        .collect()
}

fn wishes(app: &CodexApp) -> Vec<FeatureWish> {
    app.wishes().pending().map(|w| w.wish.clone()).collect()
}

#[test]
fn ctrl_o_copies_the_last_response_as_markdown() {
    let mut app = app(&["first", "# Title\n\nbody"]);
    let fx = verb(&mut app, CopyIntent::Last);
    assert_eq!(
        asks(&fx)
            .into_iter()
            .map(|(_, ask)| ask)
            .collect::<Vec<_>>(),
        vec![Ask::Copy {
            text: "# Title\n\nbody".to_owned(),
            format: CopyFormat::Markdown,
            destination: CopyDestination::Clipboard,
        }]
    );
}

#[test]
fn without_a_response_both_verbs_say_so() {
    let mut app = app(&[]);
    assert!(asks(&verb(&mut app, CopyIntent::Last)).is_empty());
    assert!(asks(&command(&mut app)).is_empty());
    assert!(wishes(&app).is_empty());
    assert_eq!(
        notes(&app),
        vec![CopyNote::NoResponse, CopyNote::NoResponse]
    );
}

#[test]
fn a_response_with_nothing_visible_is_no_response() {
    let mut app = app(&["real", "::git-stage{cwd=\"/repo\"}"]);
    let fx = verb(&mut app, CopyIntent::Last);
    let binding = asks(&fx);
    let [(_, Ask::Copy { text, .. })] = binding.as_slice() else {
        panic!("one copy: {fx:?}");
    };
    assert_eq!(
        text, "real",
        "a message of directives only is skipped, as the oracle's record"
    );
}

#[test]
fn a_copy_holds_the_visible_markdown_and_the_picker_the_source_too() {
    let source =
        "Done\n\n::git-stage{cwd=\"/repo\"}\n\nNext :codex-followup[go on]{prompt=\"more\"}";
    let mut app = app(&[source]);
    command(&mut app);
    assert_eq!(
        wishes(&app),
        vec![FeatureWish::from(Wish::Picker {
            thread: ThreadId::new(T),
            response: Response {
                markdown: "Done\n\n\n\nNext go on".to_owned(),
                source: source.to_owned(),
            },
        })]
    );
}

#[test]
fn a_picker_row_copies_its_text_in_its_format_under_its_label() {
    let mut app = app(&["```rust\nfn main() {}\n```"]);
    let fx = choose(
        &mut app,
        CopyChoice::plain_text("fn main() {}".to_owned(), "rust code".to_owned()),
    );
    let asks = asks(&fx);
    assert_eq!(asks.len(), 1);
    assert_eq!(
        asks[0].1,
        Ask::Copy {
            text: "fn main() {}".to_owned(),
            format: CopyFormat::PlainText,
            destination: CopyDestination::Clipboard,
        }
    );
}

#[test]
fn status_picker_rows_ask_for_plain_text_clipboard() {
    let mut app = app(&[]);
    status(&mut app);
    let fx = choose(
        &mut app,
        CopyChoice::plain_text("/work/a*b".to_owned(), "Directory".to_owned()),
    );
    let asks = asks(&fx);
    assert_eq!(asks.len(), 1);
    assert_eq!(
        asks[0].1,
        Ask::Copy {
            text: "/work/a*b".to_owned(),
            format: CopyFormat::PlainText,
            destination: CopyDestination::Clipboard,
        }
    );
}

#[test]
fn a_new_picker_reads_the_refreshed_status_while_the_old_wish_keeps_its_snapshot() {
    let fixture = r#"{"step":"seed","seed":"session","thread":"thread-1"}
{"step":"screen","dir":"status","ev":{"kind":"account","account":{"chat_gpt":{"email":"user@example.com","plan":"plus"}}}}
{"step":"screen","dir":"chat","ev":{"status":{"account_usage":true}}}"#;
    let mut app = build(fixture).expect("plays").app;
    let fx = status(&mut app);
    let read = fx
        .commands()
        .iter()
        .find(|command| matches!(command, Command::ReadRateLimits { .. }))
        .expect("refresh for this Status card");
    command(&mut app);
    let old = wishes(&app);
    let [
        FeatureWish::Copier(Wish::Status {
            snapshot: before,
            refreshing: before_waits,
            ..
        }),
    ] = old.as_slice()
    else {
        panic!("a Status picker was expected, got {old:?}");
    };
    assert!(*before_waits);

    let (ticket, reply) = codex_tui_core::protocol::reply(
        read,
        Ok(json!({"rateLimits":{"primary":{"usedPercent":42,"windowDurationMins":300}}})),
    )
    .expect("the backend's typed refresh reply");
    run(&mut app, AppEv::Reply(ticket, reply));
    command(&mut app);
    let current = wishes(&app);
    let Some(FeatureWish::Copier(Wish::Status {
        snapshot: after,
        refreshing: after_waits,
        ..
    })) = current.last()
    else {
        panic!("the refreshed Status card should still be copyable, got {current:?}");
    };
    assert!(*before_waits);
    assert!(!*after_waits);
    assert_eq!(after.number, before.number);
    assert_eq!(after.limits.snapshots.len(), 1);
}

#[test]
fn the_hosts_answers_are_notes_under_the_label_that_was_asked() {
    let mut app = app(&["x"]);
    for (done, label) in [
        (Done::Copy(Ok(CopyStatus::Pending(3))), "last message"),
        (Done::Copy(Ok(CopyStatus::Confirmed)), "last message"),
        (Done::Copy(Err("no clipboard".to_owned())), "Blockquote"),
    ] {
        let fx = choose(
            &mut app,
            CopyChoice::plain_text("t".to_owned(), label.to_owned()),
        );
        let request = asks(&fx)[0].0;
        run(&mut app, AppEv::Effect { request, done });
    }
    assert_eq!(
        notes(&app),
        vec![
            CopyNote::Copied {
                label: "last message".to_owned(),
                result: Ok(CopyStatus::Pending(3)),
            },
            CopyNote::Copied {
                label: "last message".to_owned(),
                result: Ok(CopyStatus::Confirmed),
            },
            CopyNote::Copied {
                label: "Blockquote".to_owned(),
                result: Err("no clipboard".to_owned()),
            },
        ]
    );
}

fn own_the_transcript(app: &mut CodexApp) {
    run(
        app,
        AppEv::Tui(TuiSettings {
            transcript_owned: true,
            ..TuiSettings::default()
        }),
    );
}

/// `show_copy_picker`: the chat that owns its transcript begins copy mode whatever it holds,
/// a user message is a target with no response at all.
#[test]
fn an_owned_transcript_wishes_the_mode_without_a_response() {
    let mut app = app(&[]);
    own_the_transcript(&mut app);
    assert!(asks(&command(&mut app)).is_empty());
    assert_eq!(
        wishes(&app),
        vec![FeatureWish::from(Wish::Mode {
            thread: ThreadId::new(T)
        })]
    );
    assert_eq!(notes(&app), vec![]);
}

#[test]
fn an_owned_transcript_with_a_response_wishes_the_mode_not_the_picker() {
    let mut app = app(&["first"]);
    own_the_transcript(&mut app);
    command(&mut app);
    assert_eq!(
        wishes(&app),
        vec![FeatureWish::from(Wish::Mode {
            thread: ThreadId::new(T)
        })]
    );
}

#[test]
fn nothing_to_copy_is_an_info_note_of_the_thread() {
    let mut app = app(&["first"]);
    verb(
        &mut app,
        CopyIntent::Nothing {
            thread: ThreadId::new(T),
        },
    );
    assert_eq!(notes(&app), vec![CopyNote::NothingToCopy]);
}
