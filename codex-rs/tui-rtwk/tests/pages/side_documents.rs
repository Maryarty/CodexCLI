//! A file the conversation names opens in the side dock as its own tab: read through the thread's
//! backend, shown as a document, kept apart from the side chats.

use codex_tui_core::app::AppEv;
use codex_tui_core::fixtures::builders::{agent_completed, turn_completed, turn_started};
use codex_tui_core::rpc::ServerError;
use codex_tui_rtwk::services::backend::fake::FAKE_THREAD;
use serde_json::json;

use crate::common::Harness;
use crate::side_pane::configured_workspace;

/// `# Guide\n\nhello document\n`
const GUIDE: &str = "IyBHdWlkZQoKaGVsbG8gZG9jdW1lbnQK";

fn workspace(
    file: Result<serde_json::Value, ServerError>,
    cwd: &'static str,
    environment: &'static str,
) -> Harness {
    let mut h = configured_workspace(true, true, None);
    h.fake
        .respond(move |request| match request["method"].as_str() {
            Some("thread/read") => Some(Ok(json!({"thread": {"environments": [
            {"environmentId": environment, "cwd": cwd}]}}))),
            Some("fs/readFile") => Some(file.clone()),
            _ => None,
        });
    h.inject([
        AppEv::Backend(turn_started(FAKE_THREAD, "t1")),
        AppEv::Backend(agent_completed(
            FAKE_THREAD,
            "t1",
            "answer",
            "Read [the guide](docs/guide.md) and [the code](src/lib.rs:2).",
        )),
        AppEv::Backend(turn_completed(FAKE_THREAD, "t1")),
    ]);
    h.advance(150);
    h
}

fn click_label(h: &mut Harness, label: &str) {
    let (x, y) =
        h.t.lines()
            .iter()
            .enumerate()
            .find_map(|(y, line)| line.find(label).map(|at| (line[..at].chars().count(), y)))
            .unwrap_or_else(|| panic!("missing {label}:\n{}", h.t.screen()));
    h.t.click(x as u16, y as u16);
    h.advance(150);
}

fn methods(h: &Harness) -> Vec<String> {
    h.fake
        .requests()
        .iter()
        .filter_map(|request| request["method"].as_str().map(str::to_owned))
        .filter(|method| method == "thread/read" || method == "fs/readFile")
        .collect()
}

fn open_guide(h: &mut Harness) {
    h.press("f12 t");
    h.advance(150);
    click_label(h, "Files · guide.md");
    h.advance(300);
}

#[test]
fn a_file_of_the_conversation_opens_as_a_document_tab() {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "local");
    open_guide(&mut h);
    let screen = h.t.screen();
    assert!(screen.contains("hello document"), "{screen}");
    assert_eq!(
        methods(&h),
        ["thread/read", "thread/read", "fs/readFile", "thread/read"],
        "{screen}"
    );
    let read = h
        .fake
        .requests()
        .into_iter()
        .find(|request| request["method"] == "fs/readFile")
        .unwrap_or_else(|| panic!("no read"));
    assert_eq!(read["params"]["path"], "/w/docs/guide.md");
}

#[test]
fn a_missing_file_says_so_and_a_remote_workspace_is_refused() {
    let missing = Err(ServerError {
        code: None,
        data: None,
        message: "No such file or directory (os error 2)".to_owned(),
    });
    let mut h = workspace(missing, "/w", "local");
    open_guide(&mut h);
    let screen = h.t.screen();
    assert!(screen.contains("File not found"), "{screen}");
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "remote");
    open_guide(&mut h);
    let screen = h.t.screen();
    assert!(
        screen.contains("File previews require a workspace on the"),
        "{screen}"
    );
    assert!(!methods(&h).contains(&"fs/readFile".to_owned()), "{screen}");
}

#[test]
fn the_document_tab_closes_with_escape_and_leaves_the_chats() {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "local");
    open_guide(&mut h);
    assert!(h.t.screen().contains("hello document"));
    h.press("escape");
    h.advance(150);
    let screen = h.t.screen();
    assert!(!screen.contains("hello document"), "{screen}");
}
