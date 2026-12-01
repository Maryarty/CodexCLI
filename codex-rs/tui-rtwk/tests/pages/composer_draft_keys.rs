// test root: pages
//! `composer` draft, edit keys and variants over the real `Keys` stack: the draft's atomic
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
use codex_tui_rtwk::pages::session::composer::ComposerControllers;
use codex_tui_rtwk::pages::session::composer::box_::{ChatComposer, Field, Keys, Layers};
use codex_tui_rtwk::pages::session::composer::history::Recall;
use codex_tui_rtwk::pages::session::composer::variants::{BareComposer, Look, PlainComposer};

struct Rig {
    t: Tester,
    c: ComposerControllers,
    sent: Rc<Cell<u32>>,
}

fn rig() -> Rig {
    rig_with(Keymap::defaults())
}

fn rig_with(km: Keymap) -> Rig {
    use rtwk::{AnyWidget, Cx, State, StatefulWidget, impl_widget};
    #[derive(Clone)]
    struct RigHost {
        c: ComposerControllers,
        sent: Rc<Cell<u32>>,
    }
    struct RigHostState;
    impl StatefulWidget for RigHost {
        type State = RigHostState;
        fn create_state(&self) -> RigHostState {
            RigHostState
        }
    }
    impl_widget!(stateful RigHost);
    impl State for RigHostState {
        type Widget = RigHost;
        type Msg = ();
        fn build(&self, w: &RigHost, cx: &mut Cx<'_, Self>) -> AnyWidget {
            let counted = w.sent.clone();
            Keys {
                c: w.c.clone(),
                thread: None,
                submit: Some(cx.callback(move |_, ()| counted.set(counted.get() + 1))),
                gate: None,
                field: Field {
                    placeholder: Some("ask"),
                    ..Field::default()
                },
                layers: Layers::CHAT,
                owner: None,
                under: None,
                restricted: None,
            }
            .into()
        }
    }
    let c = ComposerControllers::new(Lang::En);
    let sent = Rc::new(Cell::new(0));
    let mut t = Tester::with(Options::new().size(60, 6));
    t.pump_widget(
        Provider::value_shared(Rc::new(km)).child(rtwk::AnyWidget::from(RigHost {
            c: c.clone(),
            sent: sent.clone(),
        })),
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

/// The numbering of the images of a draft: the remote rows first, then the local ones in the
/// order they were attached, with no gap.
mod images {
    use super::*;

    fn attached(names: &[&str]) -> ComposerControllers {
        let c = ComposerControllers::new(Lang::En);
        for name in names {
            c.draft
                .attach_image(kit::image_file_sized(&format!("n-{name}"), 1, 1));
        }
        c
    }

    fn urls(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| format!("https://x/{n}.png")).collect()
    }

    fn files(c: &ComposerControllers) -> Vec<std::path::PathBuf> {
        c.draft
            .message(&[])
            .images
            .iter()
            .map(|image| image.path.clone())
            .collect()
    }

    #[test]
    fn images_are_numbered_as_attached() {
        let c = attached(&["a.png", "b.png"]);
        assert_eq!(&*c.text.text(), "[Image #1][Image #2]");
    }

    #[test]
    fn a_deleted_image_leaves_no_gap_and_keeps_its_file() {
        let c = attached(&["a.png", "b.png", "c.png"]);
        c.text.replace(0, "[Image #1]".len(), "");
        assert_eq!(&*c.text.text(), "[Image #1][Image #2]");
        assert_eq!(
            files(&c),
            vec![
                kit::image_file_sized("n-b.png", 1, 1),
                kit::image_file_sized("n-c.png", 1, 1)
            ]
        );
    }

    #[test]
    fn typing_inside_a_placeholder_breaks_it_and_drops_the_image() {
        let c = attached(&["a.png"]);
        c.text.replace(3, 3, "x");
        assert!(files(&c).is_empty());
    }

    #[test]
    fn local_images_are_numbered_after_the_remote_ones() {
        let c = ComposerControllers::new(Lang::En);
        c.remote.set(urls(&["a", "b"]));
        c.draft.attach_image(kit::image_file_sized("n-a.png", 1, 1));
        assert_eq!(&*c.text.text(), "[Image #3]");
        c.draft.attach_image(kit::image_file_sized("n-b.png", 1, 1));
        assert_eq!(&*c.text.text(), "[Image #3][Image #4]");
        // a remote row less, and the local ones close the gap
        c.remote.take();
        assert_eq!(&*c.text.text(), "[Image #1][Image #2]");
    }

    #[test]
    fn setting_the_remote_images_renumbers_the_local_ones() {
        let c = attached(&["a.png"]);
        assert_eq!(&*c.text.text(), "[Image #1]");
        c.remote.set(urls(&["a"]));
        assert_eq!(&*c.text.text(), "[Image #2]");
        assert_eq!(c.draft.message(&[]).images[0].range, 0..10);
    }
}

#[test]
fn a_kept_draft_comes_back_with_its_remote_images() {
    let mut r = rig();
    let urls = vec!["https://x/a.png".to_owned(), "https://x/b.png".to_owned()];
    r.c.remote.set(urls.clone());
    r.t.type_text("hello");
    r.keys("ctrl+c");
    assert_eq!(r.says(), "");
    assert!(r.c.remote.is_empty(), "the draft is clear");
    r.keys("up");
    assert_eq!(r.says(), "hello");
    assert_eq!(r.c.remote.urls(), urls);
    assert_eq!(r.c.remote.selected(), None);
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
        submit: None,
        gate: None,
        field: Field::default(),
        layers: Layers::CHAT,
        owner: None,
        under: None,
        restricted: None,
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
        submit: None,
        gate: None,
        field: Field::default(),
        layers: Layers::CHAT,
        owner: None,
        under: None,
        restricted: None,
    };
    let mut t = mount(ChatComposer { keys, off: None });
    t.type_text("!");
    t.pump_for(crate::common::ms(500));
    assert!(c.draft.shell());
    assert!(!t.screen().contains("Ask Codex"), "{}", t.screen());
}

#[test]
fn the_history_search_takes_the_thumbnails_away() {
    use codex_tui_core::features::FeatureStates;
    use codex_tui_rtwk::pages::session::composer::images::page_room;
    use rtwk::graphics::GraphicsScope;
    use rtwk_core::graphics::{GraphicsCaps, GraphicsProtocol};
    let file = kit::image_file_sized("v2-thumb.png", 1, 1);
    let c = ComposerControllers::new(Lang::En);
    let keys = Keys {
        c,
        thread: None,
        submit: None,
        gate: None,
        field: Field::default(),
        layers: Layers::CHAT,
        owner: None,
        under: None,
        restricted: None,
    };
    let caps = GraphicsCaps {
        protocol: GraphicsProtocol::Kitty,
        ..GraphicsCaps::default()
    };
    let mut t = Tester::with(Options::new().size(60, 8).graphics(GraphicsProtocol::Kitty));
    t.pump_widget(GraphicsScope::new(
        caps,
        page_room(
            Provider::value(FeatureStates::default())
                .child(
                    Provider::value_shared(Rc::new(Keymap::defaults()))
                        .child(rtwk::AnyWidget::from(ChatComposer { keys, off: None })),
                )
                .into(),
        ),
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
    use rtwk::{AnyWidget, Cx, State, StatefulWidget, impl_widget};
    #[derive(Clone)]
    struct Host {
        c: ComposerControllers,
        sent: Rc<Cell<u32>>,
        refused: Rc<Cell<usize>>,
    }
    struct HostState;
    impl StatefulWidget for Host {
        type State = HostState;
        fn create_state(&self) -> HostState {
            HostState
        }
    }
    impl_widget!(stateful Host);
    impl State for HostState {
        type Widget = Host;
        type Msg = ();
        fn build(&self, w: &Host, cx: &mut Cx<'_, Self>) -> AnyWidget {
            let (s, r) = (w.sent.clone(), w.refused.clone());
            PlainComposer {
                c: w.c.clone(),
                look: Look::default(),
                on_submit: Some(cx.callback(move |_, ()| s.set(s.get() + 1))),
                on_too_long: Some(cx.callback(move |_, n| r.set(n))),
                owner: None,
            }
            .into()
        }
    }

    let c = ComposerControllers::plain(Lang::En);
    let refused = Rc::new(Cell::new(0usize));
    let sent = Rc::new(Cell::new(0u32));
    let mut t = mount(Host {
        c: c.clone(),
        sent: sent.clone(),
        refused: refused.clone(),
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
    use codex_tui_rtwk::pages::session::composer::box_::ComposerBox;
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
        submit: None,
        gate: None,
        field: Field::default(),
        layers: Layers::CHAT,
        owner: None,
        under: None,
        restricted: None,
    };
    let seen = Rc::new(Cell::new(None));
    let boxed = ComposerBox {
        chat: ChatComposer { keys, off: None },
        voice: rtwk::layout::SizedBox::shrink().into(),
        sparkle: None,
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

#[test]
fn remapping_rtwk_native_editor_keys_runs_the_remapped_action() {
    let km = Keymap::resolve(
        &KeymapSpec::default()
            .with("editor", "move_left", &["ctrl-b"])
            .with("editor", "move_up", &["left"])
            .with("editor", "move_line_start", &["ctrl-a"])
            .with("editor", "move_line_end", &["home", "ctrl-e"]),
    )
    .expect("keymap");
    let mut r = rig_with(km);
    r.t.paste("abc\ndef");
    r.t.pump_for(crate::common::ms(20));
    // `left` is remapped to `move_up`: moves from line 2 end ("def|") to line 1 end ("abc|")
    r.keys("left");
    assert_eq!(r.c.text.selection().extent_offset, 3);
    // `left` on line 1 does not fall through to TextArea's native Left
    r.keys("left");
    assert_eq!(r.c.text.selection().extent_offset, 3);
    // move to line 1 start via `ctrl+a`, then `home` (remapped to `move_line_end`) jumps to EOL
    r.keys("ctrl+a");
    assert_eq!(r.c.text.selection().extent_offset, 0);
    r.keys("home");
    assert_eq!(r.c.text.selection().extent_offset, 3);
}

#[test]
fn unbinding_default_editor_keys_does_not_revive_textarea_defaults() {
    let km = Keymap::resolve(
        &KeymapSpec::default()
            .with("editor", "move_left", &[])
            .with("editor", "move_line_start", &["home"])
            .with("editor", "kill_line_end", &[]),
    )
    .expect("keymap");
    let mut r = rig_with(km);
    r.t.paste("hello");
    r.t.pump_for(crate::common::ms(20));
    // unbound `left` and `ctrl+a` do not move the caret
    r.keys("left ctrl+a");
    assert_eq!(r.c.text.selection().extent_offset, 5);
    // `home` still moves to BOL; unbound `ctrl+k` does not kill to EOL
    r.keys("home ctrl+k");
    assert_eq!(r.c.text.selection().extent_offset, 0);
    assert_eq!(r.says(), "hello");
}

#[test]
fn ctrl_a_and_ctrl_e_cross_line_edges_while_home_and_end_stay_on_line() {
    let mut r = rig();
    r.t.paste("abc\ndef");
    r.t.pump_for(crate::common::ms(20));
    // Home stays on line 2 even when pressed twice
    r.keys("home home");
    assert_eq!(r.c.text.selection().extent_offset, 4);
    // Ctrl+A at BOL of line 2 crosses to BOL of line 1
    r.keys("ctrl+a");
    assert_eq!(r.c.text.selection().extent_offset, 0);
    // End stays on line 1 even when pressed twice
    r.keys("end end");
    assert_eq!(r.c.text.selection().extent_offset, 3);
    // Ctrl+E at EOL of line 1 crosses to EOL of line 2
    r.keys("ctrl+e");
    assert_eq!(r.c.text.selection().extent_offset, 7);
}

#[test]
fn ctrl_and_alt_word_arrows_jump_over_atoms_via_atom_stops() {
    let mut r = rig();
    r.t.type_text("hi ");
    r.t.paste(&big());
    r.t.type_text(" end");
    r.t.pump_for(crate::common::ms(20));
    let text = r.says();
    let atom_start = text.find('[').expect("atom start");
    let atom_end = text.find(']').expect("atom end") + 1;
    // ctrl+left steps past "end", then jumps across the whole atom to atom_start
    r.keys("ctrl+left");
    assert_eq!(r.c.text.selection().extent_offset, atom_end + 1);
    r.keys("alt+left");
    assert_eq!(r.c.text.selection().extent_offset, atom_start);
    // ctrl+right jumps across the whole atom to atom_end
    r.keys("ctrl+right");
    assert_eq!(r.c.text.selection().extent_offset, atom_end);
}
