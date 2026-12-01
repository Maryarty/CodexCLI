#![allow(clippy::expect_used, clippy::unwrap_used)]

//! The text of an assistant message that is not mounted (`transcript::markdown_text`): the
//! model that the questions sheet measures with and the transcript's `text_of` falls back to,
//! held to what a `SelectionArea` over the mounted cell selects. A source the model answers
//! `None` for is not modelled; one it answers must be the selection.
//!
//! Ported with the switch to the new transcript (sp-page S2): the old `item_text` /
//! `mounted_parts` / `Targets` model of an unmounted item is gone (a row's text is
//! `rows::text_of`, a copy target is the `CopyController`'s over the list's text; both are
//! tested in `transcript.rs`). What stays is the model of a Markdown column, which has no
//! other judge than the mounted selection.

use std::rc::Rc;

use codex_tui_core::app::facts::Rendering;
use codex_tui_core::question_reply::QuestionText;
use codex_tui_core::threads::Item;
use codex_tui_rtwk::app::theme::Tokens;
use codex_tui_rtwk::pages::session::cells::agent;
use codex_tui_rtwk::pages::session::cells::citation::blocks_of;
use codex_tui_rtwk::pages::session::cells::strings::EN as CELLS;
use codex_tui_rtwk::pages::session::cells::{CellEnv, Place, cell};
use codex_tui_rtwk::pages::session::strings::EN as CHAT;
use codex_tui_rtwk::pages::session::transcript::copy::Fill;
use codex_tui_rtwk::pages::session::transcript::markdown_text;
use rtwk::AnyWidget;
use rtwk::gestures::{SelectionArea, SelectionAreaController};
use rtwk::style::{Attrs, Style};
use rtwk_core::input::{Mods, MouseKind};
use rtwk_rich::markdown::MarkdownTheme;

const WIDTH: u16 = 60;
const HEIGHT: u16 = 40;
const BULLET: &str = "• ";

/// What a drag over the whole mounted message selects.
fn selected(source: &str) -> String {
    let theme = MarkdownTheme::default();
    selection_of(agent::message(
        source,
        false,
        None,
        &agent::Look {
            bullet: BULLET,
            bullet_style: Style::new(),
            markdown: &theme,
            cells: &CELLS,
        },
    ))
}

/// What a drag over the whole mounted `widget` selects.
fn selection_of(widget: AnyWidget) -> String {
    let selection = SelectionAreaController::new();
    let mut t = rtwk_test::Tester::with(rtwk_test::Options::new().size(WIDTH, HEIGHT));
    t.pump_widget(
        SelectionArea::new(widget)
            .trim_trailing_blanks(false)
            .controller(selection.clone()),
    );
    t.mouse(MouseKind::Down, 0, 0, 0, Mods::NONE);
    t.mouse(MouseKind::Drag, WIDTH - 1, HEIGHT - 1, 0, Mods::NONE);
    t.mouse(MouseKind::Up, WIDTH - 1, HEIGHT - 1, 0, Mods::NONE);
    t.pump();
    selection.text()
}

/// The model's text of `source` as the cell draws it, with the math preference `rendering`.
fn modelled_with(source: &str, rendering: Rendering) -> Option<String> {
    markdown_text::drawn(&blocks_of(source, false, None, &CELLS, rendering))
}

fn modelled(source: &str) -> Option<String> {
    modelled_with(source, Rendering::default())
}

/// Sources the model answers: each is one the selection must equal.
const CORPUS: &[&str] = &[
    "Needle one",
    "para one\n\npara two",
    "# Heading\ntext here",
    "# One\n\n## Two\n\n### Three\n\nx",
    "- a\n- b",
    "- a\n\n- b",
    "1. one\n2. two",
    "- a\n  - nested\n- b",
    "- [ ] todo\n- [x] done",
    "- first item\n\n  second paragraph of it\n- next",
    "- item\n\n  ```\n  code\n  ```\n- next",
    "- item\n  > quote\n- next",
    "1. a\n   1. b\n2. c",
    "- a\n\n  - nested\n\n- b",
    "> - a\n> - b",
    "> # head\n> text",
    "text\n\n```\ncode\n```\n\n> q",
    "**bold** and `code` and [link](http://x.y)",
    "<http://x.y>",
    "see http://x.y now",
    "![alt text](i.png)",
    "~~gone~~ and *em*",
    "```rust\nfn x() {}\n```",
    "```\na\n\nb\n```",
    "    indented code",
    "line one\nline two",
    "hard  \nbreak",
    "> quote\n> more",
    "> a\n>\n> b",
    "| a | b |\n|---|---|\n| 1 | 2 |",
    "| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |",
    "| **a** | `b` |\n|---|---|\n| [x](http://y.z) | 2 |",
    "# T\n\nintro text\n\n- a\n- b\n\n```sh\nls\n```\n\nbye",
    "[ref]\n\n[ref]: http://x.y",
    // formulas: what the view draws for them (rtwk-math), a display formula a block of its own
    "Area $\\pi r^2$ of a circle",
    "**bold $\\alpha$** text",
    "# Head $\\alpha$",
    "- item $x^2$\n- two",
    "| a | b |\n|---|---|\n| $x$ | 2 |",
    "bad $\\unknown{x}$ here",
    "before\n\n$$\\frac{a}{b}$$\n\nafter",
    "text $$\\frac{a}{b}$$ more",
    "$$\\frac{a}{b}$$",
    "> quoted $$x^2$$ here",
    "- item $$x^2$$ here\n- two",
    "a long paragraph that goes on and on past the sixty columns the message is drawn in, so it wraps",
];

/// Sources the model leaves out: it must say so, not guess.
const UNMODELLED: &[&str] = &["above\n\n---\n\nbelow"];

#[test]
fn the_model_is_the_mounted_selection() {
    let mut wrong = Vec::new();
    for source in CORPUS {
        match modelled(source) {
            Some(model) => {
                let mounted = selected(source);
                if model != mounted {
                    wrong.push(format!(
                        "{source:?}\n   model   {model:?}\n   mounted {mounted:?}"
                    ));
                }
            }
            None => wrong.push(format!("{source:?}: not modelled")),
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The texts of the `Text`s of `widget` as the list's selection reads a mounted row: the
/// selectables below the row, a gutter in its `ExcludeSelection` too, in the order of the tree.
fn nodes_of(widget: AnyWidget) -> Vec<String> {
    fn walk(tree: &rtwk_render::RenderTree, id: rtwk_render::RenderId, out: &mut Vec<String>) {
        if let Some(selectable) = tree.selectable(id) {
            out.push(selectable.selectable_text());
        } else {
            for child in tree.children(id) {
                walk(tree, child, out);
            }
        }
    }
    let mut t = rtwk_test::Tester::with(rtwk_test::Options::new().size(WIDTH, HEIGHT));
    t.pump_widget(widget);
    let tree = t.tree().expect("the app runs").render_tree();
    let mut out = Vec::new();
    if let Some(root) = tree.root() {
        walk(tree, root, &mut out);
    }
    out
}

/// A range of a row is a node and an offset in the node's text: the model of a row the list's
/// selection maps through is the mounted `Text`s joined by one line break, whatever lies between
/// two blocks on the screen (that is in a copy, which the area derives from the layout).
#[test]
fn the_row_model_is_the_mounted_nodes_joined_by_a_line_break() {
    let theme = MarkdownTheme::default();
    let mut wrong = Vec::new();
    for source in CORPUS {
        let model = markdown_text::nodes(&blocks_of(
            source,
            false,
            None,
            &CELLS,
            Rendering::default(),
        ))
        .map(|nodes| {
            // the frame of a message puts its bullet, a gutter `Text`, before the body
            std::iter::once(BULLET)
                .chain(nodes.iter().map(|node| node.text.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
        });
        let mounted = nodes_of(agent::message(
            source,
            false,
            None,
            &agent::Look {
                bullet: BULLET,
                bullet_style: Style::new(),
                markdown: &theme,
                cells: &CELLS,
            },
        ))
        .join("\n");
        if model.as_deref() != Some(mounted.as_str()) {
            wrong.push(format!(
                "{source:?}\n   model   {model:?}\n   mounted {mounted:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn the_quote_fill_follows_the_real_nodes_of_agent_and_question_cells() {
    let tokens = Tokens::new(Rc::new(rtwk::prelude::ThemeData::DARK));
    let markdown = MarkdownTheme::default();
    let style = Style::new();
    let cell_env = CellEnv {
        tokens: &tokens,
        markdown: &markdown,
        prompt_surface: &style,
        chat: &CHAT,
        cells: &CELLS,
        bullet: BULLET,
        bullet_style: &style,
        cwd: None,
        detailed: false,
        raw: false,
        show_raw_reasoning: false,
    };
    for (text, questions, quote_block) in [
        ("First paragraph\n\n> Quote to copy", None, 1),
        (
            "First **question**?\n- One\n\nSecond question?\n\n> Quote to copy",
            Some(vec![
                QuestionText {
                    title: "First **question**?".into(),
                    options: vec!["One".into()],
                },
                QuestionText {
                    title: "Second question?".into(),
                    options: Vec::new(),
                },
            ]),
            3,
        ),
    ] {
        let item = Item::Agent {
            text: text.into(),
            phase: None,
            questions,
        };
        let quote = Place {
            fill: Some(Fill::Block(quote_block)),
            ..Place::default()
        };
        let mut tester = rtwk_test::Tester::with(rtwk_test::Options::new().size(WIDTH, HEIGHT));
        tester.pump_widget(cell(&item, &cell_env, &quote));
        let quote_row = tester
            .screen()
            .lines()
            .position(|row| row.contains("Quote to copy"))
            .expect("quote shown");
        assert!(
            tester
                .cell(usize::from(WIDTH) - 2, quote_row)
                .attrs
                .intersects(Attrs::REVERSE)
        );
        assert!(
            !tester
                .cell(usize::from(WIDTH) - 2, 0)
                .attrs
                .intersects(Attrs::REVERSE)
        );
    }
}

#[test]
fn what_the_model_does_not_know_it_leaves_out() {
    for source in UNMODELLED {
        assert_eq!(modelled(source), None, "{source:?}");
    }
}

/// `tui.rendering.math` off: a formula is the source it was written as, in the model that find,
/// select and copy read too; on, it is what the view draws and the text is found by its words.
#[test]
fn a_formula_follows_the_math_preference() {
    let source = "Area $\\pi r^2$ of a circle";
    let model = |math: bool| {
        modelled_with(
            source,
            Rendering {
                math,
                ..Rendering::default()
            },
        )
        .expect("a message with a formula is modelled")
    };
    let on = model(true);
    assert!(on.contains("circle"), "{on:?}");
    assert!(on.contains('\u{3c0}'), "{on:?}");
    assert!(!on.contains('$'), "{on:?}");
    let off = model(false);
    assert!(off.contains("$\\pi r^2$"), "{off:?}");
}
