//! A file the conversation names opens in the side dock as its own tab: read through the thread's
//! backend, shown as a document, kept apart from the side chats.

use std::sync::atomic::{AtomicUsize, Ordering};

use codex_tui_core::app::AppEv;
use codex_tui_core::fixtures::builders::{agent_completed, turn_completed, turn_started};
use codex_tui_core::rpc::ServerError;
use codex_tui_rtwk::services::backend::fake::FAKE_THREAD;
use serde_json::json;

use crate::common::Harness;
use crate::side_pane::configured_workspace;
use crate::side_return::forked;

/// `# Guide\n\nhello document\n`
const GUIDE: &str = "IyBHdWlkZQoKaGVsbG8gZG9jdW1lbnQK";

/// `# Guide\n\nSee [the lib](src/lib.rs:7) here.\n`
const GUIDE_LINK: &str = "IyBHdWlkZQoKU2VlIFt0aGUgbGliXShzcmMvbGliLnJzOjcpIGhlcmUuCg==";

/// Sixty lines, `fn line01() {}` to `fn line60() {}`.
const LIB: &str = "Zm4gbGluZTAxKCkge30KZm4gbGluZTAyKCkge30KZm4gbGluZTAzKCkge30KZm4gbGluZTA0KCkge30KZm4gbGluZTA1KCkge30KZm4gbGluZTA2KCkge30KZm4gbGluZTA3KCkge30KZm4gbGluZTA4KCkge30KZm4gbGluZTA5KCkge30KZm4gbGluZTEwKCkge30KZm4gbGluZTExKCkge30KZm4gbGluZTEyKCkge30KZm4gbGluZTEzKCkge30KZm4gbGluZTE0KCkge30KZm4gbGluZTE1KCkge30KZm4gbGluZTE2KCkge30KZm4gbGluZTE3KCkge30KZm4gbGluZTE4KCkge30KZm4gbGluZTE5KCkge30KZm4gbGluZTIwKCkge30KZm4gbGluZTIxKCkge30KZm4gbGluZTIyKCkge30KZm4gbGluZTIzKCkge30KZm4gbGluZTI0KCkge30KZm4gbGluZTI1KCkge30KZm4gbGluZTI2KCkge30KZm4gbGluZTI3KCkge30KZm4gbGluZTI4KCkge30KZm4gbGluZTI5KCkge30KZm4gbGluZTMwKCkge30KZm4gbGluZTMxKCkge30KZm4gbGluZTMyKCkge30KZm4gbGluZTMzKCkge30KZm4gbGluZTM0KCkge30KZm4gbGluZTM1KCkge30KZm4gbGluZTM2KCkge30KZm4gbGluZTM3KCkge30KZm4gbGluZTM4KCkge30KZm4gbGluZTM5KCkge30KZm4gbGluZTQwKCkge30KZm4gbGluZTQxKCkge30KZm4gbGluZTQyKCkge30KZm4gbGluZTQzKCkge30KZm4gbGluZTQ0KCkge30KZm4gbGluZTQ1KCkge30KZm4gbGluZTQ2KCkge30KZm4gbGluZTQ3KCkge30KZm4gbGluZTQ4KCkge30KZm4gbGluZTQ5KCkge30KZm4gbGluZTUwKCkge30KZm4gbGluZTUxKCkge30KZm4gbGluZTUyKCkge30KZm4gbGluZTUzKCkge30KZm4gbGluZTU0KCkge30KZm4gbGluZTU1KCkge30KZm4gbGluZTU2KCkge30KZm4gbGluZTU3KCkge30KZm4gbGluZTU4KCkge30KZm4gbGluZTU5KCkge30KZm4gbGluZTYwKCkge30K";

/// `# Long`, then forty paragraphs `paragraph 01` to `paragraph 40`.
const LONG: &str = "IyBMb25nCgpwYXJhZ3JhcGggMDEKCnBhcmFncmFwaCAwMgoKcGFyYWdyYXBoIDAzCgpwYXJhZ3JhcGggMDQKCnBhcmFncmFwaCAwNQoKcGFyYWdyYXBoIDA2CgpwYXJhZ3JhcGggMDcKCnBhcmFncmFwaCAwOAoKcGFyYWdyYXBoIDA5CgpwYXJhZ3JhcGggMTAKCnBhcmFncmFwaCAxMQoKcGFyYWdyYXBoIDEyCgpwYXJhZ3JhcGggMTMKCnBhcmFncmFwaCAxNAoKcGFyYWdyYXBoIDE1CgpwYXJhZ3JhcGggMTYKCnBhcmFncmFwaCAxNwoKcGFyYWdyYXBoIDE4CgpwYXJhZ3JhcGggMTkKCnBhcmFncmFwaCAyMAoKcGFyYWdyYXBoIDIxCgpwYXJhZ3JhcGggMjIKCnBhcmFncmFwaCAyMwoKcGFyYWdyYXBoIDI0CgpwYXJhZ3JhcGggMjUKCnBhcmFncmFwaCAyNgoKcGFyYWdyYXBoIDI3CgpwYXJhZ3JhcGggMjgKCnBhcmFncmFwaCAyOQoKcGFyYWdyYXBoIDMwCgpwYXJhZ3JhcGggMzEKCnBhcmFncmFwaCAzMgoKcGFyYWdyYXBoIDMzCgpwYXJhZ3JhcGggMzQKCnBhcmFncmFwaCAzNQoKcGFyYWdyYXBoIDM2CgpwYXJhZ3JhcGggMzcKCnBhcmFncmFwaCAzOAoKcGFyYWdyYXBoIDM5CgpwYXJhZ3JhcGggNDAKCg==";

/// A picture of one pixel.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn workspace(
    file: Result<serde_json::Value, ServerError>,
    cwd: &'static str,
    environment: &'static str,
) -> Harness {
    workspace_reading(move |_| file.clone(), cwd, environment)
}

/// A workspace whose files other than the two it knows answer `file(n)`, `n` being the number of
/// reads of such files before.
fn workspace_reading(
    file: impl Fn(usize) -> Result<serde_json::Value, ServerError> + Send + Sync + 'static,
    cwd: &'static str,
    environment: &'static str,
) -> Harness {
    let reads = AtomicUsize::new(0);
    let mut h = configured_workspace(true, true, None);
    h.fake
        .respond(move |request| match request["method"].as_str() {
            Some("thread/read") => Some(Ok(json!({"thread": {"environments": [
            {"environmentId": environment, "cwd": cwd}]}}))),
            Some("fs/readFile") => match request["params"]["path"].as_str() {
                Some("/w/src/lib.rs") => Some(Ok(json!({"dataBase64": LIB}))),
                Some("/w/img/logo.png") => Some(Ok(json!({"dataBase64": PNG}))),
                _ => Some(file(reads.fetch_add(1, Ordering::SeqCst))),
            },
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
            "Read [the guide](docs/guide.md).\n\nSee [the code](src/lib.rs:50).\n\nLook at [the logo](img/logo.png).\n\nThen [the guide again](docs/guide.md:3).",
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
    click_label(h, "· guide.md");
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
    assert!(screen.contains("in /w/docs/"), "{screen}");
    assert!(
        screen.contains("This file may have moved since the"),
        "{screen}"
    );
    assert!(screen.contains("esc close"), "{screen}");
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "remote");
    open_guide(&mut h);
    let screen = h.t.screen();
    assert!(
        screen.contains("File previews require a workspace on"),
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

fn click_in_row(h: &mut Harness, row: usize, label: &str) {
    let lines = h.t.lines();
    let x = lines[row]
        .find(label)
        .map(|at| lines[row][..at].chars().count())
        .unwrap_or_else(|| panic!("missing {label} in row {row}:\n{}", h.t.screen()));
    h.t.click(x as u16, row as u16);
    h.advance(150);
}

#[test]
fn a_link_with_a_position_opens_the_source_at_its_line() {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "local");
    click_label(&mut h, "the code");
    h.advance(300);
    let screen = h.t.screen();
    assert!(screen.contains("fn line50() {}"), "{screen}");
    assert!(!screen.contains("fn line01() {}"), "{screen}");
    assert!(screen.contains("lib.rs"), "{screen}");
}

#[test]
fn a_markdown_file_named_with_a_position_is_shown_as_source() {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "local");
    click_label(&mut h, "the guide again");
    h.advance(300);
    let screen = h.t.screen();
    assert!(screen.contains("hello document"), "{screen}");
    assert!(screen.contains("1 # Guide"), "{screen}");
}

#[test]
fn a_picture_opens_as_a_tab_that_is_no_failure() {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "local");
    click_label(&mut h, "the logo");
    h.advance(300);
    let screen = h.t.screen();
    assert!(screen.contains("logo.png"), "{screen}");
    assert!(!screen.contains("Could not open"), "{screen}");
    assert!(!screen.contains("Opening"), "{screen}");
}

#[test]
fn in_a_narrow_window_the_document_takes_the_whole_area_and_escape_gives_it_back() {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "local");
    h.t.resize(80, 24);
    h.advance(150);
    click_label(&mut h, "the guide");
    h.advance(300);
    let screen = h.t.screen();
    assert!(screen.contains("hello document"), "{screen}");
    assert!(!screen.contains("Read the guide"), "{screen}");
    h.press("escape");
    h.advance(150);
    let screen = h.t.screen();
    assert!(!screen.contains("hello document"), "{screen}");
    assert!(screen.contains("Read the guide"), "{screen}");
}

fn with_side_chat() -> Harness {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "local");
    h.t.type_text("/side");
    h.press("enter");
    h.advance(300);
    h.quiesce();
    h
}

#[test]
fn the_document_and_the_side_chat_are_tabs_of_their_own_and_each_returns_as_it_was() {
    let mut h = with_side_chat();
    h.t.type_text("side draft");
    h.advance(120);
    click_label(&mut h, "the guide");
    h.advance(300);
    let screen = h.t.screen();
    assert!(screen.contains("hello document"), "{screen}");
    assert!(!screen.contains("side draft"), "{screen}");
    let strip = h.t.lines()[0].clone();
    assert!(
        strip.contains("Side chat") && strip.contains("guide.md"),
        "{strip}"
    );

    click_in_row(&mut h, 0, "Side chat");
    h.advance(150);
    let screen = h.t.screen();
    assert!(!screen.contains("hello document"), "{screen}");
    assert!(screen.contains("side draft"), "{screen}");
    let strip = h.t.lines()[0].clone();
    assert!(
        strip.contains("guide.md"),
        "the document tab stays: {strip}"
    );

    click_in_row(&mut h, 0, "guide.md");
    h.advance(150);
    let screen = h.t.screen();
    assert!(screen.contains("hello document"), "{screen}");
    assert!(!screen.contains("side draft"), "{screen}");
    assert!(!screen.contains("Opening"), "{screen}");
    assert_eq!(
        methods(&h),
        ["thread/read", "thread/read", "fs/readFile", "thread/read"],
        "the tab selected again is not read again: {screen}"
    );

    h.press("escape");
    h.advance(150);
    let screen = h.t.screen();
    assert!(!screen.contains("hello document"), "{screen}");
    assert!(screen.contains("side draft"), "{screen}");
    let strip = h.t.lines()[0].clone();
    assert!(!strip.contains("guide.md"), "closed: {strip}");
}

#[test]
fn a_link_tapped_in_a_markdown_document_opens_its_file_as_another_tab() {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE_LINK})), "/w", "local");
    click_label(&mut h, "the guide");
    h.advance(300);
    assert!(h.t.screen().contains("See the lib"), "{}", h.t.screen());
    click_label(&mut h, "the lib");
    h.advance(300);
    let screen = h.t.screen();
    assert!(screen.contains("fn line07() {}"), "{screen}");
    let strip = h.t.lines()[0].clone();
    assert!(
        strip.contains("guide.md") && strip.contains("lib.rs"),
        "{strip}"
    );
}

fn missing() -> Result<serde_json::Value, ServerError> {
    Err(ServerError {
        code: None,
        data: None,
        message: "No such file or directory (os error 2)".to_owned(),
    })
}

fn reads(h: &Harness) -> usize {
    methods(h)
        .iter()
        .filter(|method| *method == "fs/readFile")
        .count()
}

#[test]
fn a_file_that_failed_is_read_again_when_its_link_is_tapped_again() {
    let mut h = workspace_reading(
        |n| {
            if n == 0 {
                missing()
            } else {
                Ok(json!({"dataBase64": GUIDE}))
            }
        },
        "/w",
        "local",
    );
    click_label(&mut h, "the guide");
    h.advance(300);
    let screen = h.t.screen();
    assert!(screen.contains("File not found"), "{screen}");
    assert_eq!(reads(&h), 1, "{screen}");
    click_label(&mut h, "the guide");
    h.advance(300);
    let screen = h.t.screen();
    assert_eq!(reads(&h), 2, "{screen}");
    assert!(screen.contains("hello document"), "{screen}");
    assert!(!screen.contains("File not found"), "{screen}");
}

#[test]
fn the_chooser_opens_a_file_where_it_begins_whatever_position_a_link_gave() {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "local");
    h.press("f12 t");
    h.advance(150);
    click_label(&mut h, "· lib.rs");
    h.advance(300);
    let screen = h.t.screen();
    assert!(screen.contains("fn line01() {}"), "{screen}");
    assert!(!screen.contains("fn line50() {}"), "{screen}");
}

fn paragraphs(screen: &str) -> Vec<String> {
    screen
        .split("paragraph ")
        .skip(1)
        .filter_map(|rest| rest.get(..2).map(str::to_owned))
        .collect()
}

#[test]
fn a_tab_selected_again_keeps_its_file_and_where_it_was_read() {
    let mut h = workspace(Ok(json!({"dataBase64": LONG})), "/w", "local");
    click_label(&mut h, "the guide");
    h.advance(300);
    for _ in 0..3 {
        h.press("pagedown");
        h.advance(60);
    }
    let before = paragraphs(&h.t.screen());
    assert!(
        !before.is_empty() && before.first().is_some_and(|first| first != "01"),
        "{}",
        h.t.screen()
    );
    click_label(&mut h, "the code");
    h.advance(300);
    assert!(h.t.screen().contains("fn line50() {}"), "{}", h.t.screen());
    let asked = methods(&h).len();
    click_in_row(&mut h, 0, "guide.md");
    h.advance(300);
    let screen = h.t.screen();
    assert!(!screen.contains("Opening"), "{screen}");
    assert_eq!(paragraphs(&screen), before, "{screen}");
    assert_eq!(methods(&h).len(), asked, "no read again: {screen}");
    assert_eq!(reads(&h), 2, "{screen}");
}

/// The rightmost cell of the dock's reader rows, which carry the oracle's scroll arrows.
fn arrows(h: &Harness) -> (bool, bool) {
    let lines = h.t.lines();
    let column = |glyph: char| {
        lines
            .iter()
            .any(|line| line.trim_end().ends_with(glyph) && line.chars().count() > 60)
    };
    (column('\u{2191}'), column('\u{2193}'))
}

#[test]
fn a_long_document_shows_arrows_where_there_is_more_to_read() {
    let mut h = workspace(Ok(json!({"dataBase64": LONG})), "/w", "local");
    click_label(&mut h, "the guide");
    h.advance(300);
    assert_eq!(arrows(&h), (false, true), "{}", h.t.screen());
    for _ in 0..2 {
        h.press("pagedown");
        h.advance(60);
    }
    assert_eq!(arrows(&h), (true, true), "{}", h.t.screen());
    for _ in 0..30 {
        h.press("pagedown");
        h.advance(30);
    }
    assert_eq!(arrows(&h), (true, false), "{}", h.t.screen());
}

#[test]
fn a_source_document_shows_arrows_the_same_way() {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "local");
    click_label(&mut h, "the code");
    h.advance(300);
    // line 50 of 60 is shown with the end of the file below it in the window
    assert_eq!(arrows(&h), (true, false), "{}", h.t.screen());
    h.press("home");
    h.advance(100);
    assert_eq!(arrows(&h), (false, true), "{}", h.t.screen());
}

#[test]
fn the_chooser_lists_the_files_under_a_heading_with_their_folders() {
    let mut h = workspace(Ok(json!({"dataBase64": GUIDE})), "/w", "local");
    h.press("f12 t");
    h.advance(150);
    let screen = h.t.screen();
    assert!(screen.contains("Files  3"), "{screen}");
    assert!(screen.contains("· guide.md  docs"), "{screen}");
    assert!(screen.contains("· lib.rs  src"), "{screen}");
    assert!(screen.contains("· logo.png  img"), "{screen}");
}
