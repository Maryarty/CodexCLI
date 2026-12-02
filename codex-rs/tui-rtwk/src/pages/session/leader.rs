//! The leader chords of the page (`Ctrl+X b` for "change host", `Ctrl+X [` for "select the
//! transcript", the dock's): Flutter's `Shortcuts` over key sequences around the page, `Actions`
//! below do what they raise.
//!
//! Oracle rule (`codex-rs/tui/src/keymap/chords.rs:768-776`): persistence is a property of the
//! prefix. A prefix any leader chord starts waits for good (`sequence_timeout(None)`); the
//! prefixes that only start editor chords expire after a second, and those are the composer's
//! (`composer/chords.rs`). So this layer carries, for each leader prefix, the editor chords
//! that share it first (their intents are the composer's: its field answers them), then the
//! leader chords, then `<prefix> escape` and `<prefix> <prefix>` to cancel. [`Leader`] names the
//! prefixes to the composer below, which leaves them out.
//!
//! A leader chord is bound straight to the page's intent (`intents.rs`); its guide row is the
//! binding's hint.

use rtwk::AnyWidget;
use rtwk::focus::{Actions, AnyIntent, KeyCombo, KeyPress, Shortcuts, UnmatchedKeys};
use rtwk::provider::Provider;

use codex_tui_core::keymap::actions::{
    CHAT_OPEN_PRESETS, GLOBAL_CHANGE_HOST, GLOBAL_OPEN_TRANSCRIPT, GLOBAL_SELECT_TRANSCRIPT,
    PAGER_CLOSE_TRANSCRIPT, VOICE_TOGGLE_VOICE_MUTE,
};
use codex_tui_core::keymap::{ActionId, Keymap};

use crate::keymap::{chords_of, first_of_each};
use crate::sheets::select::hud::Step as PresetStep;

use super::composer::chords::{self, CancelChord, EditorChord, Leader};
use super::intents::{
    BrowseIntent, ChangeHostIntent, CloseTranscriptIntent, PresetsIntent, SelectTranscriptIntent,
    VoiceMuteIntent, WorkspaceIntent,
};
use super::live::browse::Browse;
use super::side_pane;

/// What `global.change_host` is called in the guide.
const CHANGE_HOST_LABEL: &str = "Change Where to Run";

/// The actions of the leader chords in the oracle's guide order (`leader_defaults::register`),
/// each with the intent its chord raises.
const SPEC: [(ActionId, fn() -> AnyIntent); 6] = [
    (GLOBAL_CHANGE_HOST, || AnyIntent::new(ChangeHostIntent)),
    (GLOBAL_SELECT_TRANSCRIPT, || {
        AnyIntent::new(SelectTranscriptIntent)
    }),
    (CHAT_OPEN_PRESETS, || {
        AnyIntent::new(PresetsIntent(PresetStep::Open))
    }),
    (VOICE_TOGGLE_VOICE_MUTE, || AnyIntent::new(VoiceMuteIntent)),
    (PAGER_CLOSE_TRANSCRIPT, || {
        AnyIntent::new(CloseTranscriptIntent)
    }),
    (GLOBAL_OPEN_TRANSCRIPT, || {
        AnyIntent::new(BrowseIntent(Browse::Details))
    }),
];

/// `child` under the page's leader chords. A workspace page adds the dock's.
/// Always keeps the same wrapper shape even with no prefixes so changing the keymap at runtime
/// never unmounts the page subtree or drops composer focus.
pub fn layer(keymap: &Keymap, workspace: bool, child: AnyWidget) -> AnyWidget {
    let prefixes = prefixes(keymap, workspace);
    let (bindings, hints) = if prefixes.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        bindings(keymap, workspace, &prefixes)
    };
    let shortcuts = Shortcuts::new(bindings, child)
        .include_repeats(false)
        .hints(hints)
        .sequence_timeout(None)
        .unmatched(UnmatchedKeys::Replay)
        .debug_label("session-leader-chords");
    let actions = Actions::new(shortcuts).action(chords::Cancel);
    Provider::value(Leader(prefixes)).child(actions).into()
}

/// Whether `key` starts a chord of the editor or of the leader: the dev-only `DEBUG_KEY` (`F12`)
/// stays out of the way of a prefix.
pub fn is_prefix(keymap: &Keymap, workspace: bool, key: &KeyPress) -> bool {
    chords::chords_of(keymap)
        .iter()
        .any(|chord| chord.prefix.accepts_press(key))
        || prefixes(keymap, workspace)
            .iter()
            .any(|prefix| prefix.accepts_press(key))
}

/// The prefixes of the leader chords (and the dock's), each once.
fn prefixes(keymap: &Keymap, workspace: bool) -> Vec<KeyCombo> {
    let mut prefixes: Vec<KeyCombo> = Vec::new();
    let leader = SPEC
        .iter()
        .flat_map(|(id, _)| chords_of(keymap, *id))
        .map(|(prefix, _)| prefix);
    let dock = side_pane::chords(keymap)
        .into_iter()
        .filter(|_| workspace)
        .map(|(prefix, ..)| prefix);
    for prefix in leader.chain(dock) {
        if !prefixes.contains(&prefix) {
            prefixes.push(prefix);
        }
    }
    prefixes
}

type Bindings = (Vec<(String, AnyIntent)>, Vec<(String, String)>);

/// The layer's sequences and the hints (the guide's rows) of those that have one.
fn bindings(keymap: &Keymap, workspace: bool, prefixes: &[KeyCombo]) -> Bindings {
    let mut pairs: Vec<(String, AnyIntent)> = Vec::new();
    let mut hints: Vec<(String, String)> = Vec::new();
    // the prefixes of the cancels, each once
    let mut named: Vec<chords::Chord> = Vec::new();
    // Editor chords sharing a leader prefix come first, so their guide rows precede the
    // leader's (`a_pending_leader_prefix_shows_its_guide_after_350_ms`).
    for chord in chords::chords_of(keymap) {
        if !prefixes.contains(&chord.prefix) {
            continue;
        }
        hints.push((chord.sequence.clone(), chords::title(chord.action)));
        pairs.push((
            chord.sequence.clone(),
            AnyIntent::new(EditorChord(chord.action)),
        ));
        if !named.iter().any(|known| known.prefix == chord.prefix) {
            named.push(chord);
        }
    }
    for (id, intent) in SPEC {
        for binding in keymap.bindings(id) {
            let codex_tui_core::keymap::Binding::Chord { prefix, .. } = binding else {
                continue;
            };
            let (Some(sequence), Some(prefix_name), Some(combo)) = (
                crate::keymap::name_of_binding(&binding),
                crate::keymap::name_of_binding(&codex_tui_core::keymap::Binding::Single(prefix)),
                crate::keymap::combo_of(&prefix),
            ) else {
                continue;
            };
            let label = if id == GLOBAL_CHANGE_HOST {
                CHANGE_HOST_LABEL.to_owned()
            } else {
                chords::title(id)
            };
            hints.push((sequence.clone(), label));
            pairs.push((sequence, intent()));
            if !named.iter().any(|known| known.prefix == combo) {
                named.push(chords::Chord {
                    sequence: String::new(),
                    action: id,
                    prefix: combo,
                    prefix_name,
                    prefix_label: crate::keymap::stroke_label(&prefix),
                });
            }
        }
    }
    // the dock's prefixes have no guide: a cancel of no title
    let mut workspace_names: Vec<chords::Chord> = Vec::new();
    if workspace {
        for (prefix, completion, message) in side_pane::chords(keymap) {
            pairs.push((
                format!("{prefix} {completion}"),
                AnyIntent::new(WorkspaceIntent(message)),
            ));
            if !named.iter().any(|known| known.prefix == prefix)
                && !workspace_names.iter().any(|known| known.prefix == prefix)
            {
                workspace_names.push(chords::Chord {
                    sequence: String::new(),
                    action: SPEC[0].0,
                    prefix,
                    prefix_name: prefix.to_string(),
                    prefix_label: String::new(),
                });
            }
        }
    }
    // Esc cancels the held sequence, and so does the prefix pressed a second time.
    named.extend(workspace_names);
    pairs.extend(chords::cancels(&named));
    for chord in &named {
        pairs.push((
            [chord.prefix_name.as_str(), chord.prefix_name.as_str()].join(" "),
            AnyIntent::new(CancelChord {
                prefix_label: chord.prefix_label.clone(),
            }),
        ));
    }
    (first_of_each(pairs), first_of_each(hints))
}
