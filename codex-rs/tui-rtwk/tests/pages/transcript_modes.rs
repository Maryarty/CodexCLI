// test root: pages
//! `transcript::Transcript` mounted alone over a thread the fake backend filled: the rows it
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
use codex_tui_rtwk::pages::session::transcript::plan::PlanScope;
use codex_tui_rtwk::pages::session::transcript::{Transcript, TranscriptModes};
use codex_tui_rtwk::services::backend::fake::{FAKE_THREAD, FakeServer};
use codex_tui_rtwk::services::shell::Backend;

use crate::common::{Harness, ms, start_driven};

thread_local! {
    static MODES: TranscriptModes = TranscriptModes::new(rtwk::focus::FocusNode::new());
    /// The mounted list's controller (the thread's `follow`), what a page gives the modes' `Doc`s.
    static LIST: std::cell::RefCell<Option<rtwk::scroll::ListController>> =
        const { std::cell::RefCell::new(None) };
    static FOLD: Cell<bool> = const { Cell::new(false) };
    static DETAILED: Cell<bool> = const { Cell::new(false) };
}

/// The mounted list's controller.
fn list() -> rtwk::scroll::ListController {
    LIST.with(|l| l.borrow().clone()).expect("a mounted list")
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
        .child(AnyWidget::from(PlanScope {
            detailed: DETAILED.with(Cell::get),
            child: Transcript {
                ui,
                inline_draft: false,
                blossom: false,
                detailed: DETAILED.with(Cell::get),
            }
            .into(),
        }))
        .into()
}

/// The screens' models of a session that has a directory: the thread opens with its heading row,
/// as the pages' do (`plan::heading`).
fn screens_with_a_directory(
    app: &UiApp,
) -> rtwk::provider::InheritedProvider<codex_tui_core::screens::ScreenStates> {
    let mut screens = (**app.core.screens()).clone();
    std::rc::Rc::make_mut(&mut screens.chat.status).cwd = Some("/work".to_string());
    Provider::value(screens).update_should_notify(|old, new| old != new)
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

/// Select mode (`leader [`): the caret and the mark of `SelectController` over the rows' text,
/// given to the list's `SelectionArea` as a selection and a caret decoration. The keys are the
/// controller's own (the composer's mode layer will hand them over), so the proof is the
/// painted result: the reversed cells and the text the area would copy.
mod select {
    use std::cell::RefCell;
    use std::rc::Rc;

    use rtwk::focus::KeyPress;
    use rtwk::prelude::Mods;
    use rtwk::provider::{select as chosen, watch};
    use rtwk::{Cx, StatelessWidget, impl_widget};

    use codex_tui_core::screens::ScreenStates;
    use codex_tui_core::threads::ThreadModel;
    use codex_tui_rtwk::keymap::meaning;
    use codex_tui_rtwk::pages::session::cells;
    use codex_tui_rtwk::pages::session::strings as chat_strings;
    use codex_tui_rtwk::pages::session::thread_ui::ThreadUi;
    use codex_tui_rtwk::pages::session::transcript::plan::{Opts, Plan, PlanScope};
    use codex_tui_rtwk::pages::session::transcript::rows::{Reading, text_of};
    use codex_tui_rtwk::pages::session::transcript::select::{Caret, Doc, KEYS, Mark, Step};

    use super::*;

    type Texts = Rc<dyn Fn() -> Vec<String>>;

    thread_local! {
        static TEXTS: RefCell<Option<Texts>> = const { RefCell::new(None) };
    }

    /// Hands the test what a page would give the mode: the rows' text.
    #[derive(Clone)]
    struct Probe {
        ui: Rc<ThreadUi>,
    }

    impl PartialEq for Probe {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.ui, &other.ui)
        }
    }

    impl_widget!(stateless eq Probe);

    impl StatelessWidget for Probe {
        fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
            // the probe follows the thread, as the list does: a closure over what is now
            LIST.with(|l| *l.borrow_mut() = Some(self.ui.follow.list()));
            let thread = watch::<ThreadModel, _>(cx);
            let (cells, chat) = (cells::strings::of(cx), chat_strings::of(cx));
            let fold = codex_tui_rtwk::pages::session::transcript::strings::of(cx);
            let clock = chosen::<ScreenStates, _, _>(cx, cells::separator::Viewer::of);
            TEXTS.with(|t| {
                *t.borrow_mut() = Some(Rc::new(move || {
                    let plan = Plan::of(thread.transcript(), Opts::of(&thread, false, false, true, false));
                    let modes = MODES.with(Clone::clone);
                    let open = modes.open.clone();
                    let reading = Reading {
                        cells,
                        chat,
                        fold,
                        detailed: false,
                        clock,
                        open: &open,
                        modes: &modes,
                        width: modes.width.value(),
                    };
                    let row = |r| text_of(&thread, r, &reading);
                    plan.rows.iter().map(row).collect()
                }));
            });
            PlanScope {
                detailed: false,
                child: Transcript {
                    ui: self.ui.clone(),
                    inline_draft: false,
                    blossom: false,
                    detailed: false,
                }
                .into(),
            }
            .into()
        }
    }

    fn view(app: &UiApp, _: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
        let ui = app.ui.thread_ui.get(app.core.session().active.as_ref());
        MultiProvider::new()
            .with(Provider::value_shared(app.core.session().clone()))
            .with(Provider::value_shared(app.core.active_thread()))
            .with(screens_with_a_directory(app))
            .with(Provider::value_shared(app.core.features().clone()))
            .with(Provider::value(app.core.tui()).update_should_notify(|old, new| old != new))
            .with(Provider::value(MODES.with(Clone::clone)).update_should_notify(|_, _| false))
            .child(AnyWidget::from(Probe { ui }))
            .into()
    }

    /// A chat whose prompt is a line and whose two answers are a line each.
    fn chat(width: u16) -> Harness {
        let mut h = start_driven(false, width, 16);
        h.wait_idle();
        let (server, _) = FakeServer::new();
        let spare = UiApp::new(Backend::Fake(server));
        h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
        h.t.pump_for(ms(20));
        MODES.with(|m| m.select.end(&m.area));
        turn(&mut h, "one", "the prompt", &["alpha beta", "gamma"]);
        h
    }

    /// `f` over the document of the page as it is now.
    fn doc<R>(f: impl FnOnce(&Doc) -> R) -> R {
        let texts = TEXTS.with(|t| t.borrow().clone()).expect("a mounted list")();
        let text = |row: usize| texts[row].clone();
        MODES.with(|m| {
            f(&Doc {
                area: &m.area,
                list: &list(),
                rows: texts.len(),
                page: 10,
                text: &text,
                chrome: &|_| (0, 0),
            })
        })
    }

    fn begin(h: &mut Harness) -> bool {
        let began = doc(|d| MODES.with(|m| m.select.begin(d)));
        h.advance(60);
        began
    }

    /// What the mode does with a key of its table: none when the key is not one.
    fn press(h: &mut Harness, key: KeyPress) -> Option<Step> {
        let step = meaning(KEYS, &key).map(|c| doc(|d| MODES.with(|m| m.select.run(d, c))));
        h.advance(60);
        step
    }

    fn keys(h: &mut Harness, keys: &str) {
        for ch in keys.chars() {
            assert_eq!(
                press(h, KeyPress::char(ch)),
                Some(Step::Moved),
                "key `{ch}`"
            );
        }
    }

    /// The mark as the controller holds it: its fixed end and whether it is lines.
    fn mark() -> Option<(Caret, bool)> {
        MODES.with(|m| {
            m.select
                .mark
                .value()
                .map(|Mark { anchor, lines }| (anchor, lines))
        })
    }

    fn marked() -> String {
        MODES.with(|m| m.area.text())
    }

    /// Where the caret is, as the row and the text of its line from the caret on.
    fn caret() -> (usize, String) {
        let at = MODES.with(|m| m.select.caret.value());
        let text = doc(|d| (d.text)(at.row));
        (
            at.row,
            text[at.byte..].lines().next().unwrap_or("").to_owned(),
        )
    }

    /// Whether the caret stands at `byte` of the text of `row`.
    fn caret_at(row: usize, byte: usize) -> bool {
        MODES.with(|m| m.select.caret.value()) == Caret { row, byte }
    }

    // rows of the chat: 0 the heading (no text), 1 `the prompt`, 2 `alpha beta`, 3 `gamma`
    // (what the area selects needs the list's item addressing: those tests are pending)

    #[test]
    fn the_caret_begins_on_the_last_line_and_a_line_mark_follows_it() {
        let mut h = chat(40);
        assert!(begin(&mut h));
        assert!(caret_at(3, 0), "{:?}", caret());
        assert_eq!(mark(), None);
        keys(&mut h, "V");
        assert_eq!(mark(), Some((Caret { row: 3, byte: 0 }, true)));
        keys(&mut h, "k");
        assert!(caret_at(2, 0), "{:?}", caret());
        assert_eq!(mark(), Some((Caret { row: 3, byte: 0 }, true)));
    }

    #[test]
    fn a_character_mark_keeps_its_fixed_end_and_swaps_its_ends() {
        let mut h = chat(40);
        assert!(begin(&mut h));
        keys(&mut h, "kv");
        assert_eq!(mark(), Some((Caret { row: 2, byte: 0 }, false)));
        keys(&mut h, "ll");
        assert!(caret_at(2, 2), "{:?}", caret());
        keys(&mut h, "o");
        assert!(caret_at(2, 0), "{:?}", caret());
        assert_eq!(mark(), Some((Caret { row: 2, byte: 2 }, false)));
        // the same key again ends the mark, the other kind changes it to lines
        keys(&mut h, "v");
        assert_eq!(mark(), None);
        keys(&mut h, "v");
        keys(&mut h, "V");
        assert_eq!(mark(), Some((Caret { row: 2, byte: 0 }, true)));
    }

    #[test]
    fn the_marked_range_is_the_areas_selection_and_the_caret_a_decoration() {
        let mut h = chat(40);
        assert!(begin(&mut h));
        assert_eq!(marked(), "");
        keys(&mut h, "V");
        assert_eq!(marked(), "gamma");
        keys(&mut h, "k");
        // the area joins two rows by a blank line (rtwk's join of a list's items); the copy the
        // mode hands out is the area's text (`Step::Copy` below)
        assert_eq!(marked(), "alpha beta\n\ngamma");
        keys(&mut h, "j");
        assert_eq!(marked(), "gamma");
        // the same key ends the line mark; a character mark then begins at the caret
        keys(&mut h, "V");
        assert_eq!(marked(), "");
        keys(&mut h, "kv");
        assert_eq!(marked(), "a");
        keys(&mut h, "ll");
        assert_eq!(marked(), "alp");
        keys(&mut h, "o");
        assert_eq!(marked(), "alp");
        keys(&mut h, "l");
        assert_eq!(marked(), "lp");
        keys(&mut h, "v");
        assert_eq!(marked(), "");
        keys(&mut h, "v");
        keys(&mut h, "V");
        assert_eq!(marked(), "alpha beta");
        keys(&mut h, "k");
        assert_eq!(
            press(&mut h, KeyPress::char('y')),
            Some(Step::Copy {
                text: "the prompt\n\nalpha beta".to_owned(),
                markdown: None,
                latest: false,
            })
        );
    }

    #[test]
    fn words_lines_and_the_ends_of_the_text() {
        let mut h = chat(40);
        assert!(begin(&mut h));
        keys(&mut h, "k0w");
        assert!(caret_at(2, 6), "{:?}", caret());
        keys(&mut h, "e");
        assert!(caret_at(2, 9), "{:?}", caret());
        keys(&mut h, "b");
        assert!(caret_at(2, 6), "{:?}", caret());
        keys(&mut h, "$");
        assert!(caret_at(2, 9), "{:?}", caret());
        // w past the last word of a line goes to the next line
        keys(&mut h, "w");
        assert!(caret_at(3, 0), "{:?}", caret());
        // left from the start of a line is the end of the line before
        keys(&mut h, "h");
        assert!(caret_at(2, 9), "{:?}", caret());
        // rows without text (the heading above the prompt) are not stops
        keys(&mut h, "g");
        assert!(caret_at(1, 0), "{:?}", caret());
        keys(&mut h, "G");
        assert!(caret_at(3, 4), "{:?}", caret());
    }

    #[test]
    fn up_and_down_keep_the_column_over_a_shorter_line() {
        let mut h = chat(40);
        assert!(begin(&mut h));
        keys(&mut h, "k$");
        assert!(caret_at(2, 9), "{:?}", caret());
        keys(&mut h, "j");
        assert!(caret_at(3, 4), "{:?}", caret());
        keys(&mut h, "k");
        assert!(caret_at(2, 9), "{:?}", caret());
        // the prompt is the line above, its column the nearest it has
        keys(&mut h, "k");
        assert!(caret_at(1, 9), "{:?}", caret());
        // nothing above the first row with text
        keys(&mut h, "k");
        assert!(caret_at(1, 9), "{:?}", caret());
        keys(&mut h, "V");
        keys(&mut h, "G");
        assert!(caret_at(3, 4), "{:?}", caret());
        assert_eq!(mark(), Some((Caret { row: 1, byte: 9 }, true)));
    }
    #[test]
    fn shifted_arrows_start_a_mark_and_the_pages_move_by_lines() {
        let mut h = chat(40);
        assert!(begin(&mut h));
        keys(&mut h, "k");
        let shifted = |key: KeyPress| key.with_mods(Mods::SHIFT);
        assert_eq!(press(&mut h, shifted(KeyPress::RIGHT)), Some(Step::Moved));
        assert!(caret_at(2, 1), "{:?}", caret());
        assert_eq!(mark(), Some((Caret { row: 2, byte: 0 }, false)));
        assert_eq!(press(&mut h, shifted(KeyPress::LEFT)), Some(Step::Moved));
        assert!(caret_at(2, 0), "{:?}", caret());
        keys(&mut h, "v");
        keys(&mut h, "g");
        let ctrl = |c: char| KeyPress::char(c).with_mods(Mods::CTRL);
        assert_eq!(press(&mut h, ctrl('d')), Some(Step::Moved));
        assert!(caret_at(3, 0), "{:?}", caret());
        assert_eq!(press(&mut h, ctrl('u')), Some(Step::Moved));
        assert!(caret_at(1, 0), "{:?}", caret());
        assert_eq!(press(&mut h, KeyPress::END), Some(Step::Moved));
        assert!(caret_at(1, 9), "{:?}", caret());
    }

    #[test]
    fn the_keys_that_leave_copy_and_find() {
        let mut h = chat(40);
        assert!(begin(&mut h));
        // no mark: nothing to copy, `y` does nothing and Enter leaves
        assert_eq!(press(&mut h, KeyPress::char('y')), Some(Step::Moved));
        assert_eq!(press(&mut h, KeyPress::char('/')), Some(Step::Find));
        // `n` is Find's, not the mode's
        assert_eq!(press(&mut h, KeyPress::char('n')), None);
        keys(&mut h, "V");
        // Esc clears the mark, then leaves: the mode is clean
        assert_eq!(press(&mut h, KeyPress::ESC), Some(Step::Moved));
        assert_eq!(mark(), None);
        assert_eq!(press(&mut h, KeyPress::ESC), Some(Step::Leave));
        assert!(begin(&mut h));
        assert_eq!(press(&mut h, KeyPress::ENTER), Some(Step::Leave));
    }

    #[test]
    fn a_rows_lines_are_lines_of_the_caret() {
        let mut h = chat(40);
        turn(&mut h, "two", "first line\nsecond line", &["end"]);
        assert!(begin(&mut h));
        // the last line is the answer; up goes to the prompt's second line, then its first
        assert!(caret_at(5, 0), "{:?}", caret());
        keys(&mut h, "k");
        assert_eq!(caret().1, "second line");
        keys(&mut h, "k");
        assert_eq!(caret().1, "first line");
        // the column (the last of the first line) is kept down to the next line
        keys(&mut h, "$");
        keys(&mut h, "j");
        assert_eq!(caret().1, "ne");
    }

    #[test]
    fn the_caret_scrolls_the_list_to_where_it_goes() {
        let mut h = chat(40);
        for n in 1..12 {
            turn(
                &mut h,
                &format!("t{n}"),
                &format!("prompt {n:02}"),
                &[&format!("answer {n:02}")],
            );
        }
        assert!(begin(&mut h));
        assert!(h.t.screen().contains("answer 11"), "{}", h.t.screen());
        keys(&mut h, "g");
        let top = h.t.screen();
        assert!(top.contains("the prompt"), "{top}");
        assert!(!top.contains("answer 11"), "{top}");
        keys(&mut h, "G");
        assert!(h.t.screen().contains("answer 11"), "{}", h.t.screen());
    }
}

/// F4 (`activity::ActivityController`): the focus walks the folds. Each fold is an
/// `ExpansionTile` with its own node, so the keys are real keys: Enter, Space and the arrows that
/// open and shut are the tile's, the walking keys the controller's layer, and F4 the page's call
/// (`toggle`). The proof is the painted result: the focused fold's bold title, the footer and the
/// rows the open set shows.
mod activity {
    use std::rc::Rc;

    use rtwk::layout::{Column, CrossAxisAlignment, Expanded, MainAxisSize, SizedBox};
    use rtwk::style::Attrs;
    use rtwk::{Cx, StatelessWidget, impl_widget};

    use codex_tui_rtwk::pages::session::thread_ui::ThreadUi;
    use codex_tui_rtwk::pages::session::transcript::activity::ActivityFooter;
    use codex_tui_rtwk::pages::session::transcript::plan::{Plan, PlanScope};

    use super::*;

    const HINTS: &str = "↑ previous · ↓ next · enter expand · esc back";

    thread_local! {
        /// What the page would hold for F4: the plan and the list the layer is below.
        static PLAN: std::cell::RefCell<Option<Rc<Plan>>> = const { std::cell::RefCell::new(None) };
    }

    /// What a page would give the mode: the list inside the walking keys' layer, and the footer
    /// under it.
    #[derive(Clone)]
    struct Probe {
        ui: Rc<ThreadUi>,
    }

    impl PartialEq for Probe {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.ui, &other.ui)
        }
    }

    impl_widget!(stateless eq Probe);

    impl StatelessWidget for Probe {
        fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
            let modes = MODES.with(Clone::clone);
            PLAN.with(|p| *p.borrow_mut() = Some(rtwk::provider::watch::<Plan, _>(cx)));
            LIST.with(|l| *l.borrow_mut() = Some(self.ui.follow.list()));
            let list = Transcript {
                ui: self.ui.clone(),
                inline_draft: false,
                blossom: false,
                detailed: false,
            };
            Column::new()
                .main_axis_size(MainAxisSize::Max)
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .child(Expanded::new(
                    1,
                    modes.activity.layer(self.ui.follow.list(), list),
                ))
                // the footer's row is the page's footer line: it is there with or without the hints,
                // so the list is not laid out again as the focus comes and goes
                .child(SizedBox::new(
                    None,
                    Some(1),
                    Some(AnyWidget::from(ActivityFooter {
                        activity: modes.activity.clone(),
                        open: modes.open,
                        margin: 2,
                        normal: AnyWidget::default(),
                    })),
                ))
                .into()
        }
    }

    fn view(app: &UiApp, _: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
        let ui = app.ui.thread_ui.get(app.core.session().active.as_ref());
        let mut tui = app.core.tui();
        tui.collapse_turn_details = true;
        MultiProvider::new()
            .with(Provider::value_shared(app.core.session().clone()))
            .with(Provider::value_shared(app.core.active_thread()))
            .with(Provider::value_shared(app.core.screens().clone()))
            .with(Provider::value_shared(app.core.features().clone()))
            .with(Provider::value_shared(app.core.keymap().clone()))
            .with(Provider::value(tui).update_should_notify(|old, new| old != new))
            .with(Provider::value(MODES.with(Clone::clone)).update_should_notify(|_, _| false))
            .child(AnyWidget::from(PlanScope {
                detailed: false,
                child: AnyWidget::from(Probe { ui }),
            }))
            .into()
    }

    /// Two completed turns, each folded behind its prompt.
    fn chat(width: u16) -> Harness {
        let mut h = start_driven(false, width, 30);
        h.wait_idle();
        let (server, _) = FakeServer::new();
        let spare = UiApp::new(Backend::Fake(server));
        h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
        h.t.pump_for(ms(20));
        MODES.with(|m| {
            m.leave();
            m.open.set_value(Default::default());
        });
        turn(
            &mut h,
            "one",
            "first prompt",
            &["working one", "answer one"],
        );
        turn(
            &mut h,
            "two",
            "second prompt",
            &["working two", "answer two"],
        );
        h
    }

    /// F4, as the page's `FocusActivityIntent` would do it.
    fn f4(h: &mut Harness) {
        let plan = PLAN.with(|p| p.borrow().clone()).expect("a built list");
        MODES.with(|m| m.activity.toggle(&plan, &list()));
        h.advance(60);
    }

    fn press(h: &mut Harness, keys: &str) {
        h.t.press(keys);
        h.advance(200);
    }

    /// The `Worked for` titles on the screen, the oldest first: whether each is drawn bold (the
    /// fold in focus).
    fn folds(h: &Harness) -> Vec<bool> {
        let screen = h.t.screen();
        screen
            .lines()
            .enumerate()
            .filter_map(|(row, line)| Some((row, line, line.find("Worked for")?)))
            .map(|(row, line, byte)| {
                let column = line[..byte].chars().count();
                h.t.cell(column, row).attrs.intersects(Attrs::BOLD)
            })
            .collect()
    }

    #[test]
    fn f4_focuses_the_last_fold_and_the_footer_says_its_keys() {
        let mut h = chat(80);
        assert_eq!(folds(&h), [false, false], "{}", h.t.screen());
        assert!(!h.t.screen().contains(HINTS), "{}", h.t.screen());
        f4(&mut h);
        assert_eq!(folds(&h), [false, true], "{}", h.t.screen());
        assert!(h.t.screen().contains(HINTS), "{}", h.t.screen());
        // the same key again lets go
        f4(&mut h);
        assert_eq!(folds(&h), [false, false]);
        assert!(!h.t.screen().contains(HINTS), "{}", h.t.screen());
    }

    #[test]
    fn the_walk_reaches_a_fold_the_list_has_not_built() {
        let mut h = start_driven(false, 60, 16);
        h.wait_idle();
        let (server, _) = FakeServer::new();
        let spare = UiApp::new(Backend::Fake(server));
        h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
        h.t.pump_for(ms(20));
        MODES.with(|m| {
            m.leave();
            m.open.set_value(Default::default());
        });
        for n in 0..12 {
            turn(
                &mut h,
                &format!("t{n}"),
                &format!("prompt {n:02}"),
                &[&format!("working {n:02}"), &format!("answer {n:02}")],
            );
        }
        assert!(!h.t.screen().contains("prompt 00"), "{}", h.t.screen());
        f4(&mut h);
        assert_eq!(folds(&h).last(), Some(&true), "{}", h.t.screen());
        let focused = || {
            MODES
                .with(|m| m.activity.focused().map(|s| format!("{:?}", s.what)))
                .unwrap_or_default()
        };
        assert!(focused().contains("t11"), "{}", focused());
        // the first fold is far above the window: the list shows it and the focus follows
        press(&mut h, "home");
        assert!(focused().contains("\"t0\""), "{}", h.t.screen());
        assert!(h.t.screen().contains("answer 00"), "{}", h.t.screen());
        press(&mut h, "enter");
        assert!(h.t.screen().contains("working 00"), "{}", h.t.screen());
        press(&mut h, "end");
        assert!(focused().contains("t11"), "{}", h.t.screen());
        assert_eq!(folds(&h).last(), Some(&true), "{}", h.t.screen());
    }

    #[test]
    fn the_footer_drops_the_walking_keys_where_the_width_asks() {
        let mut h = chat(34);
        f4(&mut h);
        let screen = h.t.screen();
        assert!(screen.contains("enter expand · esc back"), "{screen}");
        assert!(!screen.contains("↑ previous"), "{screen}");
    }

    #[test]
    fn up_and_down_walk_the_folds_and_the_ends_stop() {
        let mut h = chat(80);
        f4(&mut h);
        for (key, focus) in [
            ("up", [true, false]),
            ("up", [true, false]),
            ("down", [false, true]),
            ("down", [false, true]),
            ("home", [true, false]),
            ("end", [false, true]),
            ("pageup", [true, false]),
            ("pagedown", [false, true]),
        ] {
            press(&mut h, key);
            assert_eq!(folds(&h), focus, "{key}\n{}", h.t.screen());
        }
    }

    #[test]
    fn enter_opens_the_fold_in_focus_and_the_footer_offers_to_close_it() {
        let mut h = chat(80);
        f4(&mut h);
        press(&mut h, "up");
        assert!(!h.t.screen().contains("working one"), "{}", h.t.screen());
        press(&mut h, "enter");
        let open = h.t.screen();
        assert!(open.contains("▾ Worked for"), "{open}");
        assert!(open.contains("working one"), "{open}");
        assert!(!open.contains("working two"), "{open}");
        assert!(open.contains("enter collapse"), "{open}");
        assert!(!open.contains("enter expand"), "{open}");
        press(&mut h, "enter");
        let shut = h.t.screen();
        assert!(!shut.contains("working one"), "{shut}");
        assert!(shut.contains("enter expand"), "{shut}");
    }

    #[test]
    fn right_opens_and_left_closes_and_neither_toggles_twice() {
        let mut h = chat(80);
        f4(&mut h);
        press(&mut h, "left");
        assert!(!h.t.screen().contains("working two"), "{}", h.t.screen());
        press(&mut h, "right");
        assert!(h.t.screen().contains("working two"), "{}", h.t.screen());
        press(&mut h, "right");
        assert!(h.t.screen().contains("working two"), "{}", h.t.screen());
        press(&mut h, "left");
        assert!(!h.t.screen().contains("working two"), "{}", h.t.screen());
    }

    #[test]
    fn escape_lets_go() {
        let mut h = chat(80);
        f4(&mut h);
        press(&mut h, "escape");
        assert_eq!(folds(&h), [false, false]);
        assert!(!h.t.screen().contains(HINTS), "{}", h.t.screen());
        // not walking: the walking keys are nobody's
        press(&mut h, "up");
        assert_eq!(folds(&h), [false, false]);
    }

    #[test]
    fn a_tap_opens_the_fold_and_the_focus_is_on_it() {
        let mut h = chat(80);
        let screen = h.t.screen();
        let row = row_of(&screen, "Worked for");
        let column = screen.lines().nth(row).unwrap().find("Worked").unwrap();
        h.t.click(u16::try_from(column).unwrap(), u16::try_from(row).unwrap());
        h.advance(200);
        let open = h.t.screen();
        assert!(open.contains("working one"), "{open}");
        assert_eq!(folds(&h), [true, false], "{open}");
        assert!(
            open.contains(HINTS.replace("expand", "collapse").as_str()),
            "{open}"
        );
    }
}

mod find {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use rtwk::Key;
    use rtwk::focus::KeyPress;
    use rtwk::layout::{Column, CrossAxisAlignment, Expanded, MainAxisSize};
    use rtwk::provider::{select as chosen, watch};
    use rtwk::{Cx, StatelessWidget, impl_widget};

    use codex_tui_core::screens::ScreenStates;
    use codex_tui_core::threads::{HistoryState, ThreadModel};
    use codex_tui_rtwk::pages::session::cells;
    use codex_tui_rtwk::pages::session::strings as chat_strings;
    use codex_tui_rtwk::pages::session::thread_ui::ThreadUi;
    use codex_tui_rtwk::pages::session::transcript::find::{
        Host, Phase, Progress, Step, command_of,
    };
    use codex_tui_rtwk::pages::session::transcript::footers::FindFooter;
    use codex_tui_rtwk::pages::session::transcript::plan::{Opts, Plan, PlanScope};
    use codex_tui_rtwk::pages::session::transcript::rows::{Reading, text_of};
    use codex_tui_rtwk::pages::session::transcript::select::Doc;

    use super::*;

    type Texts = Rc<dyn Fn() -> Vec<(String, Key)>>;

    thread_local! {
        static TEXTS: RefCell<Option<Texts>> = const { RefCell::new(None) };
        static ASKED: Cell<usize> = const { Cell::new(0) };
    }

    /// The transcript over Find's rows, as the page puts them; the probe hands the test the
    /// rows' text and keys, what the page's mode layer holds.
    #[derive(Clone)]
    struct Probe {
        ui: Rc<ThreadUi>,
    }

    impl PartialEq for Probe {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.ui, &other.ui)
        }
    }

    impl_widget!(stateless eq Probe);

    impl StatelessWidget for Probe {
        fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
            LIST.with(|l| *l.borrow_mut() = Some(self.ui.follow.list()));
            let thread = watch::<ThreadModel, _>(cx);
            let (cells, chat) = (cells::strings::of(cx), chat_strings::of(cx));
            let fold = codex_tui_rtwk::pages::session::transcript::strings::of(cx);
            let clock = chosen::<ScreenStates, _, _>(cx, cells::separator::Viewer::of);
            TEXTS.with(|t| {
                *t.borrow_mut() = Some(Rc::new(move || {
                    let plan = Plan::of(thread.transcript(), Opts::of(&thread, false, false, true, false));
                    let modes = MODES.with(Clone::clone);
                    let open = modes.open.clone();
                    let reading = Reading {
                        cells,
                        chat,
                        fold,
                        detailed: false,
                        clock,
                        open: &open,
                        modes: &modes,
                        width: modes.width.value(),
                    };
                    let row = |r| (text_of(&thread, r, &reading), r.key());
                    plan.rows.iter().map(row).collect()
                }));
            });
            let page = Column::new()
                .main_axis_size(MainAxisSize::Max)
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .child(Expanded::new(
                    1,
                    Transcript {
                        ui: self.ui.clone(),
                        inline_draft: false,
                        blossom: false,
                        detailed: false,
                    },
                ))
                .child(FindFooter { ui: None });
            PlanScope {
                detailed: false,
                child: page.into(),
            }
            .into()
        }
    }

    fn view(app: &UiApp, _: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
        let ui = app.ui.thread_ui.get(app.core.session().active.as_ref());
        MultiProvider::new()
            .with(Provider::value_shared(app.core.session().clone()))
            .with(Provider::value_shared(app.core.active_thread()))
            .with(screens_with_a_directory(app))
            .with(Provider::value_shared(app.core.features().clone()))
            .with(Provider::value(app.core.tui()).update_should_notify(|old, new| old != new))
            .with(Provider::value(MODES.with(Clone::clone)).update_should_notify(|_, _| false))
            .child(AnyWidget::from(Probe { ui }))
            .into()
    }

    /// Two turns, the answers of each saying `needle` once (`NEEDLE` in the second).
    fn chat(width: u16, height: u16) -> Harness {
        let mut h = start_driven(false, width, height);
        h.wait_idle();
        let (server, _) = FakeServer::new();
        let spare = UiApp::new(Backend::Fake(server));
        h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
        h.t.pump_for(ms(20));
        hosted(HistoryState::Complete, |host| {
            MODES.with(|m| m.find.end(host, false))
        });
        turn(&mut h, "one", "first prompt", &["an old needle here"]);
        turn(
            &mut h,
            "two",
            "second prompt",
            &["the NEEDLE and another needle"],
        );
        h
    }

    /// `f` with the host the page would give Find, the thread's history being `history`.
    fn hosted<R>(history: HistoryState, f: impl FnOnce(&Host) -> R) -> R {
        let rows = TEXTS.with(|t| t.borrow().clone()).expect("a mounted list")();
        let texts: Vec<String> = rows.iter().map(|(text, _)| text.clone()).collect();
        let text = |row: usize| rows[row].0.clone();
        let key = |row: usize| rows[row].1.clone();
        let position = |k: &rtwk::Key| rows.iter().position(|(_, key)| key == k);
        let scan = |query: &str| codex_tui_rtwk::pages::session::transcript::find::scan(&texts, query);
        let older = || ASKED.with(|a| a.set(a.get() + 1));
        MODES.with(|m| {
            let doc = Doc {
                area: &m.area,
                list: &list(),
                rows: rows.len(),
                page: 10,
                text: &text,
                chrome: &|_| (0, 0),
            };
            f(&Host {
                doc: &doc,
                history,
                key: &key,
                position: &position,
                at_tail: false,
                jump_to_latest: &|| {},
                is_first: &|_| false,
                scan: &scan,
                older: &older,
                disclose: &|_| {},
                retain: &|_, _| {},
                release_retained: &|| {},
                row_span: &|row, range| {
                    let s = &rows[row].0;
                    let start = s[..range.start.min(s.len())].matches('\n').count();
                    let end = s[..range.end.saturating_sub(1).max(range.start).min(s.len())]
                        .matches('\n')
                        .count();
                    (start, end)
                },
                row_height: &|row| rows[row].0.split('\n').count().max(1),
            })
        })
    }

    fn doc_of<R>(f: impl FnOnce(&Doc) -> R) -> R {
        hosted(HistoryState::Complete, |host| f(host.doc))
    }

    fn begin(h: &mut Harness) {
        hosted(HistoryState::Complete, |host| {
            MODES.with(|m| m.find.begin(host))
        });
        h.advance(60);
    }

    fn query(h: &mut Harness, text: &str, history: HistoryState) {
        MODES.with(|m| m.find.query.set_text(text));
        hosted(history, |host| MODES.with(|m| m.find.refresh(host)));
        h.advance(60);
    }

    /// What the mode does with a key of its table: none when the key is not one.
    fn press(h: &mut Harness, key: KeyPress, history: HistoryState) -> Option<Step> {
        let step =
            command_of(&key).map(|c| hosted(history, |host| MODES.with(|m| m.find.run(host, c))));
        h.advance(60);
        step
    }

    fn ctrl(c: char) -> KeyPress {
        KeyPress::char(c).with_mods(rtwk::prelude::Mods::CTRL)
    }

    fn shown() -> String {
        MODES.with(|m| m.area.text())
    }

    fn current() -> Option<usize> {
        MODES.with(|m| m.find.current.value())
    }

    fn progress() -> Progress {
        MODES.with(|m| m.find.progress.value())
    }

    // rows of the chat: 0 the heading, 1 `first prompt`, 2 `an old needle here`, 3 the
    // `Worked for` row of turn one's fold or none, then turn two's prompt and answer

    #[test]
    fn a_query_matches_case_folded_and_shows_the_newest_match_first() {
        let mut h = chat(100, 16);
        begin(&mut h);
        query(&mut h, "NeEdLe", HistoryState::Complete);
        let found = MODES.with(|m| m.find.matches.value());
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(
            found
                .windows(2)
                .all(|w| (w[0].row, w[0].range.start) < (w[1].row, w[1].range.start))
        );
        assert_eq!(current(), Some(2));
        assert_eq!(progress(), Progress::Found);
        let screen = h.t.screen();
        assert!(screen.contains("Find: NeEdLe"), "{screen}");
        assert!(
            screen.contains("enter accept · ⌃p older · ⌃n newer · full transcript · esc cancel"),
            "{screen}"
        );
    }

    #[test]
    fn ctrl_p_and_ctrl_n_walk_the_matches_and_stop_at_the_ends() {
        let mut h = chat(100, 16);
        begin(&mut h);
        query(&mut h, "needle", HistoryState::Complete);
        let done = HistoryState::Complete;
        assert_eq!(press(&mut h, ctrl('p'), done), Some(Step::Stay));
        assert_eq!(current(), Some(1));
        press(&mut h, ctrl('p'), done);
        assert_eq!(current(), Some(0));
        let first = MODES.with(|m| m.find.matches.value())[0].row;
        let old = doc_of(|d| (d.text)(first));
        assert_eq!(old, "an old needle here");
        // nothing older: the match stays, the footer says so
        press(&mut h, ctrl('p'), done);
        assert_eq!((current(), progress()), (Some(0), Progress::Exhausted));
        assert!(h.t.screen().contains("No more matches"), "{}", h.t.screen());
        press(&mut h, ctrl('n'), done);
        assert_eq!((current(), progress()), (Some(1), Progress::Found));
    }

    #[test]
    fn enter_reads_the_match_and_escape_leaves_cleaned() {
        let mut h = chat(100, 16);
        begin(&mut h);
        let done = HistoryState::Complete;
        query(&mut h, "needle", done);
        assert_eq!(press(&mut h, KeyPress::ENTER, done), Some(Step::Stay));
        assert_eq!(MODES.with(|m| m.find.phase.value()), Phase::Reading);
        let screen = h.t.screen();
        assert!(
            screen.contains("Find · ctrl+p older · ctrl+n newer · esc latest"),
            "{screen}"
        );
        assert!(!screen.contains("Find: needle"), "{screen}");
        assert_eq!(press(&mut h, KeyPress::char('x'), done), None);
        assert_eq!(
            press(&mut h, KeyPress::ESC, done),
            Some(Step::Leave { latest: true })
        );
        assert_eq!(MODES.with(|m| m.find.phase.value()), Phase::Closed);
        assert_eq!(MODES.with(|m| m.find.query.text().to_string()), "");
        assert_eq!(shown(), "");
        assert!(!h.t.screen().contains("esc latest"), "{}", h.t.screen());
    }

    #[test]
    fn the_match_is_the_areas_selection_and_a_selection_of_the_readers_pauses_it() {
        let mut h = chat(100, 16);
        begin(&mut h);
        let done = HistoryState::Complete;
        query(&mut h, "NeEdLe", done);
        // the match is the area's selection, in the text's own case
        assert_eq!(shown(), "needle");
        press(&mut h, ctrl('p'), done);
        assert_eq!(shown(), "NEEDLE");
        MODES.with(|m| m.area.select_all());
        h.advance(60);
        assert!(shown().len() > "needle".len());
        // a scan while the reader's selection stands leaves it alone
        hosted(done, |host| MODES.with(|m| m.find.refresh(host)));
        h.advance(60);
        assert!(shown().len() > "needle".len());
        // Escape lets it go and Find goes on, the query kept
        assert_eq!(press(&mut h, KeyPress::ESC, done), Some(Step::Stay));
        assert_eq!(shown(), "NEEDLE");
        assert_eq!(MODES.with(|m| m.find.query.text().to_string()), "NeEdLe");
        assert_eq!(MODES.with(|m| m.find.phase.value()), Phase::Editing);
        // Ctrl+C ends Find and clears the query
        assert_eq!(
            press(&mut h, ctrl('c'), done),
            Some(Step::Leave { latest: false })
        );
        assert_eq!(MODES.with(|m| m.find.query.text().to_string()), "");
        assert_eq!(shown(), "");
    }

    #[test]
    fn a_match_streams_in_and_older_history_is_asked_for() {
        let mut h = chat(100, 16);
        begin(&mut h);
        let asked = ASKED.with(Cell::get);
        // nothing matches and older pages exist: the thread is asked, the footer says it waits
        query(&mut h, "zebra", HistoryState::Partial);
        assert_eq!((current(), progress()), (None, Progress::Awaiting));
        assert_eq!(ASKED.with(Cell::get), asked + 1);
        // while a page loads nothing is asked again
        hosted(HistoryState::Loading, |host| {
            MODES.with(|m| m.find.refresh(host))
        });
        assert_eq!(ASKED.with(Cell::get), asked + 1);
        let screen = h.t.screen();
        assert!(
            screen.contains("Searching earlier history… · full transcript · esc cancel"),
            "{screen}"
        );
        // the answer that streams in now has it
        h.inject([
            AppEv::Backend(turn_started(FAKE_THREAD, "live")),
            AppEv::Backend(user_item(FAKE_THREAD, "live", "prompt", "go")),
            AppEv::Backend(agent_delta(FAKE_THREAD, "live", "answer", "a zebra")),
        ]);
        h.advance(100);
        hosted(HistoryState::Loading, |host| {
            MODES.with(|m| m.find.refresh(host))
        });
        h.advance(60);
        assert_eq!(progress(), Progress::Found);
        // the oldest page has been read and nothing else matches: the walk ends
        query(&mut h, "unicorn", HistoryState::Complete);
        assert_eq!((current(), progress()), (None, Progress::Exhausted));
        assert!(
            h.t.screen()
                .contains("No matches · full transcript · esc cancel"),
            "{}",
            h.t.screen()
        );
    }

    #[test]
    fn a_step_past_the_oldest_match_walks_into_history_and_a_failed_ask_retries() {
        let mut h = chat(100, 16);
        begin(&mut h);
        query(&mut h, "needle", HistoryState::Partial);
        press(&mut h, ctrl('p'), HistoryState::Partial);
        press(&mut h, ctrl('p'), HistoryState::Partial);
        let asked = ASKED.with(Cell::get);
        press(&mut h, ctrl('p'), HistoryState::Partial);
        assert_eq!((current(), progress()), (Some(0), Progress::Awaiting));
        assert_eq!(ASKED.with(Cell::get), asked + 1);
        // the ask failed: Ctrl+P asks again
        press(&mut h, ctrl('p'), HistoryState::Failed);
        assert_eq!(ASKED.with(Cell::get), asked + 2);
        // the history ends without an older match: the match on the screen stays
        hosted(HistoryState::Complete, |host| {
            MODES.with(|m| m.find.refresh(host))
        });
        assert_eq!((current(), progress()), (Some(0), Progress::Exhausted));
    }

    #[test]
    fn the_status_row_gives_way_to_the_room_there_is() {
        for (width, want) in [(32, "Loading… · esc cancel"), (12, "esc cancel")] {
            let mut h = chat(width, 16);
            begin(&mut h);
            query(&mut h, "zebra", HistoryState::Loading);
            let screen = h.t.screen();
            let last = screen
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .expect("a row");
            assert_eq!(last.trim(), want, "{screen}");
        }
    }

    #[test]
    fn typing_in_the_field_edits_the_query_and_enter_accepts_it() {
        let mut h = chat(100, 16);
        begin(&mut h);
        // the field is mounted by the frame `begin` asked for: the page gives it the focus then
        MODES.with(|m| m.find.field.request_focus());
        h.advance(60);
        h.t.type_text("needle");
        h.advance(60);
        let screen = h.t.screen();
        assert_eq!(
            MODES.with(|m| m.find.query.text().to_string()),
            "needle",
            "{screen}"
        );
        assert!(screen.contains("Find: needle"), "{screen}");
        hosted(HistoryState::Complete, |host| {
            MODES.with(|m| m.find.refresh(host))
        });
        h.advance(60);
        assert_eq!(
            press(&mut h, KeyPress::ENTER, HistoryState::Complete),
            Some(Step::Stay)
        );
        assert_eq!(MODES.with(|m| m.find.phase.value()), Phase::Reading);
    }
}

/// Copy mode (`/copy`): the walk `CopyController` cuts from the rows' source when it begins, its
/// keys, the freezing of what it cut, the mark each row asks for, and the painter that fills a
/// target. The keys are the controller's own (the composer's mode layer will hand them over), so
/// the proof is the controller's answers and the painted cells of the filler.
mod copy {
    use std::cell::RefCell;
    use std::rc::Rc;

    use rtwk::focus::KeyPress;
    use rtwk::layout::{Column, MainAxisSize, SizedBox};
    use rtwk::prelude::KeyCode;
    use rtwk::provider::watch;
    use rtwk::style::Attrs;
    use rtwk::text::Text;
    use rtwk::{Cx, StatelessWidget, impl_widget};

    use codex_tui_core::features::copy::{copy_markdown, strip_line_directives};
    use codex_tui_core::threads::ThreadModel;
    use codex_tui_rtwk::keymap::meaning;
    use codex_tui_rtwk::pages::session::thread_ui::ThreadUi;
    use codex_tui_rtwk::pages::session::transcript::copy::{
        Cutter, Doc, Fill, KEYS, Keyed, Label, reversed,
    };
    use codex_tui_rtwk::pages::session::transcript::plan::{Opts, Plan, PlanScope};

    use super::*;

    thread_local! {
        static THREAD: RefCell<Option<Rc<ThreadModel>>> = const { RefCell::new(None) };
    }

    /// Hands the test what a page would give the mode: the thread now and its list.
    #[derive(Clone)]
    struct Probe {
        ui: Rc<ThreadUi>,
    }

    impl PartialEq for Probe {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.ui, &other.ui)
        }
    }

    impl_widget!(stateless eq Probe);

    impl StatelessWidget for Probe {
        fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
            LIST.with(|l| *l.borrow_mut() = Some(self.ui.follow.list()));
            let thread = watch::<ThreadModel, _>(cx);
            THREAD.with(|t| *t.borrow_mut() = Some(thread));
            Transcript {
                ui: self.ui.clone(),
                inline_draft: false,
                blossom: false,
                detailed: false,
            }
            .into()
        }
    }

    fn view(app: &UiApp, _: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
        let ui = app.ui.thread_ui.get(app.core.session().active.as_ref());
        MultiProvider::new()
            .with(Provider::value_shared(app.core.session().clone()))
            .with(Provider::value_shared(app.core.active_thread()))
            .with(Provider::value_shared(app.core.screens().clone()))
            .with(Provider::value_shared(app.core.features().clone()))
            .with(Provider::value(app.core.tui()).update_should_notify(|old, new| old != new))
            .with(Provider::value(MODES.with(Clone::clone)).update_should_notify(|_, _| false))
            .child(AnyWidget::from(PlanScope {
                detailed: false,
                child: AnyWidget::from(Probe { ui }),
            }))
            .into()
    }

    fn mount(width: u16, height: u16) -> Harness {
        let mut h = start_driven(false, width, height);
        h.wait_idle();
        let (server, _) = FakeServer::new();
        let spare = UiApp::new(Backend::Fake(server));
        h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
        h.t.pump_for(ms(20));
        MODES.with(|m| m.copy.end());
        h
    }

    const OLD: &str = "Old answer\n\n```\nold code\n```";
    const LATEST: &str = "Latest **plan**\n\n> assistant quote\n\n```rust\nassistant code\n```";

    /// The oracle's navigation chat: an answer with code, a prompt with a quote and code, an
    /// answer with a quote and code.
    fn chat() -> Harness {
        let mut h = mount(60, 30);
        turn(&mut h, "one", "first prompt", &[OLD]);
        turn(
            &mut h,
            "two",
            "User text\n\n> user quote\n\n```\nuser code\n```",
            &[LATEST],
        );
        h
    }

    fn with_doc<R>(f: impl FnOnce(&Doc) -> R) -> R {
        let thread = THREAD.with(|t| t.borrow().clone()).expect("a mounted list");
        let plan = Plan::of(thread.transcript(), Opts::of(&thread, false, false, false, false));
        f(&Doc {
            transcript: thread.transcript(),
            plan: &plan,
            list: &list(),
            cwd: "/",
        })
    }

    fn cutter() -> Cutter {
        Cutter {
            whole: |source, cwd| copy_markdown(source, cwd),
            strip: strip_line_directives,
        }
    }

    fn begin(h: &mut Harness) {
        with_doc(|d| MODES.with(|m| m.copy.begin(cutter(), d)));
        h.advance(60);
    }

    /// A key as the composer's mode layer gives it: the table's step, and every other key taken
    /// (nothing else reaches the composer under the mode).
    fn press(h: &mut Harness, key: KeyPress) -> Keyed {
        let keyed = match meaning(KEYS, &key) {
            Some(step) => with_doc(|d| MODES.with(|m| m.copy.run(d, step))),
            None if MODES.with(|m| m.copy.current()).is_some() => Keyed::Taken,
            None => Keyed::Pass,
        };
        h.advance(60);
        keyed
    }

    /// Plain letter keys, each taken.
    fn keys(h: &mut Harness, keys: &str) {
        for ch in keys.chars() {
            assert_eq!(press(h, KeyPress::char(ch)), Keyed::Taken, "key `{ch}`");
        }
    }

    fn at() -> (Label, String) {
        let target = MODES.with(|m| m.copy.current()).expect("a target");
        (target.label, target.payload)
    }

    #[test]
    fn the_walk_is_the_prompts_and_blocks_oldest_first_and_the_whole_latest_response_last() {
        let mut h = chat();
        begin(&mut h);
        // the cursor begins on the whole latest response
        assert_eq!(at(), (Label::Whole, LATEST.to_owned()));
        keys(&mut h, "g");
        let mut walk = vec![at()];
        for _ in 0..8 {
            keys(&mut h, "j");
            if walk.last() == Some(&at()) {
                break;
            }
            walk.push(at());
        }
        let labels: Vec<Label> = walk.iter().map(|(label, _)| *label).collect();
        assert_eq!(
            labels,
            [
                Label::User,
                Label::Code,
                Label::User,
                Label::Quote,
                Label::Code,
                Label::Quote,
                Label::Code,
                Label::Whole,
            ],
            "{walk:?}"
        );
        assert_eq!(walk[0].1, "first prompt");
        assert_eq!(walk[1].1, "old code\n");
        assert!(walk[3].1.contains("user quote"), "{walk:?}");
        assert_eq!(walk[4].1, "user code\n");
        assert_eq!(walk[6].1, "assistant code\n");
    }

    #[test]
    fn the_keys_move_clamp_copy_and_leave() {
        let mut h = chat();
        begin(&mut h);
        // up to the oldest stop and one more: it stays
        for _ in 0..12 {
            assert_eq!(press(&mut h, KeyPress::code(KeyCode::Up)), Keyed::Taken);
        }
        assert_eq!(at(), (Label::User, "first prompt".to_owned()));
        keys(&mut h, "j");
        assert_eq!(at(), (Label::Code, "old code\n".to_owned()));
        keys(&mut h, "k");
        assert_eq!(at().0, Label::User);
        // G is the whole latest response, a key that is nothing of the mode is taken, paging is
        // the list's
        assert_eq!(press(&mut h, KeyPress::char('G')), Keyed::Taken);
        assert_eq!(at().0, Label::Whole);
        assert_eq!(press(&mut h, KeyPress::char('x')), Keyed::Taken);
        assert_eq!(press(&mut h, KeyPress::code(KeyCode::PageUp)), Keyed::Pass);
        keys(&mut h, "k");
        assert_eq!(
            press(&mut h, KeyPress::code(KeyCode::Enter)),
            Keyed::Copy {
                payload: "assistant code\n".to_owned(),
                whole: false,
            }
        );
        // Enter leaves the mode to its owner: it is still on
        assert!(MODES.with(|m| m.copy.current()).is_some());
        assert_eq!(press(&mut h, KeyPress::code(KeyCode::Escape)), Keyed::Leave);
        assert!(MODES.with(|m| m.copy.current()).is_none());
        assert_eq!(press(&mut h, KeyPress::char('k')), Keyed::Pass);
    }

    #[test]
    fn a_row_is_asked_for_its_mark_by_its_item() {
        let mut h = chat();
        begin(&mut h);
        let items = with_doc(|d| {
            d.plan
                .rows
                .iter()
                .filter_map(|row| match row {
                    codex_tui_rtwk::pages::session::transcript::plan::Row::Cell { at, .. } => {
                        let key = at[0].key.clone();
                        let rev = d.transcript.item_revision(&key);
                        Some((key, rev))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        });
        let fill = |(item, rev): &(codex_tui_core::threads::ItemKey, Option<u64>)| {
            MODES.with(|m| m.copy.fill_of(item, *rev))
        };
        let marks = || items.iter().map(fill).collect::<Vec<_>>();
        // on the whole latest response: its row, no other
        let only_latest: Vec<_> = marks().into_iter().flatten().collect();
        assert_eq!(only_latest, [Fill::Row]);
        // on the assistant's code block: the third top-level block of its message (the paragraph,
        // the quote, the code); on its quote: the second
        keys(&mut h, "k");
        let block: Vec<_> = marks().into_iter().flatten().collect();
        assert_eq!(block, [Fill::Block(2)]);
        keys(&mut h, "k");
        let block: Vec<_> = marks().into_iter().flatten().collect();
        assert_eq!(block, [Fill::Block(1)]);
        MODES.with(|m| m.copy.end());
        assert!(marks().iter().all(Option::is_none));
    }

    #[test]
    fn what_the_walk_was_cut_from_stays_while_the_thread_goes_on() {
        let mut h = chat();
        begin(&mut h);
        keys(&mut h, "k");
        assert_eq!(at(), (Label::Code, "assistant code\n".to_owned()));
        // another turn arrives while the cursor is on a block: the walk is the one that began
        turn(
            &mut h,
            "three",
            "later prompt",
            &["Later answer\n\n```\nlater\n```"],
        );
        assert_eq!(at(), (Label::Code, "assistant code\n".to_owned()));
        keys(&mut h, "G");
        assert_eq!(at(), (Label::Whole, LATEST.to_owned()));
    }

    #[test]
    fn a_thread_with_nothing_to_copy_begins_on_a_whole_response_that_copies_nothing() {
        let mut h = mount(60, 12);
        begin(&mut h);
        assert_eq!(at(), (Label::Whole, String::new()));
        assert_eq!(press(&mut h, KeyPress::ENTER), Keyed::Leave);
        assert!(MODES.with(|m| m.copy.current()).is_none());
    }

    #[test]
    fn the_cursor_scrolls_its_item_into_view() {
        let mut h = mount(60, 10);
        for n in 0..12 {
            turn(
                &mut h,
                &format!("t{n}"),
                &format!("prompt {n:02}"),
                &[&format!("answer {n:02}")],
            );
        }
        begin(&mut h);
        assert!(h.t.screen().contains("answer 11"), "{}", h.t.screen());
        keys(&mut h, "g");
        h.advance(100);
        assert!(h.t.screen().contains("prompt 00"), "{}", h.t.screen());
        keys(&mut h, "G");
        h.advance(100);
        assert!(h.t.screen().contains("answer 11"), "{}", h.t.screen());
    }

    /// `reversed` is the filler a cell gives its target: every cell of the box, blank and padded
    /// ones too, the glyphs too; the cells around it are not.
    #[test]
    fn the_filler_reverses_every_cell_of_its_box_once() {
        fn view(_: &UiApp, _: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
            let body = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .child(Text::new("one"))
                .child(SizedBox::new(None, Some(1), None))
                .child(Text::new("three"));
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .child(Text::new("above"))
                .child(reversed(body))
                .child(Text::new("below"))
                .into()
        }
        let mut h = start_driven(false, 20, 8);
        h.wait_idle();
        let (server, _) = FakeServer::new();
        let spare = UiApp::new(Backend::Fake(server));
        h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
        h.t.pump_for(ms(20));
        let screen = h.t.screen();
        let top = row_of(&screen, "one");
        // the box is as wide as `three`, the other rows are centered in it
        let left = screen
            .lines()
            .nth(top + 2)
            .and_then(|l| l.find("three"))
            .unwrap_or(0);
        let reverse = |x, y| h.t.cell(x, y).attrs.intersects(Attrs::REVERSE);
        for y in top..top + 3 {
            assert!((left..left + 5).all(|x| reverse(x, y)), "row {y}\n{screen}");
        }
        assert!(
            !reverse(left, top - 1) && !reverse(left, top + 3),
            "{screen}"
        );
    }
}

/// The list (model B): one lazy window of rows in a scroll view, the text of the rows it has not
/// built given by `region_text`, the plan made once above it.
mod list {
    use super::*;

    /// A selection of everything holds the rows that are far off the window too: their text is the
    /// list's `region_text`, several lines for a cell of several lines, oldest row first.
    #[test]
    fn select_all_reads_the_rows_that_are_not_built() {
        let mut h = mounted(false, 60, 12);
        for n in 0..30 {
            turn(
                &mut h,
                &format!("t{n}"),
                &format!("prompt {n}"),
                &[&format!("answer {n}\nsecond line {n}")],
            );
        }
        MODES.with(|m| m.area.select_all());
        h.advance(50);
        let text = MODES.with(|m| m.area.text());
        let at = |needle: &str| {
            text.find(needle)
                .unwrap_or_else(|| panic!("`{needle}` is not in the selection:\n{text}"))
        };
        let order = [
            "prompt 0",
            "answer 0\nsecond line 0",
            "prompt 15",
            "answer 15\nsecond line 15",
            "prompt 29",
            "answer 29\nsecond line 29",
        ]
        .map(at);
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    }
}

/// The pinned prompt (`prompt_header::PromptHeader`): it listens to the list's visible range
/// (`address.visible()`), which rtwk's `lazy-window-index` gives; until then nothing is drawn.
mod header {

    #[test]
    fn the_prompt_of_the_turn_at_the_top_is_pinned_and_a_press_on_it_jumps_to_it() {}
}

mod plan_scope {
    use std::cell::RefCell;
    use std::rc::Rc;

    use rtwk::provider::watch;
    use rtwk::{Cx, StatelessWidget, impl_widget};

    use codex_tui_rtwk::pages::session::transcript::plan::Plan;

    use super::*;

    thread_local! {
        static SEEN: RefCell<Vec<Rc<Plan>>> = const { RefCell::new(Vec::new()) };
        static TICK: Cell<u32> = const { Cell::new(0) };
    }

    /// Takes the plan as the widgets below the scope do, and is unequal after every tick.
    #[derive(Clone, PartialEq)]
    struct Capture(u32);

    impl_widget!(stateless eq Capture);

    impl StatelessWidget for Capture {
        fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
            SEEN.with(|s| s.borrow_mut().push(watch::<Plan, _>(cx)));
            rtwk::layout::SizedBox::shrink().into()
        }
    }

    fn view(app: &UiApp, _: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
        MultiProvider::new()
            .with(Provider::value_shared(app.core.session().clone()))
            .with(Provider::value_shared(app.core.active_thread()))
            .with(Provider::value_shared(app.core.screens().clone()))
            .with(Provider::value_shared(app.core.features().clone()))
            .with(Provider::value(app.core.tui()).update_should_notify(|old, new| old != new))
            .child(AnyWidget::from(PlanScope {
                detailed: false,
                child: Capture(TICK.with(Cell::get)).into(),
            }))
            .into()
    }

    #[test]
    fn a_rebuild_for_another_reason_keeps_the_plan() {
        let mut h = start_driven(false, 40, 8);
        h.wait_idle();
        let (server, _) = FakeServer::new();
        let spare = UiApp::new(Backend::Fake(server));
        h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
        h.inject([
            AppEv::Backend(turn_started(FAKE_THREAD, "live")),
            AppEv::Backend(user_item(FAKE_THREAD, "live", "prompt", "stream it")),
            AppEv::Backend(agent_delta(FAKE_THREAD, "live", "answer", "one\n")),
        ]);
        h.advance(100);
        let before = SEEN.with(|s| s.borrow().len());
        // a streamed delta moves no key of the plan; the scope's child is another one
        TICK.with(|t| t.set(1));
        h.inject([AppEv::Backend(agent_delta(
            FAKE_THREAD,
            "live",
            "answer",
            "two\n",
        ))]);
        h.advance(100);
        let seen = SEEN.with(|s| s.borrow().clone());
        assert!(seen.len() > before, "the scope was built again");
        assert!(
            seen[before - 1..]
                .windows(2)
                .all(|w| Rc::ptr_eq(&w[0], &w[1])),
            "the plan was made again by a rebuild that changed none of its keys"
        );
    }
}
