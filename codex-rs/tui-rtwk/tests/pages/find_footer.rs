// test root: pages
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! The status row of Find (oracle `transcript_view/search_footer.rs`
//! `Search::status_line`): the first spelling that fits the width, for the
//! states and widths the oracle's tests (`search_tests.rs`) pin; then copy mode and select mode
//! with Find's `n`/`N` on the chat's transcript.
//!
//! Deleted with the `Status` snapshot: the `Searching…` rows (a scan is the controller's own
//! synchronous step now: it has no state in which the row says so).

use codex_tui_core::threads::HistoryState;
use codex_tui_rtwk::pages::session::transcript::find::{FindController, Phase, Progress};
use codex_tui_rtwk::pages::session::transcript::footers::find_spellings;
use codex_tui_rtwk::pages::session::transcript::strings::EN;

/// A Find at `phase` and `progress` holding `query`, with a match on the screen when `shown`.
fn find(phase: Phase, progress: Progress, query: &str, shown: bool) -> FindController {
    let find = FindController::default();
    find.phase.set_value(phase);
    find.progress.set_value(progress);
    find.query.set_text(query);
    find.current.set_value(shown.then_some(0));
    find
}

/// The status row at `width` columns: the first spelling that fits two cells in, none when none
/// does (`text_fit`).
fn row(width: usize, find: &FindController, history: HistoryState) -> String {
    find_spellings(&EN, find, history)
        .into_iter()
        .find(|line| line.chars().count() + 2 <= width)
        .unwrap_or_default()
}

fn editing(progress: Progress, query: &str, shown: bool) -> FindController {
    find(Phase::Editing, progress, query, shown)
}

#[test]
fn an_empty_finder_asks_for_a_query() {
    let idle = editing(Progress::Idle, "", false);
    assert_eq!(
        row(80, &idle, HistoryState::Complete),
        "Type to find · full transcript · esc cancel"
    );
}

#[test]
fn the_history_wait_names_the_history() {
    let waiting = editing(Progress::Awaiting, "needle", false);
    assert_eq!(
        row(80, &waiting, HistoryState::Loading),
        "Searching earlier history… · full transcript · esc cancel"
    );
}

#[test]
fn a_match_offers_accept_and_the_two_walking_keys() {
    let found = editing(Progress::Found, "needle", true);
    let said = |width| row(width, &found, HistoryState::Complete);
    assert_eq!(
        said(80),
        "enter accept · ⌃p older · ⌃n newer · full transcript · esc cancel"
    );
    // too narrow for the whole: the compact spellings, then the bare key
    assert_eq!(said(40), "enter accept · esc cancel");
    assert_eq!(said(3), "");
}

#[test]
fn the_end_of_the_matches_drops_the_full_transcript_hint_when_it_does_not_fit() {
    let exhausted = editing(Progress::Exhausted, "needle", true);
    assert_eq!(
        row(80, &exhausted, HistoryState::Complete),
        "No more matches · enter accept · ⌃p older · ⌃n newer · esc cancel"
    );
    let none = editing(Progress::Exhausted, "needle", false);
    assert_eq!(
        row(80, &none, HistoryState::Complete),
        "No matches · full transcript · esc cancel"
    );
}

#[test]
fn a_failed_history_offers_a_retry() {
    let failed = editing(Progress::Awaiting, "needle", false);
    assert_eq!(
        row(80, &failed, HistoryState::Failed),
        "History unavailable · ⌃p retry · full transcript · esc cancel"
    );
    assert_eq!(
        row(30, &failed, HistoryState::Failed),
        "⌃p retry · esc cancel"
    );
}

#[test]
fn a_cut_query_says_so_while_it_fits() {
    let cut = editing(Progress::Awaiting, &"x".repeat(4096), false);
    cut.limited.set_value(true);
    assert_eq!(
        row(100, &cut, HistoryState::Loading),
        "Searching earlier history… · full transcript · esc cancel · query limited to 4 KiB"
    );
}

#[test]
fn reading_a_match_is_find_dot_the_walking_keys_and_the_way_back() {
    let reading = find(Phase::Reading, Progress::Found, "needle", true);
    let said = |width| row(width, &reading, HistoryState::Complete);
    assert_eq!(said(80), "Find · ctrl+p older · ctrl+n newer · esc latest");
    assert_eq!(said(34), "Find · ctrl+p older · esc latest");
    assert_eq!(said(30), "esc latest");
    assert_eq!(said(14), "esc latest");
}

/// Copy mode on the chat's transcript (`/copy`; oracle `transcript_view/copy_mode.rs`): a cursor
/// over the pieces that are copied alone (the whole last response, each code block and quote of
/// the messages, each prompt), the two-row footer that names the piece (`Copy code block`) and the
/// keys, Enter that copies the piece and goes back to the last row, Esc that ends the mode.
///
/// The mode is begun by its entry (`features::copy::begins_mode`, which the presenter of
/// `Wish::Picker` calls); the keys are the page's. The transcript is the oracle's `copy_nav`: an
/// answer with a code block, a prompt with a quote and a code block, an answer with a quote and a
/// code block.
mod copy_mode {
    use codex_tui_core::app::Command;
    use codex_tui_core::app::effects::{Ask, CopyFormat};
    use codex_tui_rtwk::features::copy::begins_mode;
    use codex_tui_rtwk::pages::session::transcript::modes::Mode;

    use crate::kit::{Owner, Screen};

    const NAV: &str = include_str!("../oracle/fixtures/transcript_view_2/copy_nav.jsonl");
    const VIM: &str = include_str!("../oracle/fixtures/transcript_view_2/user_vim.jsonl");
    const EMPTY: &str = include_str!("../oracle/fixtures/transcript_view_4/sm_entry_6.jsonl");

    const HINTS: &str = "↑/↓/j/k select · g/G ends · enter copy · esc close";

    /// A prompt whose quote has two paragraphs, then an answer.
    const QUOTES: &str = concat!(
        r#"{"step":"seed","seed":"session","thread":"thread-1"}"#,
        "\n",
        r#"{"step":"notify","message":{"method":"turn/started","params":{"threadId":"thread-1","turn":{"id":"turn-1","rootTurnId":null,"items":[],"itemsView":"full","status":"inProgress","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#,
        "\n",
        r#"{"step":"notify","message":{"method":"item/started","params":{"item":{"type":"userMessage","id":"user-1-0","clientId":null,"content":[{"type":"text","text":"User text\n\n> first\n>\n> second\n\ntail text","text_elements":[]}],"startedAtMs":null,"completedAtMs":null},"threadId":"thread-1","turnId":"turn-1","startedAtMs":0}}}"#,
        "\n",
        r#"{"step":"notify","message":{"method":"turn/completed","params":{"threadId":"thread-1","turn":{"id":"turn-1","rootTurnId":null,"items":[],"itemsView":"summary","status":"completed","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#,
        "\n",
        r#"{"step":"notify","message":{"method":"turn/started","params":{"threadId":"thread-1","turn":{"id":"turn-2","rootTurnId":null,"items":[],"itemsView":"full","status":"inProgress","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#,
        "\n",
        r#"{"step":"notify","message":{"method":"item/agentMessage/delta","params":{"threadId":"thread-1","turnId":"turn-2","itemId":"msg-2-0","delta":"Done"}}}"#,
        "\n",
        r#"{"step":"notify","message":{"method":"turn/completed","params":{"threadId":"thread-1","turn":{"id":"turn-2","rootTurnId":null,"items":[],"itemsView":"summary","status":"completed","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#,
        "\n"
    );

    fn chat(script: &'static str, width: u16) -> Screen {
        let mut s = Screen::build(Owner::ChatLive)
            .size(width, 40)
            .script(script)
            .open();
        s.wait(50);
        s
    }

    /// `/copy`: the mode begins over the transcript of the thread the screen shows.
    fn begin(s: &mut Screen) {
        assert!(begins_mode(&s.thread_ui()));
        s.wait(50);
    }

    fn copies(s: &Screen) -> Vec<(String, CopyFormat)> {
        s.commands()
            .into_iter()
            .filter_map(|command| match command {
                Command::Effect {
                    ask: Ask::Copy { text, format, .. },
                    ..
                } => Some((text, format)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_mode_begins_on_the_whole_response_and_the_footer_says_its_keys() {
        let mut s = chat(NAV, 80);
        s.assert_absent("Copy whole response");
        begin(&mut s);
        assert_eq!(s.thread_ui().reader.mode.value(), Mode::Copy);
        s.assert_contains("Copy whole response");
        s.assert_contains(HINTS);
        // the response is the whole of the last answer: its text is reversed, not the prompt's
        s.assert_text_style("Latest plan", "reversed");
        s.assert_text_style("assistant code", "reversed");
        s.assert_text_style("User text", "!reversed");
        s.assert_text_style("Old answer", "!reversed");
    }

    #[test]
    fn the_footer_is_the_shorter_spelling_where_the_width_asks() {
        let mut s = chat(NAV, 40);
        begin(&mut s);
        s.assert_contains("Copy whole response");
        s.assert_contains("↑/↓ select · enter copy · esc close");
        s.assert_absent("g/G ends");
    }

    #[test]
    fn up_walks_the_pieces_backwards_and_down_walks_them_forwards() {
        let mut s = chat(NAV, 80);
        begin(&mut s);
        // the code block of the last answer, then its quote
        s.keys("up");
        s.assert_contains("Copy code block");
        s.keys("up");
        s.assert_contains("Copy blockquote");
        // the prompt's code, its quote, the prompt as a whole
        s.keys("up");
        s.assert_contains("Copy code block");
        s.keys("up");
        s.assert_contains("Copy blockquote");
        s.keys("up");
        s.assert_contains("Copy user message");
        // the code of the first answer, the oldest piece: Up stays there
        s.keys("up");
        s.assert_contains("Copy code block");
        s.keys("up");
        // and down, as far as the whole response past the last piece
        s.keys("down");
        s.assert_contains("Copy user message");
        s.keys("down down");
        s.assert_contains("Copy code block");
        s.keys("down");
        s.assert_contains("Copy blockquote");
        s.keys("down");
        s.assert_contains("Copy code block");
        s.keys("down");
        s.assert_contains("Copy whole response");
        s.keys("down");
        s.assert_contains("Copy whole response");
    }

    #[test]
    fn the_vim_keys_and_the_ends_move_the_cursor() {
        let mut s = chat(NAV, 80);
        begin(&mut s);
        s.keys("k");
        s.assert_contains("Copy code block");
        s.keys("k");
        s.assert_contains("Copy blockquote");
        s.keys("j");
        s.assert_contains("Copy code block");
        // Home and `g` are the first piece, End and `G` the whole response
        s.keys("g");
        s.keys("shift+g");
        s.assert_contains("Copy whole response");
        s.keys("home");
        s.keys("end");
        s.assert_contains("Copy whole response");
    }

    #[test]
    fn a_prompt_with_markup_is_a_piece_and_the_prompts_are_all_there_is() {
        let mut s = chat(VIM, 80);
        begin(&mut s);
        // no response: the cursor starts on the last prompt
        s.assert_contains("Copy user message");
        s.assert_text_style("Plain prompt with wrapping", "reversed");
        s.assert_text_style("First user message", "!reversed");
        s.keys("k");
        s.assert_text_style("First user message", "reversed");
        s.assert_text_style("Plain prompt with wrapping", "!reversed");
        s.keys("j");
        s.assert_text_style("Plain prompt with wrapping", "reversed");
    }

    #[test]
    fn every_other_key_is_the_modes_and_edits_nothing() {
        let mut s = chat(NAV, 80);
        s.type_text("draft");
        begin(&mut s);
        s.keys("x");
        s.type_text("zzz");
        s.keys("backspace");
        s.assert_contains("draft");
        s.assert_absent("draftx");
        s.assert_absent("zzz");
        s.assert_contains("Copy whole response");
        s.keys("esc");
        s.assert_contains("draft");
    }

    #[test]
    fn esc_ends_the_mode_and_lets_go_of_the_piece() {
        let mut s = chat(NAV, 80);
        begin(&mut s);
        s.keys("up");
        s.keys("esc");
        assert_eq!(s.thread_ui().reader.mode.value(), Mode::Reading);
        s.assert_absent("Copy code block");
        s.assert_absent(HINTS);
        // and it can begin again
        begin(&mut s);
        s.assert_contains("Copy whole response");
    }

    #[test]
    fn enter_copies_the_piece_and_ends_the_mode() {
        let mut s = chat(NAV, 80);
        begin(&mut s);
        s.keys("up");
        s.keys("enter");
        s.wait(50);
        let sent = copies(&s);
        assert_eq!(sent.len(), 1, "{}", s.text());
        // the code block's own source, newline and all (oracle copy_mode_tests `payload`)
        assert_eq!(sent[0].0, "assistant code\n");
        assert_eq!(s.thread_ui().reader.mode.value(), Mode::Reading);
        s.assert_absent(HINTS);
    }

    #[test]
    fn nothing_to_copy_still_begins_a_mode_that_ends_with_enter() {
        let mut s = chat(EMPTY, 80);
        begin(&mut s);
        s.assert_contains("Copy whole response");
        s.keys("enter");
        s.wait(50);
        assert!(copies(&s).is_empty(), "{}", s.text());
        assert_eq!(s.thread_ui().reader.mode.value(), Mode::Reading);
    }

    #[test]
    fn the_mode_does_not_begin_while_find_or_select_holds_the_keys() {
        let mut s = chat(NAV, 80);
        s.keys("ctrl+x [");
        assert!(!begins_mode(&s.thread_ui()));
        s.keys("esc");
        s.keys("f3");
        assert!(!begins_mode(&s.thread_ui()));
    }

    /// The cursor is the reversed text of its piece. A message of more than one block is a row
    /// whose mounted cells the list's `ItemTexts` model names one by one (the blocks are `Text`s
    /// joined by one line break, and the model is the nodes' own texts joined so: a range is a
    /// node and an offset in it), so a piece after the first block lands where it is.
    #[test]
    fn the_cursor_is_the_reversed_text_of_its_piece() {
        let mut s = chat(NAV, 80);
        begin(&mut s);
        s.assert_text_style("Latest plan", "reversed");
        s.assert_text_style("assistant code", "reversed");
        s.assert_text_style("User text", "!reversed");
        s.keys("up");
        s.assert_text_style("assistant code", "reversed");
        s.assert_text_style("Latest plan", "!reversed");
        s.keys("up");
        s.assert_text_style("assistant quote", "reversed");
        s.assert_text_style("assistant code", "!reversed");
        s.keys("up up");
        s.assert_text_style("user quote", "reversed");
        s.keys("up");
        s.assert_text_style("User text", "reversed");
        s.assert_text_style("user code", "reversed");
        s.keys("g");
        s.assert_text_style("old code", "reversed");
        s.assert_text_style("User text", "!reversed");
        s.keys("end");
        s.assert_text_style("Latest plan", "reversed");
        s.keys("up");
        s.keys("esc");
        s.assert_text_style("assistant code", "!reversed");
    }

    /// A prompt with markup is drawn as Markdown: the paragraphs of a quote are nodes on rows that
    /// follow each other, so the piece is the quote's two lines and no more (the blank line of
    /// its source is a line of the drawing only where the drawing has one).
    #[test]
    fn a_quote_of_two_paragraphs_in_a_prompt_is_one_piece() {
        let mut s = chat(QUOTES, 80);
        begin(&mut s);
        s.keys("up");
        s.assert_text_style("first", "reversed");
        s.assert_text_style("second", "reversed");
        s.assert_text_style("tail text", "!reversed");
        s.assert_text_style("User text", "!reversed");
        s.assert_text_style("Done", "!reversed");
    }
}

/// `n` and `N` in select mode, and the page the mode moves by (oracle `select_mode_tests.rs`
/// `accepted_find_repeats_into_the_select_cursor`, `configured_pager_page_motion_moves_the_select_cursor`;
/// the oracle's own are on a six-row screen the chat does not lay a list out in).
mod select_find {
    use codex_tui_core::app::Command;
    use codex_tui_core::app::effects::Ask;

    use crate::kit::{Owner, Screen};

    /// One answer: `needle first needle second`.
    const REPEAT: &str =
        include_str!("../oracle/fixtures/transcript_view_4/sm_accepted_repeat.jsonl");
    /// One answer of twelve lines: `line 0` .. `line 11`.
    const LINES: &str = include_str!("../oracle/fixtures/transcript_view_4/sm_pager.jsonl");

    fn chat(script: &'static str, width: u16, height: u16) -> Screen {
        let mut s = Screen::build(Owner::ChatLive)
            .size(width, height)
            .script(script)
            .open();
        s.wait(50);
        s
    }

    /// The cell the caret of `needle first needle second` is on, a byte of its text from the
    /// left: (column, row).
    fn cell(s: &Screen, byte: usize) -> (usize, usize) {
        let rows = s.rows();
        let row = rows
            .iter()
            .position(|row| row.contains("needle first"))
            .expect("the answer is on the screen");
        let start = rows[row].find("needle first").expect("its start");
        (rows[row][..start].chars().count() + byte, row)
    }

    fn caret_at(s: &Screen, byte: usize) {
        let (column, row) = cell(s, byte);
        s.assert_style(column, row, "reversed");
    }

    fn find_needle(s: &mut Screen) {
        s.keys("ctrl+x [");
        s.keys("/");
        s.type_text("needle");
        s.keys("enter");
    }

    #[test]
    fn n_goes_to_the_older_match_and_shift_n_to_the_newer_from_the_caret() {
        let mut s = chat(REPEAT, 60, 14);
        find_needle(&mut s);
        // the newest match is the one accepted
        caret_at(&s, 13);
        let (column, row) = cell(&s, 0);
        s.assert_style(column, row, "!reversed");
        s.keys("n");
        caret_at(&s, 0);
        // there is none before the first one: the caret stays
        s.keys("n");
        caret_at(&s, 0);
        s.keys("N");
        caret_at(&s, 13);
        s.keys("N");
        caret_at(&s, 13);
    }

    #[test]
    fn the_search_goes_on_from_where_the_caret_was_moved_to() {
        let mut s = chat(REPEAT, 60, 14);
        find_needle(&mut s);
        // one cell right of the second match: the older matches are those before the caret, so
        // the second one is not found again, the first one is
        s.keys("l");
        s.keys("n");
        caret_at(&s, 0);
        // from the first one's start, one cell on, the newer one is the second
        s.keys("l N");
        caret_at(&s, 13);
    }

    #[test]
    fn a_marked_range_goes_on_from_the_match() {
        let mut s = chat(REPEAT, 60, 14);
        find_needle(&mut s);
        s.keys("v n");
        s.assert_text_style("needle first n", "reversed");
        s.keys("N");
        // the mark is where it was begun, its active end is the second match again
        caret_at(&s, 13);
        s.assert_text_style("needle first", "!reversed");
    }

    #[test]
    fn n_does_nothing_where_no_search_was_accepted() {
        let mut s = chat(REPEAT, 60, 14);
        s.keys("ctrl+x [");
        s.keys("n");
        s.keys("N");
        s.assert_contains("v mark · enter/q close");
        // a second mode starts without the first one's query
        find_needle(&mut s);
        s.keys("esc");
        s.keys("ctrl+x [");
        s.keys("n");
        // the caret is where a mode begins, on the start of the last line
        caret_at(&s, 0);
        let (column, row) = cell(&s, 13);
        s.assert_style(column, row, "!reversed");
    }

    #[test]
    fn enter_on_an_empty_query_goes_back_to_the_search_accepted_and_esc_keeps_it() {
        let mut s = chat(REPEAT, 60, 14);
        find_needle(&mut s);
        s.keys("/");
        s.assert_contains("Find:");
        s.keys("enter");
        s.assert_absent("Find:");
        caret_at(&s, 13);
        s.keys("n");
        caret_at(&s, 0);
        s.keys("/");
        s.assert_contains("Find:");
        s.keys("esc");
        s.assert_absent("Find:");
        s.keys("N");
        caret_at(&s, 13);
    }

    /// The rows in view of the transcript's list.
    fn height(s: &mut Screen) -> usize {
        let ui = s.thread_ui();
        let scroll = ui.follow.scroll();
        let position = scroll.try_position().expect("the list is laid out");
        usize::try_from(position.viewport_dimension()).expect("rows")
    }

    /// The line the caret is on, as a copy of it says (the list scrolls by whole rows of the
    /// transcript, and the answer is one row: the caret can be out of view).
    fn line_of(s: &mut Screen) -> String {
        s.keys("V y");
        s.commands()
            .into_iter()
            .rev()
            .find_map(|command| match command {
                Command::Effect {
                    ask: Ask::Copy { text, .. },
                    ..
                } => Some(text),
                _ => None,
            })
            .expect("a copy was asked for")
    }

    #[test]
    fn a_page_is_the_rows_in_view_less_one_and_half_a_page_is_half_of_them() {
        let mut s = chat(LINES, 40, 12);
        let rows = height(&mut s);
        assert!((4..11).contains(&rows), "{rows} rows in view");
        s.keys("ctrl+x [");
        s.keys("g ctrl+f");
        assert_eq!(line_of(&mut s), format!("line {}", rows - 1));
        s.keys("g ctrl+d");
        assert_eq!(line_of(&mut s), format!("line {}", rows.div_ceil(2)));
        s.keys("G ctrl+b");
        assert_eq!(line_of(&mut s), format!("line {}", 11 - (rows - 1)));
        s.keys("ctrl+u");
        assert_eq!(
            line_of(&mut s),
            format!("line {}", 11 - (rows - 1) - rows.div_ceil(2))
        );
    }

    #[test]
    fn the_pager_keys_move_the_caret_too_rebound_or_not() {
        let mut s = Screen::build(Owner::ChatLive)
            .size(40, 12)
            .keymap(&[("pager.page_down", "x")])
            .script(LINES)
            .open();
        s.wait(50);
        let rows = height(&mut s);
        s.keys("ctrl+x [");
        s.keys("g x");
        assert_eq!(line_of(&mut s), format!("line {}", rows - 1));
        // the keys of the mode come first: space marks, it does not page
        s.keys("g space");
        s.assert_contains("enter copy · q close");
    }
}
