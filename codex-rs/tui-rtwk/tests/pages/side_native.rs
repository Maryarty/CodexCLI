//! What the side pane keeps in one place: the sidebar shows the chat, the chooser or a document
//! (never two of them), and the close question is awaited as the dialog it is.

use codex_tui_core::app::AppEv;
use codex_tui_core::fixtures::builders::{agent_completed, turn_completed, turn_started};
use codex_tui_rtwk::services::backend::fake::FAKE_THREAD;
use serde_json::json;

use crate::common::Harness;
use crate::side_pane::configured_workspace;
use crate::side_return::forked;

/// A `# Guide` file of one line, `hello document`.
const GUIDE: &str = "IyBHdWlkZQoKaGVsbG8gZG9jdW1lbnQK";

/// A workspace whose main chat has one answer linking `docs/guide.md`, and a side chat open.
fn side_chat() -> Harness {
    let mut h = configured_workspace(true, true, None);
    h.fake.respond(|request| match request["method"].as_str() {
        Some("thread/read") => Some(Ok(json!({"thread": {"environments": [
                {"environmentId": "local", "cwd": "/w"}]}}))),
        Some("fs/readFile") => Some(Ok(json!({"dataBase64": GUIDE}))),
        Some("thread/fork") => {
            let mut answer = forked();
            answer["thread"]["name"] = serde_json::Value::Null;
            Some(Ok(answer))
        }
        Some("thread/inject_items" | "thread/unsubscribe" | "turn/interrupt") => {
            Some(Ok(json!({})))
        }
        _ => None,
    });
    h.inject([
        AppEv::Backend(turn_started(FAKE_THREAD, "t1")),
        AppEv::Backend(agent_completed(
            FAKE_THREAD,
            "t1",
            "answer",
            "Read [the guide](docs/guide.md).",
        )),
        AppEv::Backend(turn_completed(FAKE_THREAD, "t1")),
    ]);
    h.advance(150);
    h.t.type_text("/side");
    h.press("enter");
    h.advance(300);
    h.quiesce();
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

#[test]
fn the_chooser_goes_when_the_window_narrows_and_does_not_come_back() {
    let mut h = side_chat();
    h.press("f12 t");
    h.advance(150);
    assert!(h.t.screen().contains("New side chat"), "{}", h.t.screen());

    h.t.resize(99, 24);
    h.advance(120);
    assert!(!h.t.screen().contains("New side chat"), "{}", h.t.screen());
    h.t.resize(120, 24);
    h.advance(120);
    assert!(!h.t.screen().contains("New side chat"), "{}", h.t.screen());
    assert!(h.t.screen().contains("Side chat"), "{}", h.t.screen());
}

#[test]
fn a_document_and_the_chooser_never_stand_together() {
    let mut h = side_chat();
    click_label(&mut h, "the guide");
    h.advance(300);
    assert!(h.t.screen().contains("hello document"), "{}", h.t.screen());

    h.press("f12 t");
    h.advance(150);
    let screen = h.t.screen();
    assert!(screen.contains("New side chat"), "{screen}");
    assert!(!screen.contains("hello document"), "{screen}");

    h.press("escape");
    h.advance(150);
    let screen = h.t.screen();
    assert!(!screen.contains("New side chat"), "{screen}");
    assert!(!screen.contains("hello document"), "{screen}");
    assert!(
        h.t.lines()[0].contains("guide.md"),
        "the tab stays: {screen}"
    );

    click_label(&mut h, "guide.md");
    h.advance(150);
    assert!(h.t.screen().contains("hello document"), "{}", h.t.screen());
}

#[test]
fn a_close_question_dismissed_from_outside_is_a_no_and_can_be_asked_again() {
    let mut h = side_chat();
    let question = "lose this temporary chat’s history";
    h.press("f12 c");
    assert!(h.t.screen().contains(question), "{}", h.t.screen());

    h.t.click(0, 0);
    h.advance(200);
    assert!(!h.t.screen().contains(question), "{}", h.t.screen());
    h.press("f12 c");
    assert!(h.t.screen().contains(question), "{}", h.t.screen());
    assert!(
        !h.fake
            .requests()
            .iter()
            .any(|request| request["method"] == "thread/unsubscribe")
    );
}
