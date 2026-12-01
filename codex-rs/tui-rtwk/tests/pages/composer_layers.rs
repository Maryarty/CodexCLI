// test root: pages
//! The order of the `composer` key layers over the real `Keys` stack: every layer takes its own
//! keys first, `DraftKeys` raises the page's keys the field would eat or type (`?`, `←`), and what
//! the field does not take goes up as a key does in Flutter, to the page's `Shortcuts` and
//! `Actions` (Ctrl+D at the end of the text): the rig has the page's here, as `session_page` and
//! `action_table` do.
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;

use rtwk::focus::Action;
use rtwk::focus::ActionCx;
use rtwk::focus::Actions;
use rtwk::focus::AnyIntent;
use rtwk::focus::Intent;
use rtwk::focus::Shortcuts;
use rtwk::provider::Provider;
use rtwk_test::Options;
use rtwk_test::Tester;

use codex_tui_core::keymap::Keymap;
use codex_tui_rtwk::l10n::Lang;
use codex_tui_rtwk::pages::session::composer::ComposerControllers;
use codex_tui_rtwk::pages::session::composer::box_::Field;
use codex_tui_rtwk::pages::session::composer::box_::Keys;
use codex_tui_rtwk::pages::session::composer::box_::Layers;
use codex_tui_rtwk::pages::session::composer::edit_keys::Gate;
use codex_tui_rtwk::pages::session::intents::AgentsIntent;
use codex_tui_rtwk::pages::session::intents::QuitIntent;
use codex_tui_rtwk::pages::session::intents::Scroll;
use codex_tui_rtwk::pages::session::intents::ScrollIntent;
use codex_tui_rtwk::pages::session::intents::ShortcutsIntent;

/// What the page's `Actions` do with an intent here: it is told.
struct Told(Rc<RefCell<Vec<AnyIntent>>>);

impl<T: Intent + Clone + PartialEq> Action<T> for Told {
    fn invoke(&self, intent: &T, _cx: &mut ActionCx<'_>) {
        self.0.borrow_mut().push(AnyIntent::new(intent.clone()));
    }
}

struct Rig {
    t: Tester,
    c: ComposerControllers,
    told: Rc<RefCell<Vec<AnyIntent>>>,
}

fn rig() -> Rig {
    let c = ComposerControllers::new(Lang::En);
    let told: Rc<RefCell<Vec<AnyIntent>>> = Rc::default();
    let keys = Keys {
        c: c.clone(),
        thread: None,
        submit: None,
        gate: Some(Gate::default()),
        field: Field::default(),
        layers: Layers::CHAT,
        owner: None,
        under: None,
        restricted: None,
    };
    // the page's keys, over the composer: what `chat_keys::fixed_keys` binds, and the `Actions`
    // that receive both `Shortcuts` intents and `KeyCx::invoke` intents from `DraftKeys`
    let page = Shortcuts::new(
        [("ctrl+d", AnyIntent::new(QuitIntent))],
        Actions::new(rtwk::AnyWidget::from(keys))
            .action::<QuitIntent, _>(Told(told.clone()))
            .action::<ScrollIntent, _>(Told(told.clone()))
            .action::<AgentsIntent, _>(Told(told.clone()))
            .action::<ShortcutsIntent, _>(Told(told.clone())),
    );
    let mut t = Tester::with(Options::new().size(60, 6));
    t.pump_widget(
        Provider::value_shared(Rc::new(Keymap::defaults())).child(rtwk::AnyWidget::from(page)),
    );
    Rig { t, c, told }
}

impl Rig {
    fn keys(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.t.press(key);
        }
        self.t.pump_for(crate::common::ms(20));
    }
    fn told<T: rtwk::focus::Intent>(&self) -> usize {
        self.told
            .borrow()
            .iter()
            .filter(|intent| intent.downcast_ref::<T>().is_some())
            .count()
    }
}

#[test]
fn ctrl_d_quits_an_empty_draft_and_deletes_forward_in_a_draft() {
    let mut r = rig();
    r.keys("ctrl+d");
    assert_eq!(r.told::<QuitIntent>(), 1);
    r.t.type_text("ab");
    r.keys("home ctrl+d");
    assert_eq!(&*r.c.text.text(), "b");
    assert_eq!(r.told::<QuitIntent>(), 1, "a draft is not quit with");
}

#[test]
fn page_up_scrolls_the_transcript_from_a_draft() {
    let mut r = rig();
    r.t.type_text("ab");
    r.keys("pageup");
    let told = r.told.borrow();
    let scrolled = told
        .iter()
        .filter_map(|intent| intent.downcast_ref::<ScrollIntent>())
        .collect::<Vec<_>>();
    assert_eq!(scrolled, [&ScrollIntent(Scroll::Page(-1))]);
}

#[test]
fn left_on_an_empty_draft_opens_the_agents_and_moves_the_caret_in_a_draft() {
    let mut r = rig();
    r.keys("left");
    assert_eq!(r.told::<AgentsIntent>(), 1);
    r.t.type_text("ab");
    r.keys("left");
    assert_eq!(r.told::<AgentsIntent>(), 1);
}

#[test]
fn a_question_mark_opens_the_shortcuts_from_an_empty_draft_and_is_typed_in_a_draft() {
    let mut r = rig();
    r.t.type_text("?");
    r.t.pump_for(crate::common::ms(40));
    assert_eq!(r.told::<ShortcutsIntent>(), 1);
    assert_eq!(&*r.c.text.text(), "");
    r.t.type_text("a?");
    r.t.pump_for(crate::common::ms(40));
    assert_eq!(r.told::<ShortcutsIntent>(), 1);
    assert_eq!(&*r.c.text.text(), "a?");
}
