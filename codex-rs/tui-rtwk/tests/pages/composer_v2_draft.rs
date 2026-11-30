// test root: pages
//! `composer_v2` draft, edit keys and variants over the real `Keys` stack: the draft's atomic
//! elements (pastes, images), the kill ring, shell mode, undo and the editor's keys, as the oracle's
//! `chat_composer` and `textarea` tests show them. Spec: what the user sees of the draft and what
//! a submit sends.
#![allow(clippy::expect_used)]

use std::cell::Cell;
use std::rc::Rc;

use rtwk::provider::Provider;
use rtwk_test::{Options, Tester};

use crate::kit;
use codex_tui_core::keymap::{Keymap, KeymapSpec};
use codex_tui_rtwk::l10n::Lang;
use codex_tui_rtwk::pages::session::composer_v2::ComposerControllers;
use codex_tui_rtwk::pages::session::composer_v2::box_::{ChatComposer, Field, Keys, Layers};
use codex_tui_rtwk::pages::session::composer_v2::history::Recall;
use codex_tui_rtwk::pages::session::composer_v2::variants::{BareComposer, Look, PlainComposer};

struct Rig {
    t: Tester,
    c: ComposerControllers,
    sent: Rc<Cell<u32>>,
}

fn rig() -> Rig {
    let c = ComposerControllers::new(Lang::En);
    let sent = Rc::new(Cell::new(0));
    let counted = sent.clone();
    let keys = Keys {
        c: c.clone(),
        thread: None,
        tell: Rc::new(|_| {}),
        submit: Some(Rc::new(move || counted.set(counted.get() + 1))),
        gate: None,
        field: Field {
            placeholder: Some("ask"),
            ..Field::default()
        },
        layers: Layers::CHAT,
        owner: None,
    };
    let mut t = Tester::with(Options::new().size(60, 6));
    t.pump_widget(
        Provider::value_shared(Rc::new(Keymap::defaults())).child(rtwk::AnyWidget::from(keys)),
    );
    Rig { t, c, sent }
}

impl Rig {
    fn keys(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.t.press(key);
        }
        self.t.pump_for(crate::common::ms(20));
    }
    fn says(&self) -> String {
        self.c.text.text().to_string()
    }
}

fn big() -> String {
    "x".repeat(1200)
}

#[test]
fn a_large_paste_is_one_placeholder_and_a_submit_sends_it_whole() {
    let mut r = rig();
    r.t.type_text("a ");
    r.t.paste(&big());
    r.t.pump_for(crate::common::ms(20));
    assert_eq!(r.says(), "a [Pasted Content 1200 chars]");
    assert_eq!(r.c.draft.message(&[]).text, format!("a {}", big()));
}

#[test]
fn backspace_takes_a_placeholder_whole() {
    let mut r = rig();
    r.t.type_text("a ");
    r.t.paste(&big());
    r.keys("backspace");
    assert_eq!(r.says(), "a ");
    assert!(r.c.draft.elements().is_empty());
}

#[test]
fn the_caret_does_not_stop_inside_a_placeholder() {
    let mut r = rig();
    r.t.paste(&big());
    r.t.type_text(" z");
    r.keys("left left left");
    let at = r.c.text.selection().extent_offset;
    assert_eq!(
        at, 0,
        "one step left from the end of a placeholder crosses it"
    );
}

#[test]
fn undo_gives_a_deleted_placeholder_back_with_its_paste() {
    let mut r = rig();
    r.t.paste(&big());
    r.keys("backspace");
    assert_eq!(r.says(), "");
    r.keys("ctrl+z");
    assert_eq!(r.says(), "[Pasted Content 1200 chars]");
    assert_eq!(r.c.draft.message(&[]).text, big());
}

#[test]
fn a_bang_first_is_shell_mode_and_the_message_puts_it_back() {
    let mut r = rig();
    r.t.type_text("!ls");
    r.t.pump_for(crate::common::ms(20));
    assert!(r.c.draft.shell());
    assert_eq!(r.says(), "ls");
    assert_eq!(Recall::entry(&r.c.draft).text, "!ls");
    assert_eq!(r.c.draft.message(&[]).text, "!ls");
}

#[test]
fn backspace_at_the_start_leaves_shell_mode() {
    let mut r = rig();
    r.t.type_text("!ls");
    r.keys("home backspace");
    assert!(!r.c.draft.shell());
    assert_eq!(r.says(), "ls");
}

#[test]
fn kill_line_end_and_yank_use_one_register() {
    let mut r = rig();
    r.t.type_text("hello world");
    r.keys("home right right right right right ctrl+k");
    assert_eq!(r.says(), "hello");
    r.keys("ctrl+y ctrl+y");
    assert_eq!(r.says(), "hello world world");
}

#[test]
fn the_kill_of_a_placeholder_is_yanked_with_its_paste() {
    let mut r = rig();
    r.t.paste(&big());
    r.keys("ctrl+u");
    assert_eq!(r.says(), "");
    r.keys("ctrl+y");
    assert_eq!(r.says(), "[Pasted Content 1200 chars]");
    assert_eq!(r.c.draft.message(&[]).text, big());
}

#[test]
fn ctrl_c_clears_a_draft_and_keeps_it_for_up() {
    let mut r = rig();
    r.t.type_text("keep me");
    r.keys("ctrl+c");
    assert_eq!(r.says(), "");
    r.keys("up");
    assert_eq!(r.says(), "keep me");
}

#[test]
fn enter_submits_and_ctrl_j_breaks_the_line() {
    let mut r = rig();
    r.t.type_text("one");
    r.keys("ctrl+j");
    r.t.type_text("two");
    r.t.pump_for(crate::common::ms(20));
    assert_eq!(r.says(), "one\ntwo");
    assert_eq!(r.sent.get(), 0);
    r.t.pump_for(crate::common::ms(500));
    r.keys("enter");
    assert_eq!(r.sent.get(), 1);
}

#[test]
fn vim_mode_shows_in_the_caret_and_normal_keys_do_not_type() {
    let mut r = rig();
    r.t.type_text("ab");
    r.c.vim.set_enabled(true);
    r.t.pump_for(crate::common::ms(20));
    r.keys("0 x");
    assert_eq!(r.says(), "b");
}

#[test]
fn a_dropped_image_path_is_an_image_placeholder() {
    let file = kit::image_file_sized("v2-shot.png", 1, 1);
    let mut r = rig();
    r.t.paste(&file.display().to_string());
    r.t.pump_for(crate::common::ms(20));
    assert!(r.says().starts_with("[Image #1]"), "{}", r.says());
    assert_eq!(r.c.draft.message(&[]).images.len(), 1);
}

fn mount(widget: impl Into<rtwk::AnyWidget>) -> Tester {
    let mut t = Tester::with(Options::new().size(60, 8));
    t.pump_widget(Provider::value_shared(Rc::new(Keymap::defaults())).child(widget.into()));
    t
}

#[test]
fn the_chat_composer_draws_the_prompt_the_placeholder_and_the_shell_mark() {
    let c = ComposerControllers::new(Lang::En);
    let keys = Keys {
        c,
        thread: None,
        tell: Rc::new(|_| {}),
        submit: None,
        gate: None,
        field: Field::default(),
        layers: Layers::CHAT,
        owner: None,
    };
    let mut t = mount(ChatComposer { keys, off: None });
    assert!(
        t.screen().contains("› Ask Codex to do anything"),
        "{}",
        t.screen()
    );
    t.type_text("!ls");
    t.pump_for(crate::common::ms(20));
    assert!(
        t.screen().contains("! ls") || t.screen().contains("!ls"),
        "{}",
        t.screen()
    );
    assert!(!t.screen().contains("Ask Codex"), "{}", t.screen());
}

#[test]
fn a_lone_bang_is_shell_mode_with_no_placeholder() {
    let c = ComposerControllers::new(Lang::En);
    let keys = Keys {
        c: c.clone(),
        thread: None,
        tell: Rc::new(|_| {}),
        submit: None,
        gate: None,
        field: Field::default(),
        layers: Layers::CHAT,
        owner: None,
    };
    let mut t = mount(ChatComposer { keys, off: None });
    t.type_text("!");
    t.pump_for(crate::common::ms(500));
    assert!(c.draft.shell());
    assert!(!t.screen().contains("Ask Codex"), "{}", t.screen());
}

#[test]
fn the_history_search_takes_the_thumbnails_away() {
    use rtwk::graphics::GraphicsScope;
    use rtwk_core::graphics::{GraphicsCaps, GraphicsProtocol};
    let file = kit::image_file_sized("v2-thumb.png", 1, 1);
    let c = ComposerControllers::new(Lang::En);
    let keys = Keys {
        c,
        thread: None,
        tell: Rc::new(|_| {}),
        submit: None,
        gate: None,
        field: Field::default(),
        layers: Layers::CHAT,
        owner: None,
    };
    let caps = GraphicsCaps {
        protocol: GraphicsProtocol::Kitty,
        ..GraphicsCaps::default()
    };
    let mut t = Tester::with(Options::new().size(60, 8).graphics(GraphicsProtocol::Kitty));
    t.pump_widget(GraphicsScope::new(
        caps,
        Provider::value_shared(Rc::new(Keymap::defaults()))
            .child(rtwk::AnyWidget::from(ChatComposer { keys, off: None })),
    ));
    t.paste(&file.display().to_string());
    t.pump_for(crate::common::ms(50));
    let row = |t: &Tester| t.lines().iter().position(|l| l.starts_with('›'));
    assert!(row(&t).is_some_and(|r| r >= 3), "{}", t.screen());
    t.press("ctrl+r");
    t.pump_for(crate::common::ms(50));
    assert_eq!(row(&t), Some(0), "{}", t.screen());
}

#[test]
fn a_plain_composer_keeps_bang_and_slash_as_text_and_refuses_a_long_answer() {
    let c = ComposerControllers::plain(Lang::En);
    let refused = Rc::new(Cell::new(0usize));
    let sent = Rc::new(Cell::new(0u32));
    let (r, s) = (refused.clone(), sent.clone());
    let mut t = mount(PlainComposer {
        c: c.clone(),
        look: Look::default(),
        on_submit: Rc::new(move || s.set(s.get() + 1)),
        on_too_long: Some(Rc::new(move |n| r.set(n))),
        owner: None,
    });
    t.type_text("!/x");
    t.pump_for(crate::common::ms(500));
    assert_eq!(c.text.text().to_string(), "!/x");
    assert!(!c.draft.shell());
    t.press("enter");
    assert_eq!(sent.get(), 1);
    c.text
        .reset(&"y".repeat(codex_tui_core::screens::composer::MAX_INPUT_CHARS + 1));
    t.press("enter");
    assert_eq!(sent.get(), 1);
    assert_eq!(
        refused.get(),
        codex_tui_core::screens::composer::MAX_INPUT_CHARS + 1
    );
}

#[test]
fn the_bare_composer_breaks_the_line_on_enter() {
    let c = ComposerControllers::new(Lang::En);
    let mut t = mount(BareComposer { c: c.clone() });
    t.type_text("a");
    t.pump_for(crate::common::ms(500));
    t.press("enter");
    t.type_text("b");
    t.pump_for(crate::common::ms(500));
    assert_eq!(c.text.text().to_string(), "a\nb");
}

#[test]
fn the_box_raises_what_the_keys_ask_to_the_actions_above_it() {
    use codex_tui_rtwk::pages::session::composer_v2::box_::ComposerBox;
    use codex_tui_rtwk::pages::session::intents::VimToggledIntent;
    use rtwk::focus::{Action, ActionCx, Actions};

    struct Noted(Rc<Cell<Option<bool>>>);
    impl Action<VimToggledIntent> for Noted {
        fn invoke(&self, intent: &VimToggledIntent, _: &mut ActionCx<'_>) {
            self.0.set(Some(intent.0));
        }
    }
    let c = ComposerControllers::new(Lang::En);
    let keys = Keys {
        c: c.clone(),
        thread: None,
        tell: Rc::new(|_| {}),
        submit: None,
        gate: None,
        field: Field::default(),
        layers: Layers::CHAT,
        owner: None,
    };
    let seen = Rc::new(Cell::new(None));
    let boxed = ComposerBox {
        chat: ChatComposer { keys, off: None },
        voice: rtwk::layout::SizedBox::shrink().into(),
        around: None,
    };
    let km = Keymap::resolve(&KeymapSpec::default().with("global", "toggle_vim_mode", &["f9"]))
        .expect("keymap");
    let mut t = Tester::with(Options::new().size(60, 8));
    t.pump_widget(
        Provider::value_shared(Rc::new(km)).child(rtwk::AnyWidget::from(
            Actions::new(boxed.slot()).action(Noted(seen.clone())),
        )),
    );
    assert!(
        t.screen().contains("› Ask Codex to do anything"),
        "{}",
        t.screen()
    );
    t.press("f9");
    assert_eq!(seen.get(), Some(true));
    assert!(c.vim.enabled());
}
