//! Key routing of the Session design v2 (§4) on the pin, rtwk widgets only: which of a focused
//! composer (`TextArea`), the application's editing keys (`EditingKeys`) and the session's
//! `Shortcuts`/`Actions` gets a key; a disabled `CallbackAction`; the hints `active_keys` lists;
//! chords, their timeout, Esc and interrupt; a rebound key; a menu that hands the key it does not
//! take to the composer beside it (not its ancestor). Each test names the claim it proves (P-Kn).

use std::rc::Rc;
use std::time::Duration;

use rtwk::app::{AppView, ViewCx};
use rtwk::editing::{EditingKeys, TextArea, TextEditingController};
use rtwk::focus::{
    Actions, AnyIntent, CallbackAction, Focus, FocusManagerKeys, FocusNode, Intent, KeyBindings,
    KeyEventResult, Shortcuts, UnmatchedKeys,
};
use rtwk::foundation::ValueNotifier;
use rtwk::input::{KeyCode, Mods};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, column};
use rtwk_test::{Options, Tester};

#[derive(Debug, Clone, PartialEq)]
struct OpenFind;
impl Intent for OpenFind {}
#[derive(Debug, Clone, PartialEq)]
struct CloseFind;
impl Intent for CloseFind {}
#[derive(Debug, Clone, PartialEq)]
struct Interrupt;
impl Intent for Interrupt {}
#[derive(Debug, Clone, PartialEq)]
struct Backtrack;
impl Intent for Backtrack {}
#[derive(Debug, Clone, PartialEq)]
struct Help;
impl Intent for Help {}

/// The model of the proof: what the actions did, the facts the policy reads (`running`), the
/// keymap (rebindable), and the UI state the controllers hold (the composer's text, the nodes,
/// the help overlay) — owned here because the test is the app; in the port it is SessionUi's.
struct Session {
    log: Vec<&'static str>,
    running: bool,
    finding: bool,
    find_key: &'static str,
    chord_unmatched: UnmatchedKeys,
    composer: TextEditingController,
    composer_node: FocusNode,
    find_node: FocusNode,
    help: Rc<ValueNotifier<bool>>,
}

impl Session {
    fn new() -> Session {
        Session {
            log: Vec::new(),
            running: false,
            finding: false,
            find_key: "ctrl+f",
            chord_unmatched: UnmatchedKeys::Drop,
            composer: TextEditingController::default(),
            composer_node: FocusNode::new(),
            find_node: FocusNode::new(),
            help: Rc::new(ValueNotifier::new(false)),
        }
    }
}

/// `?` on an empty composer opens the help: the application's key, asked before the field.
fn help_on_empty(help: Rc<ValueNotifier<bool>>) -> impl Fn(&TextEditingController, &rtwk::focus::KeyPress, rtwk::editing::KeyCx) -> bool {
    move |c, key, _| {
        if key.ch == Some('?') && key.mods == Mods::NONE && c.text().is_empty() {
            help.set_value(true);
            return true;
        }
        false
    }
}

fn view(s: &Session, cx: &mut ViewCx<'_, '_, Session>) -> AnyWidget {
    let help = s.help.clone();
    let help_line = rtwk::foundation::ValueListenableBuilder::new(help.clone(), |_, open: &bool, _| {
        Text::new(if *open { "help: open" } else { "help: closed" }).into()
    });
    let composer = EditingKeys::new(
        help_on_empty(help),
        TextArea::new()
            .controller(s.composer.clone())
            .focus_node(s.composer_node.clone())
            .autofocus(true),
    );
    // the find mode: a node of its own with its own layer, Esc first
    let find = Shortcuts::new(
        [("esc", AnyIntent::new(CloseFind))],
        Focus::new(Text::new(if s.finding { "find: on" } else { "find: off" }))
            .focus_node(s.find_node.clone())
            .can_request_focus(true),
    )
    .hints([("esc", "close find")]);
    let body = column![find, help_line, composer];
    let session = Shortcuts::new(
        [
            (s.find_key, AnyIntent::new(OpenFind)),
            ("esc", AnyIntent::new(Interrupt)),
            ("ctrl+x b", AnyIntent::new(Backtrack)),
            ("?", AnyIntent::new(Help)),
        ],
        body,
    )
    .hints([(s.find_key, "find"), ("esc", "interrupt"), ("ctrl+x b", "backtrack")])
    .unmatched(s.chord_unmatched);
    let actions = Actions::new(session)
        .action(CallbackAction::new(cx.on_with(|s: &mut Session, _: OpenFind, _| {
            s.log.push("find");
            s.finding = true;
            s.find_node.request_focus();
        })))
        .action(CallbackAction::new(cx.on_with(|s: &mut Session, _: CloseFind, _| {
            s.log.push("close find");
            s.finding = false;
            s.composer_node.request_focus();
        })))
        // the policy is a value of the build, read from the model: no cell written for a handler
        .action(
            CallbackAction::new(cx.on_with(|s: &mut Session, _: Interrupt, _| s.log.push("interrupt")))
                .enabled(s.running),
        )
        .action(CallbackAction::new(cx.on_with(|s: &mut Session, _: Backtrack, _| s.log.push("backtrack"))))
        .action(CallbackAction::new(cx.on_with(|s: &mut Session, _: Help, _| s.log.push("help intent"))));
    // above the session: what a key no enabled action takes reaches (the app's Esc: leave)
    KeyBindings::new([("esc", cx.on(|s: &mut Session, _| s.log.push("esc reached the app")))], actions)
        .hints([("esc", "leave")])
        .into()
}

fn start(s: Session) -> Tester {
    let mut t = Tester::with(Options::new().size(40, 8));
    t.pump_app(AppView::new(s, view));
    t.pump();
    t
}

fn log(t: &Tester) -> Vec<&'static str> {
    t.read_app(|s: &Session| s.log.clone())
}

fn text(t: &Tester) -> String {
    t.read_app(|s: &Session| s.composer.text().to_string())
}

/// The screen has a row that is `line` (the column centres its rows).
fn shows(t: &Tester, line: &str) {
    assert!(t.lines().iter().any(|l| l.trim() == line), "no row {line:?}: {:?}", t.lines());
}

fn hints(t: &Tester) -> Vec<String> {
    t.tree().expect("running").active_keys().iter().map(|k| k.to_string()).collect()
}

/// P-K1: the focused field keeps the keys that type; the session's Shortcuts get the keys the
/// field leaves (Ctrl+F), so the order "field, then session" is the focus path, not a dispatcher.
#[test]
fn p_k1_the_field_keeps_text_keys_the_session_gets_the_keys_it_leaves() {
    let mut t = start(Session::new());
    t.type_text("a?");
    t.pump();
    assert_eq!(text(&t), "a?", "the field typed both");
    assert!(log(&t).is_empty(), "`?` bound in the session does not reach it: {:?}", log(&t));
    t.press("ctrl+f");
    t.pump();
    assert_eq!(log(&t), ["find"]);
    assert!(t.read_app(|s: &Session| s.find_node.has_primary_focus()), "the find mode has the focus");
    // pressed again from the find node: it goes up to the same layer, once more
    t.press("ctrl+f");
    t.pump();
    assert_eq!(log(&t), ["find", "find"]);
    t.finish();
}

/// P-K2: `EditingKeys` asks the application before the field: `?` on an empty composer opens
/// the help (and types nothing); on a composer with text the field types it.
#[test]
fn p_k2_editing_keys_take_question_mark_on_an_empty_composer_only() {
    let mut t = start(Session::new());
    t.type_text("?");
    t.pump();
    shows(&t, "help: open");
    assert_eq!(text(&t), "");
    t.read_app(|s: &Session| s.help.set_value(false));
    t.pump();
    t.type_text("x?");
    t.pump();
    shows(&t, "help: closed");
    assert_eq!(text(&t), "x?");
    t.finish();
}

/// P-K3: a disabled `CallbackAction` does not take its key: Esc passes on to the layer above
/// (the app's Esc); enabled from the model (`running`) in the next build, Esc interrupts.
/// `active_keys` follows: the hint of Esc is the one of the layer that takes it now.
#[test]
fn p_k3_a_disabled_action_passes_its_key_on_and_the_hints_follow() {
    let mut t = start(Session::new());
    t.press("esc");
    t.pump_for(Duration::from_millis(100));
    assert_eq!(log(&t), ["esc reached the app"]);
    let idle = hints(&t);
    assert!(idle.iter().any(|h| h == "escape leave"), "{idle:?}");
    assert!(!idle.iter().any(|h| h == "escape interrupt"), "{idle:?}");
    assert!(idle.iter().any(|h| h == "ctrl+f find"), "{idle:?}");
    t.update_app(|s: &mut Session, _| s.running = true);
    t.pump();
    t.press("esc");
    t.pump_for(Duration::from_millis(100));
    assert_eq!(log(&t), ["esc reached the app", "interrupt"]);
    let busy = hints(&t);
    assert!(busy.iter().any(|h| h == "escape interrupt"), "{busy:?}");
    assert!(!busy.iter().any(|h| h == "escape leave"), "{busy:?}");
    t.finish();
}

/// P-K4: Esc goes to the focused mode first: in find, Esc closes find and does not interrupt
/// the running turn; back in the composer, Esc interrupts. The hints list the mode's Esc.
#[test]
fn p_k4_esc_closes_the_focused_mode_before_it_interrupts() {
    let mut s = Session::new();
    s.running = true;
    let mut t = start(s);
    t.press("ctrl+f");
    t.pump();
    let in_find = hints(&t);
    assert_eq!(in_find.first().map(String::as_str), Some("escape close find"), "{in_find:?}");
    t.press("esc");
    t.pump_for(Duration::from_millis(100));
    assert_eq!(log(&t), ["find", "close find"]);
    assert!(t.read_app(|s: &Session| s.composer_node.has_primary_focus()));
    t.press("esc");
    t.pump_for(Duration::from_millis(100));
    assert_eq!(log(&t), ["find", "close find", "interrupt"]);
    t.finish();
}

/// P-K5: a chord (`ctrl+x b`) of the session layer waits for its second key over the focused
/// field; a second key that does not go on is dropped (Emacs) or, with `UnmatchedKeys::Replay`
/// (Vim), pressed anew so the field types it.
#[test]
fn p_k5_a_chord_waits_for_its_second_key_drop_or_replay() {
    let mut t = start(Session::new());
    t.press("ctrl+x b");
    t.pump();
    assert_eq!(log(&t), ["backtrack"]);
    assert_eq!(text(&t), "");
    t.press("ctrl+x z");
    t.pump();
    assert_eq!(text(&t), "", "Drop: the key that does not go on is dropped");
    t.finish();

    let mut s = Session::new();
    s.chord_unmatched = UnmatchedKeys::Replay;
    let mut t = start(s);
    t.press("ctrl+x z");
    t.pump();
    assert_eq!(text(&t), "z", "Replay: the field gets the key anew");
    assert!(log(&t).is_empty());
    t.finish();
}

/// P-K6: the first key of a chord is let go after the sequence timeout (1 s): the next key
/// reaches the field as typed.
#[test]
fn p_k6_a_chord_times_out() {
    let mut t = start(Session::new());
    t.press("ctrl+x");
    t.pump_for(Duration::from_millis(1500));
    t.type_text("b");
    t.pump();
    assert!(log(&t).is_empty(), "{:?}", log(&t));
    assert_eq!(text(&t), "b");
    t.finish();
}

/// P-K7: a rebound command is the Shortcuts built from the keymap in the next build: the new
/// key works, the old does nothing, the hint names the new one.
#[test]
fn p_k7_a_rebound_key_works_the_old_one_does_not() {
    let mut t = start(Session::new());
    t.update_app(|s: &mut Session, _| s.find_key = "ctrl+g");
    t.pump();
    t.press("ctrl+f");
    t.pump();
    assert!(log(&t).is_empty(), "{:?}", log(&t));
    t.press("ctrl+g");
    t.pump();
    assert_eq!(log(&t), ["find"]);
    assert!(hints(&t).iter().any(|h| h == "ctrl+g find"), "{:?}", hints(&t));
    t.finish();
}

// ------------------------------------------------- a menu beside the composer --

/// The menu of the two proofs below: open, its cursor, what was chosen.
struct Menu {
    composer: TextEditingController,
    composer_node: FocusNode,
    menu_node: FocusNode,
    open: Rc<ValueNotifier<bool>>,
    chosen: Rc<ValueNotifier<usize>>,
    as_focus: bool,
}

fn menu_view(m: &Menu, _cx: &mut ViewCx<'_, '_, Menu>) -> AnyWidget {
    let open = m.open.clone();
    let line = rtwk::foundation::ValueListenableBuilder::new(open.clone(), |_, o: &bool, _| {
        Text::new(if *o { "menu: open" } else { "menu: closed" }).into()
    });
    let field = TextArea::new()
        .controller(m.composer.clone())
        .focus_node(m.composer_node.clone())
        .autofocus(true);
    if m.as_focus {
        // the Flutter reflex: the menu takes the focus; a key it does not take closes it and
        // is ignored — and goes UP from the menu's node, where the composer is not
        let (o, chosen, back) = (open.clone(), m.chosen.clone(), m.composer_node.clone());
        let menu = Focus::new(line).focus_node(m.menu_node.clone()).can_request_focus(true).on_key_event(
            move |_, k| match k.code {
                KeyCode::Down => {
                    chosen.update(|c| *c += 1);
                    KeyEventResult::Handled
                }
                _ => {
                    o.set_value(false);
                    back.request_focus();
                    KeyEventResult::Ignored
                }
            },
        );
        return column![menu, field].into();
    }
    // the rtwk way for a menu of the composer: its keys asked before the field's while it is
    // open (as `Autocomplete`'s suggestions are); a key it does not take closes it and the
    // field handles that same key
    let (o, chosen) = (open.clone(), m.chosen.clone());
    let field = EditingKeys::new(
        move |_, k, _| {
            if !o.value() {
                return false;
            }
            match k.code {
                KeyCode::Down => {
                    chosen.update(|c| *c += 1);
                    true
                }
                KeyCode::Escape => {
                    o.set_value(false);
                    true
                }
                _ => {
                    o.set_value(false);
                    false
                }
            }
        },
        field,
    );
    column![line, field].into()
}

fn menu(as_focus: bool) -> Tester {
    let m = Menu {
        composer: TextEditingController::default(),
        composer_node: FocusNode::new(),
        menu_node: FocusNode::new(),
        open: Rc::new(ValueNotifier::new(false)),
        chosen: Rc::new(ValueNotifier::new(0)),
        as_focus,
    };
    let mut t = Tester::with(Options::new().size(40, 6));
    t.pump_app(AppView::new(m, menu_view));
    t.pump();
    t.read_app(|m: &Menu| {
        m.open.set_value(true);
        if m.as_focus {
            m.menu_node.request_focus();
        }
    });
    t.pump();
    shows(&t, "menu: open");
    t
}

/// P-K8 (the review's point): a menu that holds the focus and closes on a key it does not take
/// loses that key — `Ignored` goes up the menu's ancestors; the composer beside it is not one.
#[test]
fn p_k8_a_focused_menu_that_closes_loses_the_key_for_the_composer_beside_it() {
    let mut t = menu(true);
    t.press("down");
    t.type_text("x");
    t.pump();
    shows(&t, "menu: closed");
    assert_eq!(t.read_app(|m: &Menu| m.chosen.value()), 1);
    assert_eq!(t.read_app(|m: &Menu| m.composer.text().to_string()), "", "the x was lost");
    assert!(t.read_app(|m: &Menu| m.composer_node.has_primary_focus()));
    t.finish();
}

/// P-K9: the same menu as `EditingKeys` over the composer: Down moves its cursor, a key it does
/// not take closes it and the composer types that key; with the menu closed the field has
/// every key again (no state kept for it).
#[test]
fn p_k9_a_menu_as_editing_keys_hands_the_key_it_does_not_take_to_the_composer() {
    let mut t = menu(false);
    t.press("down");
    t.type_text("x");
    t.pump();
    shows(&t, "menu: closed");
    assert_eq!(t.read_app(|m: &Menu| m.chosen.value()), 1);
    assert_eq!(t.read_app(|m: &Menu| m.composer.text().to_string()), "x", "the composer typed the x");
    t.type_text("y");
    t.pump();
    assert_eq!(t.read_app(|m: &Menu| m.composer.text().to_string()), "xy");
    t.finish();
}
