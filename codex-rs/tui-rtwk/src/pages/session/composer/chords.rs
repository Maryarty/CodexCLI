//! The editor's chords (`f12 e` as `editor.move_line_end`): Flutter's `Shortcuts` over key
//! sequences, `Actions` for what they do (mod.rs: `EditorChords`).
//!
//! The first key is held by the `Shortcuts` layer and the second completes it; a held chord that
//! the next key does not go on with, or that waited a second, is let go as ordinary keys
//! (`UnmatchedKeys::Replay`: the first key to what is above, then the one that missed, pressed
//! anew, so the page's leader chord on the same prefix takes it, or the field types it). Esc after a
//! prefix is a binding of its own (a [`CancelChord`] nobody answers but this layer): the chord is
//! cancelled and the Esc spent on it. The guide drawn after 350 ms is the page's, from the hints
//! this layer gives its sequences and `FocusManagerKeys::active_keys`.
//!
//! A prefix the page's leader chords share (`Leader`, provided above) waits for good, so its
//! editor chords are the leader layer's (`pages/session/leader.rs` binds the same intents): this
//! layer leaves those prefixes out and the `Actions` below still answer.
//!
//! The layer is mounted while the editor's keys are the field's: not in Vim Normal mode, whose
//! keys the chord's would shadow. What a completed chord does to the draft (the kill ring, the
//! elements, the startup confirmation) is the draft's, behind [`ChordHost`].

use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::StatelessWidget;
use rtwk::focus::Action;
use rtwk::focus::ActionCx;
use rtwk::focus::Actions;
use rtwk::focus::AnyIntent;
use rtwk::focus::Intent;
use rtwk::focus::KeyCombo;
use rtwk::focus::Shortcuts;
use rtwk::focus::UnmatchedKeys;
use rtwk::impl_widget;
use rtwk::provider::Provider;

use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::Binding;
use codex_tui_core::keymap::Context;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::Stroke;
use codex_tui_core::keymap::actions::ALL;

use crate::keymap::combo_of;
use crate::keymap::keymap;
use crate::keymap::name_of_binding;
use crate::keymap::stroke_label;

/// What the editor's chords ask of the draft. The composer implements it with the same edits its
/// single keys do.
pub trait ChordHost {
    /// Whether `action` is done now (a read-only field refuses an edit): a disabled one passes
    /// the chord on, above the composer.
    fn enabled(&self, _action: ActionId) -> bool {
        true
    }

    /// Does the edit of `action` (`editor.kill_line_end`, ...) on the draft.
    fn run(&self, action: ActionId);
}

/// A chord of the editor completed: its action.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorChord(pub ActionId);
impl Intent for EditorChord {}

/// Esc with a prefix held: the chord is over. The prefix is named for the guide's title (empty: a
/// workspace prefix, which has no guide).
#[derive(Clone, Debug, PartialEq)]
pub struct CancelChord {
    pub prefix_label: String,
}
impl Intent for CancelChord {}

/// The prefixes a layer above holds for good (the page's leader chords): given to the chords
/// below, which leave them to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Leader(pub Vec<KeyCombo>);

/// The action of [`EditorChord`]: the host's, while it says so.
struct Edit(Rc<dyn ChordHost>);

impl Action<EditorChord> for Edit {
    fn is_enabled(&self, intent: &EditorChord) -> bool {
        self.0.enabled(intent.0)
    }

    fn invoke(&self, intent: &EditorChord, _cx: &mut ActionCx<'_>) {
        self.0.run(intent.0);
    }
}

/// The action of [`CancelChord`]: nothing, the sequence is spent.
pub struct Cancel;

impl Action<CancelChord> for Cancel {
    fn invoke(&self, _intent: &CancelChord, _cx: &mut ActionCx<'_>) {}
}

/// The editor's chords around the composer's field: `Shortcuts` of the sequences the keymap binds
/// to the editor's actions, and the `Actions` that do them.
#[derive(Clone)]
pub struct EditorChords {
    pub host: Rc<dyn ChordHost>,
    pub child: AnyWidget,
}

impl PartialEq for EditorChords {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.host, &other.host) && self.child == other.child
    }
}

impl_widget!(stateless eq EditorChords);

impl StatelessWidget for EditorChords {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let keymap = keymap(cx);
        let leader = Provider::<Leader>::maybe_of(cx, true).map(|leader| leader.0.clone());
        let mut shortcuts: Vec<(String, AnyIntent)> = Vec::new();
        let mut hints: Vec<(String, String)> = Vec::new();
        let mut prefixes: Vec<Chord> = Vec::new();
        for chord in chords_of(&keymap) {
            if leader.as_ref().is_some_and(|l| l.contains(&chord.prefix)) {
                continue;
            }
            hints.push((chord.sequence.clone(), title(chord.action)));
            shortcuts.push((
                chord.sequence.clone(),
                AnyIntent::new(EditorChord(chord.action)),
            ));
            if !prefixes.iter().any(|known| known.prefix == chord.prefix) {
                prefixes.push(chord);
            }
        }
        shortcuts.extend(cancels(&prefixes));
        let actions = Actions::new(self.child.clone())
            .action(Edit(self.host.clone()))
            .action(Cancel);
        Shortcuts::new(shortcuts, actions)
            .hints(hints)
            .unmatched(UnmatchedKeys::Replay)
            .debug_label("editor chords")
            .into()
    }
}

/// A sequence the keymap binds to an action of the editor.
#[derive(Clone, Debug)]
pub struct Chord {
    /// The keys, as rtwk names them (`f12 e`).
    pub sequence: String,
    pub action: ActionId,
    /// The first key, and how the guide's title words it.
    pub prefix: KeyCombo,
    pub prefix_name: String,
    pub prefix_label: String,
}

/// The sequences the keymap binds to an action of the editor, each with its action, in the
/// order of the catalogue (the guide lists them so).
pub fn chords_of(keymap: &Keymap) -> Vec<Chord> {
    let mut chords: Vec<Chord> = Vec::new();
    for action in ALL.iter().filter(|id| id.context == Context::Editor) {
        for binding in keymap.bindings(*action) {
            let Binding::Chord { prefix, .. } = binding else {
                continue;
            };
            let (Some(sequence), Some(combo), Some(prefix_name)) = (
                name_of_binding(&binding),
                combo_of(&prefix),
                name_of_binding(&Binding::Single(prefix)),
            ) else {
                continue;
            };
            if !chords.iter().any(|known| known.sequence == sequence) {
                chords.push(Chord {
                    sequence,
                    action: *action,
                    prefix: combo,
                    prefix_name,
                    prefix_label: stroke_label(&prefix),
                });
            }
        }
    }
    chords
}

/// The keys that end a held chord (the fixed Esc's).
pub fn escapes() -> Vec<String> {
    codex_tui_core::keymap::fixed::bindings_of(codex_tui_core::keymap::fixed::ESCAPE)
        .unwrap_or_default()
        .iter()
        .filter_map(|b| name_of_binding(&Binding::Single(Stroke::new(b.key, b.mods.pressed()))))
        .collect()
}

/// `<prefix> escape` for each prefix: the key that cancels its held chord.
pub fn cancels(prefixes: &[Chord]) -> Vec<(String, AnyIntent)> {
    let escapes = escapes();
    prefixes
        .iter()
        .flat_map(|chord| {
            escapes.iter().map(|escape| {
                let cancel = CancelChord {
                    prefix_label: chord.prefix_label.clone(),
                };
                (
                    [chord.prefix_name.as_str(), escape].join(" "),
                    AnyIntent::new(cancel),
                )
            })
        })
        .collect()
}

/// `move_line_end` as the guide words it: `Move Line End`.
pub fn title(action: ActionId) -> String {
    let mut words = String::new();
    for word in action.name.split('_') {
        if !words.is_empty() {
            words.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            words.extend(first.to_uppercase());
            words.push_str(chars.as_str());
        }
    }
    words
}
