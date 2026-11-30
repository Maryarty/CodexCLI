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
use rtwk::focus::Shortcuts;
use rtwk::focus::UnmatchedKeys;
use rtwk::impl_widget;

use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::Binding;
use codex_tui_core::keymap::Context;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::ALL;

use crate::keymap::keymap;
use crate::keymap::name_of_binding;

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

/// Esc with a prefix held: the chord is over.
#[derive(Clone, Debug, PartialEq)]
pub struct CancelChord;
impl Intent for CancelChord {}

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
struct Cancel;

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
        let chords = chords_of(&keymap);
        let mut shortcuts: Vec<(String, AnyIntent)> = Vec::new();
        let mut hints: Vec<(String, String)> = Vec::new();
        let mut prefixes: Vec<String> = Vec::new();
        for (sequence, action) in chords {
            if let Some((prefix, _)) = sequence.split_once(' ')
                && !prefixes.iter().any(|known| known == prefix)
            {
                prefixes.push(prefix.to_owned());
            }
            hints.push((sequence.clone(), title(action)));
            shortcuts.push((sequence, AnyIntent::new(EditorChord(action))));
        }
        shortcuts.extend(prefixes.into_iter().map(|prefix| {
            (
                [prefix.as_str(), "escape"].join(" "),
                AnyIntent::new(CancelChord),
            )
        }));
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

/// The sequences the keymap binds to an action of the editor, each with its action, in the
/// order of the catalogue (the guide lists them so).
fn chords_of(keymap: &Keymap) -> Vec<(String, ActionId)> {
    let mut chords: Vec<(String, ActionId)> = Vec::new();
    for action in ALL.iter().filter(|id| id.context == Context::Editor) {
        for binding in keymap.bindings(*action) {
            if !matches!(binding, Binding::Chord { .. }) {
                continue;
            }
            if let Some(name) = name_of_binding(&binding)
                && !chords.iter().any(|(known, _)| *known == name)
            {
                chords.push((name, *action));
            }
        }
    }
    chords
}

/// `move_line_end` as the guide words it: `Move Line End`.
fn title(action: ActionId) -> String {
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
