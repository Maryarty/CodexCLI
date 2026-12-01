// test root: pages
//! What the page's edges do to a draft that no key does: the answers a turn's end gave back
//! join it as one edit (`edges::recovered`), and a path picked in the `@` popup while Vim's
//! Replace mode is on. Spec: the oracle's `append_recovered_drafts` and
//! `vim_replace_completion_preserves_suffix` (its file results come from a search over the
//! session's directory: here the model's answer is seeded by hand).
#![allow(clippy::expect_used)]

use std::rc::Rc;

use rtwk::editing::TextSelection;
use rtwk::provider::Provider;
use rtwk_test::{Options, Tester};

use codex_tui_core::data::files::{FileMatch, FileMatches, MatchType};
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::VIM_NORMAL_START_DELETE_OPERATOR;
use codex_tui_rtwk::l10n::Lang;
use codex_tui_rtwk::pages::session::composer::box_::{Field, Keys, Layers};
use codex_tui_rtwk::pages::session::composer::edges;
use codex_tui_rtwk::pages::session::composer::popups::MentionSources;
use codex_tui_rtwk::pages::session::thread_ui::ThreadUi;

/// A thread's controllers with Vim on and `text` as the draft, the caret at its end.
fn vim_ui(text: &str) -> ThreadUi {
    let ui = ThreadUi::new(Lang::En);
    ui.composer.vim.set_enabled(true);
    ui.composer.vim.reset_for_new_buffer();
    ui.composer.draft.edited(text);
    ui.composer.vim.escape();
    ui
}

fn says(ui: &ThreadUi) -> String {
    ui.composer.text.text().to_string()
}

/// A recovered answer follows a blank line and is one step of undo.
#[test]
fn a_recovered_answer_is_one_undoable_edit() {
    let ui = vim_ui("abc");
    edges::recovered(&ui, "answer");
    assert_eq!(says(&ui), "abc\n\nanswer");
    ui.composer.vim.undo();
    assert_eq!(says(&ui), "abc");
    ui.composer.vim.redo();
    assert_eq!(says(&ui), "abc\n\nanswer");
    // an empty draft takes it without the blank line
    let ui = vim_ui("");
    edges::recovered(&ui, "answer");
    assert_eq!(says(&ui), "answer");
}

#[test]
fn a_large_recovered_answer_is_a_placeholder() {
    let ui = vim_ui("abc");
    let answer = "x".repeat(1001);
    edges::recovered(&ui, &answer);
    assert_eq!(says(&ui), "abc\n\n[Pasted Content 1001 chars]");
    assert_eq!(ui.composer.draft.sent_text(), format!("abc\n\n{answer}"));
}

/// The draft becomes a prompt: a shell mode or a `/command` it began with is escaped.
#[test]
fn a_recovered_answer_escapes_the_command_prefix() {
    let ui = vim_ui("echo");
    ui.composer.draft.set_shell(true);
    edges::recovered(&ui, "answer");
    assert_eq!(
        (says(&ui).as_str(), ui.composer.draft.shell()),
        ("\\!echo\n\nanswer", false)
    );
    ui.composer.vim.undo();
    assert_eq!(
        (says(&ui).as_str(), ui.composer.draft.shell()),
        ("echo", true)
    );
    let ui = vim_ui("/diff");
    edges::recovered(&ui, "answer");
    assert_eq!(says(&ui), "\\/diff\n\nanswer");
    // a path is not a command
    let ui = vim_ui("/tmp/x");
    edges::recovered(&ui, "answer");
    assert_eq!(says(&ui), "/tmp/x\n\nanswer");
}

/// A command that waited for its next key is cancelled.
#[test]
fn a_recovered_answer_cancels_a_waiting_query() {
    let ui = vim_ui("existing draft");
    ui.composer.vim.run(VIM_NORMAL_START_DELETE_OPERATOR);
    assert!(ui.composer.vim.is_operator_pending());
    edges::recovered(&ui, "answer");
    assert!(!ui.composer.vim.is_operator_pending());
    assert_eq!(says(&ui), "existing draft\n\nanswer");
}

/// While the history search shows a preview, the answer goes to the draft Esc will bring back.
#[test]
fn a_recovered_answer_goes_to_the_draft_a_search_kept() {
    let ui = vim_ui("bc");
    ui.composer.history.open();
    ui.composer.text.set_text("archived prompt");
    edges::recovered(&ui, "answer");
    assert_eq!(says(&ui), "archived prompt");
    assert!(ui.composer.history.searching());
    ui.composer.history.cancel();
    assert_eq!(says(&ui), "bc\n\nanswer");
}

/// A path picked in the `@` popup in Replace mode keeps the suffix, and Backspace puts back
/// nothing of what the completion replaced.
#[test]
fn a_path_in_replace_mode_keeps_the_suffix_and_what_backspace_could_restore() {
    for (path, typed) in [("ma", "@ma"), ("src/main.rs", "@ma")] {
        let ui = vim_ui("abc next");
        let c = ui.composer.clone();
        c.mentions.set_sources(MentionSources {
            file_matches: FileMatches {
                query: "ma".to_owned(),
                matches: vec![FileMatch {
                    path: path.to_owned(),
                    match_type: MatchType::File,
                    score: 1,
                    indices: None,
                }],
            },
            ..MentionSources::default()
        });
        let keys = Keys {
            c: c.clone(),
            thread: None,
            tell: Rc::new(|_| {}),
            submit: None,
            gate: None,
            field: Field::default(),
            // the oracle's test turns the paste burst off: Enter after typed text is no newline
            layers: Layers {
                burst: false,
                ..Layers::CHAT
            },
            owner: None,
            under: None,
            restricted: None,
        };
        let mut t = Tester::with(Options::new().size(60, 8));
        t.pump_widget(
            Provider::value_shared(Rc::new(Keymap::defaults())).child(rtwk::AnyWidget::from(keys)),
        );
        c.text.set_selection(TextSelection::collapsed(0));
        t.press("shift+r");
        t.type_text(typed);
        assert_eq!(says(&ui), "@ma next");
        t.press("enter");
        t.pump_for(crate::common::ms(20));
        assert_eq!(says(&ui), format!("{path}  next"));
        assert_eq!(c.text.selection().extent_offset, path.len() + 1);
        // what the completion replaced is not what Backspace puts back
        t.press("backspace");
        assert_eq!(says(&ui), format!("{path} next"));
        assert_eq!(c.text.selection().extent_offset, path.len());
    }
}
