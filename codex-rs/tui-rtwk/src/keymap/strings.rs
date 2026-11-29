//! The words of a refused keymap (ADR-010; oracle `keymap.rs`, `keymap/chords.rs`,
//! `keymap/leader.rs`): core's `KeymapError` is typed (the action, the key, the action that
//! holds it, the reserved set) and holds no text; this table makes the oracle's message of it,
//! byte for byte. A table per locale read through `of(cx)`, or `for_lang` where no tree is
//! at hand (the host's startup warning). Nothing else in this directory words an error.

use rtwk::l10n::{Arg, DependCx, Msg, NumSyms, msg};

use codex_tui_core::keymap::{ActionId, Context, KeymapError, Shape};

use crate::l10n::{Lang, Tables, lang};

/// The strings of the keymap's errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strings {
    /// The sentence that ends the errors that point at the documentation.
    docs: &'static str,
    invalid_leader: Msg<2>,
    invalid_chord: Msg<2>,
    invalid_single: Msg<3>,
    leader_not_single: &'static str,
    leader_invalid: Msg<2>,
    leader_plain_text: Msg<1>,
    leader_ctrl_z: Msg<1>,
    leader_reserved: Msg<2>,
    too_many_leader_chords: Msg<1>,
    printable_reserved: Msg<1>,
    ctrl_z_reserved: Msg<1>,
    open_agents_altgr: &'static str,
    agents_editing: Msg<1>,
    agents_ctrl_z: Msg<1>,
    reserved_key: Msg<4>,
    ambiguous_shadows: Msg<4>,
    ambiguous_same: Msg<4>,
    chord_alt_gr: Msg<2>,
    chord_plain_prefix: Msg<2>,
    chord_esc: Msg<2>,
    chord_backspace: Msg<2>,
    chord_ctrl_z: Msg<2>,
    chord_reserved: Msg<3>,
    chord_leader_repeat: Msg<2>,
    chord_shadows: Msg<3>,
    chord_taken: Msg<3>,
    num: NumSyms,
}

const EN: Strings = Strings {
    docs: "See the Codex keymap documentation for supported actions and examples.",
    invalid_leader: msg!(
        "Invalid `{0}` = `{1}`. Use `leader` followed by one key, such as `leader c`."
    ),
    invalid_chord: msg!(
        "Invalid `{0}` = `{1}`. Use a single key such as `ctrl-a` or a two-stroke chord such as \
`ctrl-x ctrl-t`."
    ),
    invalid_single: msg!(
        "Invalid `{0}` = `{1}`. Use values like `ctrl-a`, `shift-enter`, or `page-down`. {2}"
    ),
    leader_not_single: "Invalid `tui.keymap.global.leader`: use a single prefix key.",
    leader_invalid: msg!(
        "Invalid `tui.keymap.global.leader` = `{0}`. Use values like `ctrl-a`, `shift-enter`, \
or `page-down`. {1}"
    ),
    leader_plain_text: msg!(
        "Invalid `tui.keymap.global.leader` = `{0}`: use ctrl, alt, super, or a non-character \
key so ordinary text input is not intercepted. Ctrl-alt characters may be AltGr input on \
Windows."
    ),
    leader_ctrl_z: msg!(
        "Invalid `tui.keymap.global.leader` = `{0}`: ctrl-z is reserved for suspending the \
terminal on Unix."
    ),
    leader_reserved: msg!(
        "Invalid `tui.keymap.global.leader` = `{0}`: this key is reserved by `{1}`."
    ),
    too_many_leader_chords: msg!(
        "Too many leader shortcut combinations (maximum {0}). Reduce `tui.keymap.global.leader` \
alternatives or `leader ...` bindings."
    ),
    printable_reserved: msg!("{0}: printable keys are reserved for text input"),
    ctrl_z_reserved: msg!("{0}: ctrl-z is reserved for suspend"),
    open_agents_altgr: "tui.keymap.global.open_agents: AltGr characters are reserved for text \
input",
    agents_editing: msg!("tui.keymap.agents.{0}: AltGr and backspace are reserved for editing"),
    agents_ctrl_z: msg!("tui.keymap.agents.{0}: ctrl-z is reserved for suspend"),
    reserved_key: msg!(
        "Ambiguous `tui.keymap.{0}` bindings: `{1}` uses a key reserved by `{2}`. Set a \
different key in `~/.codex/config.toml` and retry. {3}"
    ),
    ambiguous_shadows: msg!(
        "Ambiguous `tui.keymap.{0}` bindings: `{1}` shadows `{2}` with the same key. Set unique \
keys in `~/.codex/config.toml` and retry. {3}"
    ),
    ambiguous_same: msg!(
        "Ambiguous `tui.keymap.{0}` bindings: `{1}` and `{2}` use the same key. Set unique keys \
in `~/.codex/config.toml` and retry. {3}"
    ),
    chord_alt_gr: msg!(
        "Invalid `{0}` = `{1}`: a ctrl-alt character prefix may be AltGr text input on Windows. \
Choose a different chord and retry."
    ),
    chord_plain_prefix: msg!(
        "Invalid `{0}` = `{1}`: a chord prefix outside Vim or the command center must use ctrl, \
alt, super, or a non-character key so ordinary text input is not intercepted."
    ),
    chord_esc: msg!(
        "Ambiguous `{0}` = `{1}`: plain `esc` is reserved for cancelling a pending chord."
    ),
    chord_backspace: msg!("Invalid `{0}` = `{1}`: `backspace` is reserved for editing task input."),
    chord_ctrl_z: msg!(
        "Ambiguous `{0}` = `{1}`: `ctrl-z` is reserved for suspending the terminal on Unix. \
Choose a different chord and retry."
    ),
    chord_reserved: msg!(
        "Ambiguous `{0}` = `{1}`: the chord uses the key reserved by `{2}`. Choose a different \
chord and retry."
    ),
    chord_leader_repeat: msg!(
        "Ambiguous `{0}` = `{1}`: repeating the leader is reserved for cancellation."
    ),
    chord_shadows: msg!(
        "Ambiguous `{0}` = `{1}`: its prefix shadows `{2}`. Unbind or remap the existing \
shortcut before using it as a chord prefix."
    ),
    chord_taken: msg!(
        "Ambiguous `{0}` = `{1}`: the same chord is already assigned to `{2}`. Choose a unique \
chord and retry."
    ),
    num: NumSyms::ENGLISH,
};

static TABLES: Tables<Strings> = Tables::english(&EN);

/// The table of the locale below `cx`.
pub fn of(cx: &mut impl DependCx) -> &'static Strings {
    TABLES.pick(lang(cx))
}

/// The table of `lang`, where no tree is at hand.
pub fn for_lang(lang: Lang) -> &'static Strings {
    TABLES.pick(lang)
}

impl Strings {
    fn put<const N: usize>(&self, message: Msg<N>, args: [&str; N]) -> String {
        rtwk::l10n::Fmt::new(message, args.map(Arg::Text), &self.num).to_string()
    }

    /// The oracle's message of a refused keymap: the config path, what is wrong with it and the
    /// next step.
    pub fn error(&self, error: &KeymapError) -> String {
        let path = |id: &ActionId| id.config_path();
        match error {
            KeymapError::Invalid { id, given, shape } => {
                let path = path(id);
                match shape {
                    Shape::Leader => self.put(self.invalid_leader, [&path, given]),
                    Shape::Chord => self.put(self.invalid_chord, [&path, given]),
                    Shape::Single => self.put(self.invalid_single, [&path, given, self.docs]),
                }
            }
            KeymapError::LeaderNotSingle => self.leader_not_single.to_owned(),
            KeymapError::LeaderInvalid { given } => {
                self.put(self.leader_invalid, [given, self.docs])
            }
            KeymapError::LeaderPlainText { label } => self.put(self.leader_plain_text, [label]),
            KeymapError::LeaderCtrlZ { label } => self.put(self.leader_ctrl_z, [label]),
            KeymapError::LeaderReserved { label, reserved } => {
                self.put(self.leader_reserved, [label, reserved])
            }
            KeymapError::TooManyLeaderChords { max } => rtwk::l10n::Fmt::new(
                self.too_many_leader_chords,
                [Arg::Int(*max as u64)],
                &self.num,
            )
            .to_string(),
            KeymapError::PrintableReserved(id) => self.put(self.printable_reserved, [&path(id)]),
            KeymapError::CtrlZReserved(id) => self.put(self.ctrl_z_reserved, [&path(id)]),
            KeymapError::OpenAgentsAltGr => self.open_agents_altgr.to_owned(),
            KeymapError::AgentsEditing { name } => self.put(self.agents_editing, [name]),
            KeymapError::AgentsCtrlZ { name } => self.put(self.agents_ctrl_z, [name]),
            KeymapError::ReservedKey {
                scope,
                bare,
                id,
                reserved,
            } => self.put(
                self.reserved_key,
                [scope, &action_name(*id, *bare), reserved, self.docs],
            ),
            KeymapError::Ambiguous {
                scope,
                bare,
                shadows,
                first,
                second,
            } => {
                let (first, second) = (action_name(*first, *bare), action_name(*second, *bare));
                let message = if *shadows {
                    self.ambiguous_shadows
                } else {
                    self.ambiguous_same
                };
                self.put(message, [scope, &first, &second, self.docs])
            }
            KeymapError::ChordAltGr { id, text } => self.put(self.chord_alt_gr, [&path(id), text]),
            KeymapError::ChordPlainPrefix { id, text } => {
                self.put(self.chord_plain_prefix, [&path(id), text])
            }
            KeymapError::ChordEsc { id, text } => self.put(self.chord_esc, [&path(id), text]),
            KeymapError::ChordBackspace { id, text } => {
                self.put(self.chord_backspace, [&path(id), text])
            }
            KeymapError::ChordCtrlZ { id, text } => self.put(self.chord_ctrl_z, [&path(id), text]),
            KeymapError::ChordReserved { id, text, reserved } => {
                self.put(self.chord_reserved, [&path(id), text, reserved])
            }
            KeymapError::ChordLeaderRepeat { id, text } => {
                self.put(self.chord_leader_repeat, [&path(id), text])
            }
            KeymapError::ChordShadows { id, text, shadowed } => {
                self.put(self.chord_shadows, [&path(id), text, &path(shadowed)])
            }
            KeymapError::ChordTaken { id, text, previous } => {
                self.put(self.chord_taken, [&path(id), text, &path(previous)])
            }
        }
    }
}

/// How an action is named in an error of its scope: bare (`move_up`), or with its context
/// (`list.move_up`; the global actions are bare either way).
fn action_name(id: ActionId, bare: bool) -> String {
    if bare || id.context == Context::Global {
        id.name.to_owned()
    } else {
        format!("{}.{}", id.context.config_name(), id.name)
    }
}
