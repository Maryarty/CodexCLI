// test root: pages
//! The mention popups (`$` skills, `@` files, plugins, skills and tasks) on the live chat: the keys
//! that move through them, pick, close and switch their tab, what a pick leaves in the draft and
//! in history. Oracle: `chat_composer.rs` `handle_key_event_with_skill_popup` and
//! `handle_key_event_with_mentions_v2_popup`. The popup's own rows and the pointer on them are
//! `composer_popups.rs`.

use crate::kit::{Owner, Screen};

fn skills() -> Screen {
    Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .script(include_str!(
            "../oracle/fixtures/composer_popups/mentions_state.jsonl"
        ))
        .open()
}

fn prompt(s: &Screen) -> usize {
    s.rows()
        .iter()
        .rposition(|r| r.starts_with('›'))
        .unwrap_or(usize::MAX)
}

#[test]
fn tab_puts_the_highlighted_skill_in_as_one_element_and_a_space() {
    let mut s = skills();
    s.type_text("$ru");
    s.keys("tab");
    s.assert_row(prompt(&s), "› $rustdoc");
    // the space after it: the next word stands apart
    s.type_text("x");
    s.assert_row(prompt(&s), "› $rustdoc x");
}

#[test]
fn down_moves_the_highlight_and_wraps_round_the_ends() {
    let mut s = skills();
    s.type_text("$ru").keys("down enter");
    s.assert_row_starts_with(prompt(&s), "› $rusty");
    // Ctrl+N and Ctrl+P are Down and Up
    let mut s = skills();
    s.type_text("$ru").keys("ctrl+n ctrl+n enter");
    s.assert_row_starts_with(prompt(&s), "› $rustdoc");
    let mut s = skills();
    s.type_text("$ru").keys("up enter");
    s.assert_row_starts_with(prompt(&s), "› $rusty");
}

#[test]
fn escape_closes_the_popup_for_this_token_until_it_changes() {
    // closed, Enter is the draft's: it goes out as typed, nothing is put in
    let mut s = skills();
    s.type_text("$ru").keys("esc enter");
    s.wait_for("$ru");
    assert_eq!(s.turns().len(), 1);
    // a changed token opens it again, and Enter picks
    let mut s = skills();
    s.type_text("$ru").keys("esc");
    s.type_text("sty").keys("enter");
    s.assert_row(prompt(&s), "› $rusty");
    assert!(s.turns().is_empty());
}

#[test]
fn enter_with_no_row_in_the_skill_popup_is_the_popups_and_sends_nothing() {
    let mut s = skills();
    s.type_text("$zzz").keys("enter");
    s.assert_row(prompt(&s), "› $zzz");
    assert!(s.turns().is_empty(), "nothing was sent");
}

#[test]
fn enter_with_no_row_in_the_at_popup_is_a_submit() {
    let mut s = skills();
    s.type_text("@zzzz").keys("enter");
    s.wait_for("@zzzz");
    assert_eq!(s.turns().len(), 1, "the draft went out");
}

#[test]
fn left_and_right_move_the_at_popups_tab_and_leave_the_caret() {
    let mut s = skills();
    s.type_text("@ru").keys("left right left");
    s.type_text("X");
    // the caret stayed at the end of the token
    s.assert_row(prompt(&s), "› @ruX");
}

#[test]
fn left_and_right_are_the_carets_in_the_skill_popup() {
    let mut s = skills();
    s.type_text("$ru").keys("left");
    s.type_text("X");
    s.assert_row(prompt(&s), "› $rXu");
}

#[test]
fn a_picked_skill_is_an_element_again_from_history() {
    let mut s = skills();
    s.type_text("$ru").keys("tab");
    s.type_text("hi").keys("enter");
    s.wait_for("hi");
    assert_eq!(s.turns().len(), 1);
    s.keys("up");
    s.assert_row(prompt(&s), "› $rustdoc hi");
    // an element goes whole: the skill is deleted by one key, its space stays
    s.keys("home delete");
    s.assert_row(prompt(&s), "›  hi");
}

fn side() -> Screen {
    Screen::build(Owner::ChatNavPane)
        .size(120, 24)
        .script(include_str!(
            "../oracle/fixtures/chat_commands_3/side.jsonl"
        ))
        .open()
}

/// The rows from the composer's prompt to the screen's end.
fn composer_rows(s: &Screen) -> Vec<String> {
    s.rows()[prompt(s)..].to_vec()
}

/// The oracle's `mention_menu_reserves_height_above_composer_and_owns_cursor_over_interactive_footer`
/// and `mention_scopes_overlay_history_without_moving_composer_or_footer`: the popup of any tab
/// sits above the composer, which keeps its rows, its caret and its footer, at every size.
#[test]
fn mention_menu_keeps_composer_rows_and_cursor_across_tabs() {
    for (width, height) in [
        (80, 32),
        (80, 12),
        (80, 7),
        (80, 6),
        (80, 5),
        (40, 32),
        (40, 12),
        (40, 7),
        (40, 6),
        (40, 5),
    ] {
        let mut s = Screen::build(Owner::ChatNavPane)
            .size(width, height)
            .script(include_str!(
                "../oracle/fixtures/composer_popups/mentions_state.jsonl"
            ))
            .open();
        s.type_text("@");
        let at = prompt(&s);
        let rows = composer_rows(&s);
        s.assert_cursor(3, at);
        for key in ["right", "right", "left", "left", "left"] {
            s.keys(key);
            assert_eq!(prompt(&s), at, "{width}x{height} after {key}");
            assert_eq!(composer_rows(&s), rows, "{width}x{height} after {key}");
            s.assert_cursor(3, at);
        }
        // Esc closes the popup: the composer stays where it was
        s.keys("esc");
        assert_eq!(prompt(&s), at, "{width}x{height} after esc");
        assert_eq!(composer_rows(&s), rows, "{width}x{height} after esc");
        s.assert_cursor(3, at);
    }
}

/// `/skills` `List skills` puts `$` in the composer (`insert_str("$")`) and its popup opens; Esc
/// closes the popup and leaves the `$`; leaving the menu with Esc inserts nothing.
#[test]
fn list_skills_puts_a_dollar_in_the_draft_and_opens_the_skill_popup() {
    let mut s = skills();
    s.type_text("/skills").keys("enter");
    s.assert_contains("List skills");
    s.keys("enter");
    s.assert_row(prompt(&s), "› $");
    s.assert_contains("rustdoc");
    s.keys("esc");
    s.assert_row(prompt(&s), "› $");
    s.assert_absent("rustdoc");

    let mut s = skills();
    s.type_text("/skills").keys("enter");
    s.keys("esc");
    s.assert_row(prompt(&s), "› Ask Codex to do anything");
    s.assert_absent("rustdoc");
}

/// A command a side conversation cannot run is listed after a search with its reason, and is no
/// pick: Down stays off it, Enter does not complete it.
#[test]
fn a_disabled_slash_command_is_listed_and_picks_nothing() {
    let mut s = side();
    s.type_text("/");
    s.assert_absent("/archive");
    s.type_text("arch");
    s.assert_contains("not available in a side conversation");
    s.keys("down");
    s.keys("enter");
    s.assert_absent("› /archive ");
}
