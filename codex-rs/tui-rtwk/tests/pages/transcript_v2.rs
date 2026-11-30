// test root: pages
//! `transcript_v2::Transcript` mounted alone over a thread the fake backend filled: the rows it
//! plans, in the order the reader has them (oldest at the top, the newest at the bottom), a
//! streamed answer, and a completed turn's work folded behind its prompt.
#![allow(clippy::expect_used)]

use std::cell::Cell;

use rtwk::AnyWidget;
use rtwk::app::{AppView, ViewCx};
use rtwk::provider::{MultiProvider, Provider};

use codex_tui_core::app::AppEv;
use codex_tui_core::fixtures::builders::{
    agent_completed, agent_delta, command_completed, reasoning_completed, turn_completed,
    turn_started, user_item,
};
use codex_tui_rtwk::app::UiApp;
use codex_tui_rtwk::app::run::{localized, root};
use codex_tui_rtwk::l10n::Lang;
use codex_tui_rtwk::pages::session::transcript_v2::{Transcript, TranscriptModes};
use codex_tui_rtwk::services::backend::fake::{FAKE_THREAD, FakeServer};
use codex_tui_rtwk::services::shell::Backend;

use crate::common::{Harness, ms, start_driven};

thread_local! {
    static MODES: TranscriptModes = TranscriptModes::new();
    static FOLD: Cell<bool> = const { Cell::new(false) };
    static DETAILED: Cell<bool> = const { Cell::new(false) };
}

/// The harness app's home is the transcript of the active thread and nothing else (the providers
/// the page gives it: the thread, the screens' models, the settings and the modes).
fn view(app: &UiApp, _: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
    let ui = app.ui.thread_ui.get(app.core.session().active.as_ref());
    let mut tui = app.core.tui();
    tui.collapse_turn_details = FOLD.with(Cell::get);
    MultiProvider::new()
        .with(Provider::value_shared(app.core.session().clone()))
        .with(Provider::value_shared(app.core.active_thread()))
        .with(Provider::value_shared(app.core.screens().clone()))
        .with(Provider::value_shared(app.core.features().clone()))
        .with(Provider::value(tui).update_should_notify(|old, new| old != new))
        .with(Provider::value(MODES.with(Clone::clone)).update_should_notify(|_, _| false))
        .child(AnyWidget::from(Transcript {
            ui,
            inline_draft: false,
            blossom: false,
            detailed: DETAILED.with(Cell::get),
        }))
        .into()
}

fn mounted(fold: bool, width: u16, height: u16) -> Harness {
    mounted_as(fold, false, width, height)
}

fn mounted_as(fold: bool, detailed: bool, width: u16, height: u16) -> Harness {
    FOLD.with(|f| f.set(fold));
    DETAILED.with(|d| d.set(detailed));
    let mut h = start_driven(false, width, height);
    h.wait_idle();
    // the app stays and only its view is this file's, as `kit/view.rs` does it
    let (server, _) = FakeServer::new();
    let spare = UiApp::new(Backend::Fake(server));
    h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
    h.t.pump_for(ms(20));
    h
}

fn turn(h: &mut Harness, id: &str, prompt: &str, answers: &[&str]) {
    let mut events = vec![
        AppEv::Backend(turn_started(FAKE_THREAD, id)),
        AppEv::Backend(user_item(FAKE_THREAD, id, "prompt", prompt)),
    ];
    for (i, answer) in answers.iter().enumerate() {
        events.push(AppEv::Backend(agent_completed(
            FAKE_THREAD,
            id,
            &format!("answer-{i}"),
            answer,
        )));
    }
    events.push(AppEv::Backend(turn_completed(FAKE_THREAD, id)));
    h.inject(events);
    h.advance(100);
}

/// The row of the screen holding `text`.
fn row_of(screen: &str, text: &str) -> usize {
    screen
        .lines()
        .position(|line| line.contains(text))
        .unwrap_or_else(|| panic!("`{text}` is not on the screen:\n{screen}"))
}

#[test]
fn the_rows_come_oldest_first() {
    let mut h = mounted(false, 60, 24);
    turn(&mut h, "one", "first prompt", &["first answer"]);
    turn(&mut h, "two", "second prompt", &["second answer"]);
    let screen = h.t.screen();
    let rows = [
        "first prompt",
        "first answer",
        "second prompt",
        "second answer",
    ]
    .map(|text| row_of(&screen, text));
    assert!(rows.windows(2).all(|w| w[0] < w[1]), "{rows:?}\n{screen}");
}

/// Items that do not fill the list are at its bottom, the turn's `Worked for` row last.
#[test]
fn a_short_thread_sits_at_the_bottom_of_the_list() {
    let mut h = mounted(false, 60, 24);
    turn(&mut h, "one", "the prompt", &["the answer"]);
    let screen = h.t.screen();
    let rows: Vec<&str> = screen.lines().collect();
    let last = rows
        .iter()
        .rposition(|row| !row.trim().is_empty())
        .expect("a row");
    assert_eq!(last, rows.len() - 1, "{screen}");
    assert!(rows[last].contains("Worked for"), "{screen}");
    assert!(row_of(&screen, "the answer") < last, "{screen}");
}

#[test]
fn a_long_thread_shows_its_newest_rows() {
    let mut h = mounted(false, 60, 10);
    for n in 0..12 {
        turn(
            &mut h,
            &format!("t{n}"),
            &format!("prompt {n:02}"),
            &[&format!("answer {n:02}")],
        );
    }
    let screen = h.t.screen();
    assert!(screen.contains("answer 11"), "{screen}");
    assert!(!screen.contains("prompt 00"), "{screen}");
}

#[test]
fn a_streamed_answer_grows_in_its_row() {
    let mut h = mounted(false, 60, 24);
    h.inject([
        AppEv::Backend(turn_started(FAKE_THREAD, "live")),
        AppEv::Backend(user_item(FAKE_THREAD, "live", "prompt", "stream it")),
        AppEv::Backend(agent_delta(FAKE_THREAD, "live", "answer", "first line\n")),
    ]);
    h.advance(100);
    assert!(h.t.screen().contains("first line"), "{}", h.t.screen());
    h.inject([AppEv::Backend(agent_delta(
        FAKE_THREAD,
        "live",
        "answer",
        "second line\n",
    ))]);
    h.advance(100);
    let screen = h.t.screen();
    assert!(
        row_of(&screen, "first line") < row_of(&screen, "second line"),
        "{screen}"
    );
}

#[test]
fn a_completed_turn_folds_its_work_behind_its_prompt() {
    let mut h = mounted(true, 60, 24);
    turn(
        &mut h,
        "one",
        "check it",
        &["Intermediate progress", "The answer"],
    );
    let screen = h.t.screen();
    assert!(screen.contains("▸ Worked for"), "{screen}");
    assert!(screen.contains("The answer"), "{screen}");
    assert!(!screen.contains("Intermediate progress"), "{screen}");
    let row = row_of(&screen, "Worked for");
    let column = screen.lines().nth(row).unwrap().find("Worked").unwrap();
    h.t.click(u16::try_from(column).unwrap(), u16::try_from(row).unwrap());
    h.advance(200);
    let open = h.t.screen();
    assert!(open.contains("Intermediate progress"), "{open}");
}

/// What the list's `item_text` says, as a select-all sees it: the text of the row as it is now,
/// not as it was when the list was built.
fn selected_text(h: &mut Harness) -> String {
    MODES.with(|m| m.area.select_all());
    h.advance(50);
    MODES.with(|m| m.area.text())
}

#[test]
fn the_selectable_text_follows_a_streaming_answer() {
    let mut h = mounted(false, 60, 24);
    h.inject([
        AppEv::Backend(turn_started(FAKE_THREAD, "live")),
        AppEv::Backend(user_item(FAKE_THREAD, "live", "prompt", "stream it")),
        AppEv::Backend(agent_delta(FAKE_THREAD, "live", "answer", "alpha")),
    ]);
    h.advance(100);
    let first = selected_text(&mut h);
    assert!(first.contains("alpha"), "{first:?}");
    h.inject([AppEv::Backend(agent_delta(
        FAKE_THREAD,
        "live",
        "answer",
        " beta",
    ))]);
    h.advance(100);
    let second = selected_text(&mut h);
    assert!(second.contains("alpha beta"), "{second:?}");
}

/// A turn that is still running: two commands, no answer yet.
fn running_commands(h: &mut Harness) {
    let mut events = vec![
        AppEv::Backend(turn_started(FAKE_THREAD, "run")),
        AppEv::Backend(user_item(FAKE_THREAD, "run", "prompt", "do it")),
    ];
    for (item, command) in [("c1", "make build"), ("c2", "make test")] {
        let done = command_completed(FAKE_THREAD, "run", item, command, "ok", 0);
        events.push(AppEv::Backend(done.expect("a command")));
    }
    h.inject(events);
    h.advance(100);
}

#[test]
fn a_run_of_commands_is_one_summary_row_that_opens_on_a_tap() {
    let mut h = mounted(true, 60, 24);
    running_commands(&mut h);
    let screen = h.t.screen();
    assert!(screen.contains("Ran 2 commands"), "{screen}");
    assert!(!screen.contains("make build"), "{screen}");
    let row = row_of(&screen, "Ran 2 commands");
    let column = screen.lines().nth(row).unwrap().find("Ran").unwrap();
    h.t.click(u16::try_from(column).unwrap(), u16::try_from(row).unwrap());
    h.advance(200);
    let open = h.t.screen();
    assert!(open.contains("make build"), "{open}");
    assert!(open.contains("make test"), "{open}");
    // the summary and the open set agree: the rows stay open while the thread streams on
    h.inject([AppEv::Backend(agent_delta(
        FAKE_THREAD,
        "run",
        "answer",
        "done\n",
    ))]);
    h.advance(100);
    assert!(h.t.screen().contains("make build"), "{}", h.t.screen());
}

#[test]
fn without_the_setting_the_commands_are_their_own_rows() {
    let mut h = mounted(false, 60, 24);
    running_commands(&mut h);
    let screen = h.t.screen();
    assert!(!screen.contains("Ran 2 commands"), "{screen}");
    assert!(screen.contains("make build"), "{screen}");
}

#[test]
fn the_reasoning_summary_shows_only_in_the_detailed_transcript() {
    for (detailed, shown) in [(false, false), (true, true)] {
        let mut h = mounted_as(false, detailed, 60, 24);
        h.inject([
            AppEv::Backend(turn_started(FAKE_THREAD, "one")),
            AppEv::Backend(user_item(FAKE_THREAD, "one", "prompt", "think")),
            AppEv::Backend(
                reasoning_completed(FAKE_THREAD, "one", "r", "weighing the options")
                    .expect("a reasoning item"),
            ),
            AppEv::Backend(agent_completed(FAKE_THREAD, "one", "answer", "decided")),
            AppEv::Backend(turn_completed(FAKE_THREAD, "one")),
        ]);
        h.advance(100);
        let screen = h.t.screen();
        assert!(screen.contains("decided"), "{screen}");
        assert_eq!(screen.contains("weighing the options"), shown, "{screen}");
    }
}
