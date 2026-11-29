#![allow(clippy::expect_used, clippy::unwrap_used)]

//! The reads of the documents feature (oracle `app/sidebar_document.rs`, `app_server_session/fs.rs`):
//! the four asks of one read go to the thread that names the file, each carries the generation of
//! its read, and an answer that is late for the read it belongs to changes nothing.

use codex_tui_core::app::{AppEv, AppFx, CodexApp, Command, Intent, apply_app};
use codex_tui_core::features::documents::{Fail, Load, Source};
use codex_tui_core::features::{self, FeatureCommand, FeatureInterest, InterestStep, documents};
use codex_tui_core::fixtures::script::build;
use codex_tui_core::ids::{ThreadId, Ticket};
use codex_tui_core::rpc::Reply;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const T: &str = "thread-1";

/// `# Guide\n\nhello document\n`
const GUIDE: &str = "IyBHdWlkZQoKaGVsbG8gZG9jdW1lbnQK";

type Ask = (Ticket, documents::Command, ThreadId);

fn app() -> CodexApp {
    build(r#"{"step":"seed","seed":"session","thread":"thread-1"}"#)
        .expect("plays")
        .app
}

fn run(app: &mut CodexApp, ev: AppEv) -> AppFx {
    let mut fx = AppFx::default();
    apply_app(app, ev, &mut fx);
    app.assert_consistent();
    fx
}

fn source(thread: &str, nonce: u64) -> Source {
    Source {
        thread: ThreadId::new(thread),
        path: "docs/guide.md".to_owned(),
        image: false,
        nonce,
    }
}

fn open(app: &mut CodexApp, source: &Source) -> AppFx {
    run(
        app,
        AppEv::Intent(Intent::Interest(InterestStep::Open(FeatureInterest::from(
            source.clone(),
        )))),
    )
}

fn close(app: &mut CodexApp, source: &Source) {
    run(
        app,
        AppEv::Intent(Intent::Interest(InterestStep::Close(
            FeatureInterest::from(source.clone()),
        ))),
    );
}

/// The asks of the feature a step left, with their tickets and the thread each is addressed to.
fn asked(fx: &AppFx) -> Vec<Ask> {
    fx.commands()
        .iter()
        .filter_map(|command| match command {
            Command::Feature {
                ticket,
                thread,
                command: FeatureCommand::Documents(wanted),
                ..
            } => Some((*ticket, wanted.clone(), thread.clone())),
            _ => None,
        })
        .collect()
}

fn one(fx: &AppFx) -> Ask {
    let all = asked(fx);
    let [only] = all.as_slice() else {
        panic!("expected one ask, got {all:?}");
    };
    only.clone()
}

fn answer(app: &mut CodexApp, ask: &Ask, result: Value) -> AppFx {
    let command = FeatureCommand::Documents(ask.1.clone());
    let reply = features::decode(&command, result).expect("decodes");
    run(app, AppEv::Reply(ask.0, Reply::feature(reply)))
}

fn workspace(cwd: &str) -> Value {
    json!({"thread": {"environments": [{"environmentId": "local", "cwd": cwd}]}})
}

fn load(app: &CodexApp, source: &Source) -> Load {
    app.features().documents.load(source).clone()
}

fn path_of(ask: &Ask) -> Value {
    let documents::Command::Read(params) = &ask.1 else {
        panic!("expected the file read, got {:?}", ask.1);
    };
    serde_json::to_value(params).unwrap()["path"].clone()
}

#[test]
fn a_read_asks_the_workspace_the_file_and_the_workspace_again_of_the_thread_that_names_it() {
    let mut app = app();
    let source = source(T, 1);
    let resolve = one(&open(&mut app, &source));
    assert_eq!(resolve.1, documents::Command::Workspace);
    assert_eq!(resolve.2.as_str(), T);
    assert_eq!(load(&app, &source), Load::Loading);

    let verify = one(&answer(&mut app, &resolve, workspace("/w")));
    assert_eq!(verify.1, documents::Command::Workspace);

    let read = one(&answer(&mut app, &verify, workspace("/w")));
    assert_eq!(path_of(&read), "/w/docs/guide.md");
    assert_eq!(read.2.as_str(), T);

    let recheck = one(&answer(&mut app, &read, json!({"dataBase64": GUIDE})));
    assert_eq!(recheck.1, documents::Command::Workspace);
    assert_eq!(load(&app, &source), Load::Loading);

    answer(&mut app, &recheck, workspace("/w"));
    let Load::Text { path, text } = load(&app, &source) else {
        panic!("expected the text, got {:?}", load(&app, &source));
    };
    assert_eq!(path, "/w/docs/guide.md");
    assert_eq!(&*text, "# Guide\n\nhello document\n");
}

#[test]
fn a_late_answer_of_a_dropped_read_never_reaches_the_read_that_replaced_it() {
    let mut app = app();
    let source = source(T, 1);
    let stale = one(&open(&mut app, &source));
    close(&mut app, &source);
    assert_eq!(load(&app, &source), Load::Loading);

    let current = one(&open(&mut app, &source));
    assert_ne!(stale.0, current.0);

    // the answer of the first read comes after the second began: nothing follows from it
    let after_stale = answer(&mut app, &stale, workspace("/old"));
    assert_eq!(asked(&after_stale), []);
    assert_eq!(load(&app, &source), Load::Loading);

    let verify = one(&answer(&mut app, &current, workspace("/w")));
    let read = one(&answer(&mut app, &verify, workspace("/w")));
    assert_eq!(path_of(&read), "/w/docs/guide.md");
}

#[test]
fn a_workspace_that_moved_while_the_file_was_read_fails_the_read() {
    let mut app = app();
    let source = source(T, 1);
    let resolve = one(&open(&mut app, &source));
    let verify = one(&answer(&mut app, &resolve, workspace("/w")));
    let read = one(&answer(&mut app, &verify, workspace("/w")));
    let recheck = one(&answer(&mut app, &read, json!({"dataBase64": GUIDE})));
    answer(&mut app, &recheck, workspace("/elsewhere"));
    let Load::Failed { fail, .. } = load(&app, &source) else {
        panic!("expected a failure, got {:?}", load(&app, &source));
    };
    assert_eq!(fail, Fail::Changed);
}

#[test]
fn a_lost_connection_fails_the_reads_in_flight_and_the_answer_after_it_changes_nothing() {
    let mut app = app();
    let source = source(T, 1);
    let resolve = one(&open(&mut app, &source));
    run(&mut app, AppEv::Disconnected);
    let Load::Failed { fail, .. } = load(&app, &source) else {
        panic!("expected a failure, got {:?}", load(&app, &source));
    };
    assert_eq!(fail, Fail::Connection);
    let before = load(&app, &source);
    let after = answer(&mut app, &resolve, workspace("/w"));
    assert_eq!(asked(&after), []);
    assert_eq!(load(&app, &source), before);
}

#[test]
fn a_source_of_a_thread_the_app_does_not_hold_is_never_asked() {
    let mut app = app();
    let source = source("nowhere", 1);
    let fx = open(&mut app, &source);
    assert_eq!(asked(&fx), []);
    assert_eq!(load(&app, &source), Load::Loading);
}

#[test]
fn a_missing_file_is_told_and_the_file_asked_for_again_is_a_new_read() {
    let mut app = app();
    let first = source(T, 1);
    let resolve = one(&open(&mut app, &first));
    let verify = one(&answer(&mut app, &resolve, workspace("/w")));
    let read = one(&answer(&mut app, &verify, workspace("/w")));
    run(
        &mut app,
        AppEv::Reply(
            read.0,
            Reply::failed("No such file or directory (os error 2)"),
        ),
    );
    assert_eq!(
        load(&app, &first),
        Load::Failed {
            path: Some("/w/docs/guide.md".to_owned()),
            fail: Fail::NotFound
        }
    );
    let second = source(T, 2);
    let again = open(&mut app, &second);
    assert_eq!(one(&again).1, documents::Command::Workspace);
    assert_eq!(load(&app, &second), Load::Loading);
}
