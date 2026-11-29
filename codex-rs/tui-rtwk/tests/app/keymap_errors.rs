//! The words of a refused `tui.keymap`: core's `KeymapError` is typed and holds no text
//! (ADR-010); the view's table (`keymap::strings`) says the oracle's message of each cause,
//! byte for byte (`keymap.rs`, `keymap/chords.rs`, `keymap/leader.rs`).

#![allow(clippy::expect_used)]

use codex_tui_core::keymap::actions::{
    GLOBAL_CHANGE_HOST, GLOBAL_OPEN_AGENTS, GLOBAL_OPEN_TRANSCRIPT, LIST_ACCEPT, LIST_MOVE_DOWN,
    LIST_MOVE_UP, PAGER_FIND,
};
use codex_tui_core::keymap::{ActionId, Context, Keymap, KeymapError, KeymapSpec, Shape};
use codex_tui_rtwk::keymap::strings::for_lang;
use codex_tui_rtwk::l10n::Lang;

const DOCS: &str = "See the Codex keymap documentation for supported actions and examples.";

fn words(error: &KeymapError) -> String {
    for_lang(Lang::En).error(error)
}

fn text(chord: &str) -> String {
    chord.to_owned()
}

#[test]
fn every_cause_has_the_oracles_message() {
    let agents_search = ActionId::new(Context::Agents, "search");
    let editor_word = ActionId::new(Context::Editor, "move_word_left");
    let open_agents = "tui.keymap.global.open_agents";
    let cases: Vec<(KeymapError, String)> = vec![
        (
            KeymapError::Invalid {
                id: LIST_ACCEPT,
                given: "bogus".to_owned(),
                shape: Shape::Single,
            },
            format!(
                "Invalid `tui.keymap.list.accept` = `bogus`. Use values like `ctrl-a`, \
`shift-enter`, or `page-down`. {DOCS}"
            ),
        ),
        (
            KeymapError::Invalid {
                id: LIST_ACCEPT,
                given: "a b c".to_owned(),
                shape: Shape::Chord,
            },
            "Invalid `tui.keymap.list.accept` = `a b c`. Use a single key such as `ctrl-a` or a \
two-stroke chord such as `ctrl-x ctrl-t`."
                .to_owned(),
        ),
        (
            KeymapError::Invalid {
                id: LIST_ACCEPT,
                given: "leader a b".to_owned(),
                shape: Shape::Leader,
            },
            "Invalid `tui.keymap.list.accept` = `leader a b`. Use `leader` followed by one key, \
such as `leader c`."
                .to_owned(),
        ),
        (
            KeymapError::LeaderNotSingle,
            "Invalid `tui.keymap.global.leader`: use a single prefix key.".to_owned(),
        ),
        (
            KeymapError::LeaderInvalid {
                given: "bogus".to_owned(),
            },
            format!(
                "Invalid `tui.keymap.global.leader` = `bogus`. Use values like `ctrl-a`, \
`shift-enter`, or `page-down`. {DOCS}"
            ),
        ),
        (
            KeymapError::LeaderPlainText {
                label: "x".to_owned(),
            },
            "Invalid `tui.keymap.global.leader` = `x`: use ctrl, alt, super, or a non-character \
key so ordinary text input is not intercepted. Ctrl-alt characters may be AltGr input on Windows."
                .to_owned(),
        ),
        (
            KeymapError::LeaderCtrlZ {
                label: "ctrl-z".to_owned(),
            },
            "Invalid `tui.keymap.global.leader` = `ctrl-z`: ctrl-z is reserved for suspending the \
terminal on Unix."
                .to_owned(),
        ),
        (
            KeymapError::LeaderReserved {
                label: "ctrl-c".to_owned(),
                reserved: "fixed.interrupt_or_quit",
            },
            "Invalid `tui.keymap.global.leader` = `ctrl-c`: this key is reserved by \
`fixed.interrupt_or_quit`."
                .to_owned(),
        ),
        (
            KeymapError::TooManyLeaderChords { max: 1024 },
            "Too many leader shortcut combinations (maximum 1024). Reduce \
`tui.keymap.global.leader` alternatives or `leader ...` bindings."
                .to_owned(),
        ),
        (
            KeymapError::PrintableReserved(GLOBAL_CHANGE_HOST),
            "tui.keymap.global.change_host: printable keys are reserved for text input".to_owned(),
        ),
        (
            KeymapError::CtrlZReserved(GLOBAL_OPEN_AGENTS),
            format!("{open_agents}: ctrl-z is reserved for suspend"),
        ),
        (
            KeymapError::OpenAgentsAltGr,
            format!("{open_agents}: AltGr characters are reserved for text input"),
        ),
        (
            KeymapError::AgentsEditing { name: "search" },
            "tui.keymap.agents.search: AltGr and backspace are reserved for editing".to_owned(),
        ),
        (
            KeymapError::AgentsCtrlZ { name: "search" },
            "tui.keymap.agents.search: ctrl-z is reserved for suspend".to_owned(),
        ),
        (
            KeymapError::ReservedKey {
                scope: "main",
                bare: false,
                id: ActionId::new(Context::Composer, "submit"),
                reserved: "fixed.interrupt_or_quit",
            },
            format!(
                "Ambiguous `tui.keymap.main` bindings: `composer.submit` uses a key reserved by \
`fixed.interrupt_or_quit`. Set a different key in `~/.codex/config.toml` and retry. {DOCS}"
            ),
        ),
        (
            KeymapError::ReservedKey {
                scope: "pager",
                bare: true,
                id: PAGER_FIND,
                reserved: "fixed.backtrack",
            },
            format!(
                "Ambiguous `tui.keymap.pager` bindings: `find` uses a key reserved by \
`fixed.backtrack`. Set a different key in `~/.codex/config.toml` and retry. {DOCS}"
            ),
        ),
        (
            KeymapError::Ambiguous {
                scope: "list",
                bare: true,
                shadows: false,
                first: LIST_MOVE_UP,
                second: LIST_MOVE_DOWN,
            },
            format!(
                "Ambiguous `tui.keymap.list` bindings: `move_up` and `move_down` use the same \
key. Set unique keys in `~/.codex/config.toml` and retry. {DOCS}"
            ),
        ),
        (
            KeymapError::Ambiguous {
                scope: "main",
                bare: false,
                shadows: true,
                first: GLOBAL_OPEN_TRANSCRIPT,
                second: editor_word,
            },
            format!(
                "Ambiguous `tui.keymap.main` bindings: `open_transcript` shadows \
`editor.move_word_left` with the same key. Set unique keys in `~/.codex/config.toml` and retry. \
{DOCS}"
            ),
        ),
        (
            KeymapError::ChordAltGr {
                id: GLOBAL_OPEN_AGENTS,
                text: text("ctrl-alt-a b"),
            },
            format!(
                "Invalid `{open_agents}` = `ctrl-alt-a b`: a ctrl-alt character prefix may be \
AltGr text input on Windows. Choose a different chord and retry."
            ),
        ),
        (
            KeymapError::ChordPlainPrefix {
                id: GLOBAL_OPEN_AGENTS,
                text: text("a b"),
            },
            format!(
                "Invalid `{open_agents}` = `a b`: a chord prefix outside Vim or the command \
center must use ctrl, alt, super, or a non-character key so ordinary text input is not \
intercepted."
            ),
        ),
        (
            KeymapError::ChordEsc {
                id: GLOBAL_OPEN_AGENTS,
                text: text("f10 esc"),
            },
            format!(
                "Ambiguous `{open_agents}` = `f10 esc`: plain `esc` is reserved for cancelling a \
pending chord."
            ),
        ),
        (
            KeymapError::ChordBackspace {
                id: agents_search,
                text: text("backspace x"),
            },
            "Invalid `tui.keymap.agents.search` = `backspace x`: `backspace` is reserved for \
editing task input."
                .to_owned(),
        ),
        (
            KeymapError::ChordCtrlZ {
                id: GLOBAL_OPEN_AGENTS,
                text: text("ctrl-z x"),
            },
            format!(
                "Ambiguous `{open_agents}` = `ctrl-z x`: `ctrl-z` is reserved for suspending the \
terminal on Unix. Choose a different chord and retry."
            ),
        ),
        (
            KeymapError::ChordReserved {
                id: GLOBAL_OPEN_AGENTS,
                text: text("ctrl-c x"),
                reserved: "fixed.interrupt_or_quit",
            },
            format!(
                "Ambiguous `{open_agents}` = `ctrl-c x`: the chord uses the key reserved by \
`fixed.interrupt_or_quit`. Choose a different chord and retry."
            ),
        ),
        (
            KeymapError::ChordLeaderRepeat {
                id: GLOBAL_OPEN_AGENTS,
                text: text("f10 f10"),
            },
            format!(
                "Ambiguous `{open_agents}` = `f10 f10`: repeating the leader is reserved for \
cancellation."
            ),
        ),
        (
            KeymapError::ChordShadows {
                id: ActionId::new(Context::Composer, "queue"),
                text: text("ctrl-t enter"),
                shadowed: GLOBAL_OPEN_TRANSCRIPT,
            },
            "Ambiguous `tui.keymap.composer.queue` = `ctrl-t enter`: its prefix shadows \
`tui.keymap.global.open_transcript`. Unbind or remap the existing shortcut before using it as a \
chord prefix."
                .to_owned(),
        ),
        (
            KeymapError::ChordTaken {
                id: GLOBAL_OPEN_TRANSCRIPT,
                text: text("f10 b"),
                previous: GLOBAL_OPEN_AGENTS,
            },
            "Ambiguous `tui.keymap.global.open_transcript` = `f10 b`: the same chord is already \
assigned to `tui.keymap.global.open_agents`. Choose a unique chord and retry."
                .to_owned(),
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(words(&error), expected, "{error:?}");
    }
}

#[test]
fn a_refused_config_is_worded_from_what_the_resolver_found() {
    let refused = |spec: KeymapSpec| {
        let error = Keymap::resolve(&spec).expect_err("the spec is refused");
        words(&error)
    };
    assert_eq!(
        refused(KeymapSpec::default().with("list", "accept", &["bogus"])),
        format!(
            "Invalid `tui.keymap.list.accept` = `bogus`. Use values like `ctrl-a`, \
`shift-enter`, or `page-down`. {DOCS}"
        )
    );
    assert_eq!(
        refused(KeymapSpec::default().with("list", "move_up", &["down"])),
        format!(
            "Ambiguous `tui.keymap.list` bindings: `move_up` and `move_down` use the same key. \
Set unique keys in `~/.codex/config.toml` and retry. {DOCS}"
        )
    );
    let message = refused(KeymapSpec::default().with("editor", "move_word_left", &["ctrl-t"]));
    assert!(
        message.contains("`open_transcript` shadows `editor.move_word_left`"),
        "{message}"
    );
    let message = refused(KeymapSpec::default().with("composer", "submit", &["ctrl-c"]));
    assert!(
        message.contains("`composer.submit` uses a key reserved by `fixed.interrupt_or_quit`"),
        "{message}"
    );
    assert_eq!(
        refused(KeymapSpec::default().with("global", "change_host", &["x"])),
        "tui.keymap.global.change_host: printable keys are reserved for text input"
    );
}
