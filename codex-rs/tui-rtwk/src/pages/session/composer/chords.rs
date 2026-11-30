//! Editor and leader key chords on rtwk's `Shortcuts` / `Actions` layers (tree §1, §3, §7.4).
//!
//! Oracle rule (`codex-rs/tui/src/keymap/chords.rs:768-776`): persistence is a property of the
//! prefix — if any active chord on a prefix is a leader binding, that prefix waits forever
//! (`sequence_timeout(None)`); prefixes carrying only editor chords expire after
//! `KEY_CHORD_TIMEOUT` (1 s). Because one rtwk `Shortcuts` layer carries one `sequence_timeout`,
//! the prefixes partition cleanly into two disjoint `Shortcuts` layers with
//! `UnmatchedKeys::Replay`:
//!
//! - [`editor_shortcuts`] on `Composer`: prefixes that only start editor chords (1 s timeout).
//! - [`leader_shortcuts`] on `SessionPage`: prefixes that start any leader chord (no timeout),
//!   carrying any editor chords that share that prefix first, then the leader chords, then
//!   `<prefix> escape` and `<prefix> <prefix>` to cancel.
//!
//! `ChordGuide` (`chord_guide.rs`) reads `FocusManagerKeys::active_keys()` directly and downcasts
//! the `Binding::Intent` payloads of the holding layer — no `ComposerDraft.chord` state exists.

use std::collections::HashSet;
use std::rc::Rc;

use rtwk::focus::{
    Action, ActionCx, Actions, AnyIntent, Intent, KeyCombo, KeyPress, Shortcuts, UnmatchedKeys,
};
use rtwk::{AnyWidget, Handler};

use codex_tui_core::keymap::actions::{
    CHAT_OPEN_PRESETS, GLOBAL_CHANGE_HOST, GLOBAL_OPEN_TRANSCRIPT, GLOBAL_SELECT_TRANSCRIPT,
    PAGER_CLOSE_TRANSCRIPT, VOICE_TOGGLE_VOICE_MUTE,
};
use codex_tui_core::keymap::{ActionId, Binding, Keymap, Stroke};

use crate::keymap::{combo_of, first_of_each, name_of_binding, stroke_label};
use crate::pages::session::side_pane;
use crate::widgets::composer_draft::{ComposerDraft, KEY_CHORD_TIMEOUT};
use crate::widgets::finder::Mode as FindMode;
use crate::widgets::thread_ui::{Input, ThreadUi};

use super::editing::{EDITS, Edit};
use super::vim;

/// Label of `global.change_host` in the chord guide (`action_label`).
const CHANGE_HOST_LABEL: &str = "Change Where to Run";

/// Leader-layer actions in oracle guide order (`leader_defaults::register`).
const LEADER_SPEC: [(ActionId, LeaderTarget); 6] = [
    (GLOBAL_CHANGE_HOST, LeaderTarget::ChangeHost),
    (GLOBAL_SELECT_TRANSCRIPT, LeaderTarget::SelectTranscript),
    (CHAT_OPEN_PRESETS, LeaderTarget::OpenPresets),
    (VOICE_TOGGLE_VOICE_MUTE, LeaderTarget::VoiceMute),
    (PAGER_CLOSE_TRANSCRIPT, LeaderTarget::CloseTranscript),
    (GLOBAL_OPEN_TRANSCRIPT, LeaderTarget::OpenTranscript),
];

/// An editor chord completed on the composer (`f12 e` → `Edit::LineEnd`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorChordIntent {
    pub edit: Edit,
    pub prefix_label: String,
    pub key_label: String,
    pub action_label: String,
}

impl Intent for EditorChordIntent {}

/// Cancels a held timed editor chord (`<prefix> escape`) and consumes Esc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CancelEditorChordIntent;

impl Intent for CancelEditorChordIntent {}

/// Which page-level leader action a completed leader chord invokes.
#[derive(Clone, Debug, PartialEq)]
pub enum LeaderTarget {
    ChangeHost,
    SelectTranscript,
    OpenPresets,
    VoiceMute,
    CloseTranscript,
    OpenTranscript,
    Workspace(side_pane::Msg),
}

/// A leader chord completed on the session page (`ctrl+x p` → `OpenPresets`).
#[derive(Clone, Debug, PartialEq)]
pub struct LeaderChordIntent {
    pub target: LeaderTarget,
    pub prefix_label: String,
    pub key_label: String,
    pub action_label: String,
}

impl Intent for LeaderChordIntent {}

/// Cancels a held persistent leader chord (`<prefix> escape` or `<prefix> <prefix>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CancelLeaderChordIntent {
    pub prefix: KeyCombo,
}

impl Intent for CancelLeaderChordIntent {}

/// An `Action<EditorChordIntent>` that checks live draft/Vim state in `is_enabled` so Vim Normal
/// mode, Vim `/` search and Ctrl+R history search never trigger editor chords.
pub struct EditorChordAction {
    pub draft: ComposerDraft,
    pub active: bool,
    pub on_invoke: Handler<Edit>,
}

impl EditorChordAction {
    fn ready(&self) -> bool {
        if !self.active || self.draft.searching() {
            return false;
        }
        let mode = vim::mode(&self.draft);
        !mode.normal && !mode.searching
    }
}

impl Action<EditorChordIntent> for EditorChordAction {
    fn is_enabled(&self, _intent: &EditorChordIntent) -> bool {
        self.ready()
    }

    fn invoke(&self, intent: &EditorChordIntent, cx: &mut ActionCx<'_>) {
        cx.emit(&self.on_invoke, intent.edit);
    }
}

/// Paired cancel action for [`EditorChordAction`]: enabled iff editor chords are enabled so
/// `<prefix> escape` never holds a prefix while editor chords are disabled (e.g. Vim Normal).
pub struct CancelEditorChordAction {
    pub draft: ComposerDraft,
    pub active: bool,
}

impl Action<CancelEditorChordIntent> for CancelEditorChordAction {
    fn is_enabled(&self, _intent: &CancelEditorChordIntent) -> bool {
        if !self.active || self.draft.searching() {
            return false;
        }
        let mode = vim::mode(&self.draft);
        !mode.normal && !mode.searching
    }

    fn invoke(&self, _intent: &CancelEditorChordIntent, _cx: &mut ActionCx<'_>) {}
}

/// Live gates checked by [`LeaderChordAction`] and [`CancelLeaderChordAction`].
#[derive(Clone)]
pub struct LeaderGates {
    pub ui: Rc<ThreadUi>,
    pub keymap: Rc<Keymap>,
    /// Backend control (`Local  ⌃x b to cycle`) is visible (`ChangeHost` enabled).
    pub control: bool,
    /// A voice control owns mute (`VoiceMute` enabled).
    pub voice_controls: bool,
    /// Docked workspace pane is active.
    pub workspace: bool,
    /// This pane is the focused pane.
    pub focused: bool,
    /// Startup gate is provisional: only editor chords work, not page leader actions.
    pub provisional: bool,
    /// The composer itself is mounted (not forking, read-only, provider-locked or question editor).
    pub composer_active: bool,
}

impl LeaderGates {
    fn blocked(&self) -> bool {
        self.ui.draft.searching() || self.ui.find.mode() == FindMode::Editing
    }

    fn may_close(&self) -> bool {
        self.ui.modes.detailed()
            && !self.ui.modes.browsing()
            && !self.ui.find.active()
            && self.ui.modes.input() == Input::Plain
            && !self.ui.selection.held()
            && !self.ui.select.active()
            && !self.ui.select.extending()
            && !self.ui.activity.focused()
            && !self.ui.copy.active()
    }

    fn target_enabled(&self, target: &LeaderTarget) -> bool {
        if self.blocked() {
            return false;
        }
        match target {
            LeaderTarget::ChangeHost => self.control && !self.provisional && self.composer_active,
            LeaderTarget::SelectTranscript | LeaderTarget::OpenPresets => {
                !self.provisional && self.composer_active
            }
            LeaderTarget::VoiceMute => self.voice_controls && !self.provisional,
            LeaderTarget::CloseTranscript => self.may_close() && !self.provisional,
            LeaderTarget::OpenTranscript => self.ui.modes.browsing() && !self.provisional,
            LeaderTarget::Workspace(_) => self.workspace && self.focused && !self.provisional,
        }
    }

    /// Whether any real chord (leader or editor) on `prefix` is enabled right now.
    fn prefix_has_active_chord(&self, prefix: KeyCombo) -> bool {
        if self.blocked() {
            return false;
        }
        let editor_ready = self.composer_active && {
            let mode = vim::mode(&self.ui.draft);
            !mode.normal && !mode.searching
        };
        if editor_ready
            && EDITS.iter().any(|(_, id)| {
                action_chords(&self.keymap, *id)
                    .into_iter()
                    .any(|(p, _)| p == prefix)
            })
        {
            return true;
        }
        if LEADER_SPEC.iter().any(|(id, target)| {
            self.target_enabled(target)
                && action_chords(&self.keymap, *id)
                    .into_iter()
                    .any(|(p, _)| p == prefix)
        }) {
            return true;
        }
        if self.workspace
            && self.focused
            && !self.provisional
            && side_pane::chords(&self.keymap)
                .into_iter()
                .any(|(p, _, _)| p == prefix)
        {
            return true;
        }
        false
    }
}

/// `Action<LeaderChordIntent>` on `SessionPage`.
pub struct LeaderChordAction {
    pub gates: LeaderGates,
    pub on_invoke: Handler<LeaderTarget>,
}

impl Action<LeaderChordIntent> for LeaderChordAction {
    fn is_enabled(&self, intent: &LeaderChordIntent) -> bool {
        self.gates.target_enabled(&intent.target)
    }

    fn invoke(&self, intent: &LeaderChordIntent, cx: &mut ActionCx<'_>) {
        cx.emit(&self.on_invoke, intent.target.clone());
    }
}

/// `Action<CancelLeaderChordIntent>` on `SessionPage`.
pub struct CancelLeaderChordAction {
    pub gates: LeaderGates,
}

impl Action<CancelLeaderChordIntent> for CancelLeaderChordAction {
    fn is_enabled(&self, intent: &CancelLeaderChordIntent) -> bool {
        self.gates.prefix_has_active_chord(intent.prefix)
    }

    fn invoke(&self, _intent: &CancelLeaderChordIntent, _cx: &mut ActionCx<'_>) {}
}

/// Wraps `child` in `SessionPage`'s persistent leader `Actions` + `Shortcuts` layer
/// (`sequence_timeout(None)`, `UnmatchedKeys::Replay`).
pub fn leader_layer(
    gates: LeaderGates,
    on_invoke: Handler<LeaderTarget>,
    child: AnyWidget,
) -> AnyWidget {
    let keymap = gates.keymap.clone();
    let workspace = gates.workspace;
    let pairs = leader_shortcut_pairs(&keymap, workspace);
    let shortcuts: AnyWidget = if pairs.is_empty() {
        child
    } else {
        Shortcuts::new(pairs, child)
            .sequence_timeout(None)
            .unmatched(UnmatchedKeys::Replay)
            .debug_label("session-leader-chords")
            .into()
    };
    Actions::new(shortcuts)
        .action(LeaderChordAction {
            gates: gates.clone(),
            on_invoke,
        })
        .action(CancelLeaderChordAction { gates })
        .into()
}

/// Wraps `child` in `Composer`'s `Actions` + timed editor-chord `Shortcuts` layer
/// (`sequence_timeout(Some(KEY_CHORD_TIMEOUT))`, `UnmatchedKeys::Replay`).
///
/// Only editor chords whose prefix is NOT a leader prefix are bound here; editor chords that share
/// a leader prefix live in [`leader_layer`] (so the shared prefix stays persistent) and still
/// resolve to `Composer`'s `EditorChordAction` via `Actions` ancestry from the focused `TextArea`.
pub fn editor_layer(
    keymap: &Keymap,
    draft: ComposerDraft,
    active: bool,
    workspace: bool,
    on_invoke: Handler<Edit>,
    child: AnyWidget,
) -> AnyWidget {
    let pairs = timed_editor_shortcut_pairs(keymap, workspace);
    let shortcuts: AnyWidget = if pairs.is_empty() {
        child
    } else {
        Shortcuts::new(pairs, child)
            .sequence_timeout(Some(KEY_CHORD_TIMEOUT))
            .unmatched(UnmatchedKeys::Replay)
            .debug_label("composer-editor-chords")
            .into()
    };
    Actions::new(shortcuts)
        .action(EditorChordAction {
            draft: draft.clone(),
            active,
            on_invoke,
        })
        .action(CancelEditorChordAction { draft, active })
        .into()
}

/// Whether `key` is the first stroke of any configured editor or leader chord. Used to keep the
/// dev-only `DEBUG_KEY` (`F12`) out of the way when `F12` starts a chord.
pub fn is_any_chord_prefix(keymap: &Keymap, workspace: bool, key: &KeyPress) -> bool {
    EDITS.iter().any(|(_, id)| {
        action_chords(keymap, *id)
            .into_iter()
            .any(|(prefix, _)| prefix.accepts_press(key))
    }) || LEADER_SPEC.iter().any(|(id, _)| {
        action_chords(keymap, *id)
            .into_iter()
            .any(|(prefix, _)| prefix.accepts_press(key))
    }) || (workspace
        && side_pane::chords(keymap)
            .into_iter()
            .any(|(prefix, _, _)| prefix.accepts_press(key)))
}

/// All prefixes that belong to the persistent leader layer.
fn leader_prefixes(keymap: &Keymap, workspace: bool) -> HashSet<KeyCombo> {
    let mut set = HashSet::new();
    for (id, _) in LEADER_SPEC {
        for (prefix, _) in action_chords(keymap, id) {
            set.insert(prefix);
        }
    }
    if workspace {
        for (prefix, _, _) in side_pane::chords(keymap) {
            set.insert(prefix);
        }
    }
    set
}

fn leader_shortcut_pairs(keymap: &Keymap, workspace: bool) -> Vec<(String, AnyIntent)> {
    let prefixes = leader_prefixes(keymap, workspace);
    if prefixes.is_empty() {
        return Vec::new();
    }
    let mut pairs: Vec<(String, AnyIntent)> = Vec::new();
    let mut cancel_prefixes: Vec<(KeyCombo, String)> = Vec::new();
    let mut record_prefix = |combo: KeyCombo, stroke: &Stroke| {
        if !cancel_prefixes.iter().any(|(c, _)| *c == combo)
            && let Some(name) = name_of_binding(&Binding::Single(*stroke))
        {
            cancel_prefixes.push((combo, name));
        }
    };
    // Editor chords sharing a leader prefix come FIRST so their guide rows precede the leader's
    // (`a_pending_leader_prefix_shows_its_guide_after_350_ms`).
    for (edit, id) in EDITS {
        for binding in keymap.bindings(id) {
            let Binding::Chord { prefix, completion } = binding else {
                continue;
            };
            let Some(prefix_combo) = combo_of(&prefix) else {
                continue;
            };
            if !prefixes.contains(&prefix_combo) {
                continue;
            }
            let Some(seq) = name_of_binding(&binding) else {
                continue;
            };
            record_prefix(prefix_combo, &prefix);
            pairs.push((
                seq,
                AnyIntent::new(EditorChordIntent {
                    edit,
                    prefix_label: stroke_label(&prefix),
                    key_label: stroke_label(&completion),
                    action_label: action_title(id.name),
                }),
            ));
        }
    }
    // Leader chords in oracle registration order.
    for (id, target) in LEADER_SPEC {
        for binding in keymap.bindings(id) {
            let Binding::Chord { prefix, completion } = binding else {
                continue;
            };
            let Some(prefix_combo) = combo_of(&prefix) else {
                continue;
            };
            let Some(seq) = name_of_binding(&binding) else {
                continue;
            };
            record_prefix(prefix_combo, &prefix);
            let action_label = if id == GLOBAL_CHANGE_HOST {
                CHANGE_HOST_LABEL.to_owned()
            } else {
                action_title(id.name)
            };
            pairs.push((
                seq,
                AnyIntent::new(LeaderChordIntent {
                    target: target.clone(),
                    prefix_label: stroke_label(&prefix),
                    key_label: stroke_label(&completion),
                    action_label,
                }),
            ));
        }
    }
    if workspace {
        for (prefix_combo, completion_combo, msg) in side_pane::chords(keymap) {
            let seq = format!("{prefix_combo} {completion_combo}");
            if !cancel_prefixes.iter().any(|(c, _)| *c == prefix_combo) {
                cancel_prefixes.push((prefix_combo, prefix_combo.to_string()));
            }
            pairs.push((
                seq,
                AnyIntent::new(LeaderChordIntent {
                    target: LeaderTarget::Workspace(msg),
                    prefix_label: prefix_combo.to_string(),
                    key_label: completion_combo.to_string(),
                    action_label: String::new(),
                }),
            ));
        }
    }
    // Esc or pressing the leader prefix a second time cancels the held leader sequence.
    let esc_names = fixed_escape_names();
    for (prefix_combo, prefix_name) in cancel_prefixes {
        for esc in &esc_names {
            pairs.push((
                format!("{prefix_name} {esc}"),
                AnyIntent::new(CancelLeaderChordIntent {
                    prefix: prefix_combo,
                }),
            ));
        }
        pairs.push((
            format!("{prefix_name} {prefix_name}"),
            AnyIntent::new(CancelLeaderChordIntent {
                prefix: prefix_combo,
            }),
        ));
    }
    first_of_each(pairs)
}

fn timed_editor_shortcut_pairs(keymap: &Keymap, workspace: bool) -> Vec<(String, AnyIntent)> {
    let leader = leader_prefixes(keymap, workspace);
    let mut pairs: Vec<(String, AnyIntent)> = Vec::new();
    let mut cancel_prefixes: Vec<(KeyCombo, String)> = Vec::new();
    for (edit, id) in EDITS {
        for binding in keymap.bindings(id) {
            let Binding::Chord { prefix, completion } = binding else {
                continue;
            };
            let Some(prefix_combo) = combo_of(&prefix) else {
                continue;
            };
            if leader.contains(&prefix_combo) {
                continue;
            }
            let Some(seq) = name_of_binding(&binding) else {
                continue;
            };
            if !cancel_prefixes.iter().any(|(c, _)| *c == prefix_combo)
                && let Some(prefix_name) = name_of_binding(&Binding::Single(prefix))
            {
                cancel_prefixes.push((prefix_combo, prefix_name));
            }
            pairs.push((
                seq,
                AnyIntent::new(EditorChordIntent {
                    edit,
                    prefix_label: stroke_label(&prefix),
                    key_label: stroke_label(&completion),
                    action_label: action_title(id.name),
                }),
            ));
        }
    }
    // Esc cancels a held editor chord; pressing a non-leader prefix again is NOT bound so
    // `UnmatchedKeys::Replay` drops the old prefix and starts anew.
    let esc_names = fixed_escape_names();
    for (_, prefix_name) in cancel_prefixes {
        for esc in &esc_names {
            pairs.push((
                format!("{prefix_name} {esc}"),
                AnyIntent::new(CancelEditorChordIntent),
            ));
        }
    }
    first_of_each(pairs)
}

fn fixed_escape_names() -> Vec<String> {
    codex_tui_core::keymap::fixed::bindings_of(codex_tui_core::keymap::fixed::ESCAPE)
        .unwrap_or_default()
        .iter()
        .filter_map(|b| name_of_binding(&Binding::Single(Stroke::new(b.key, b.mods.pressed()))))
        .collect()
}

fn action_chords(keymap: &Keymap, id: ActionId) -> Vec<(KeyCombo, KeyCombo)> {
    keymap
        .bindings(id)
        .into_iter()
        .filter_map(|binding| match binding {
            Binding::Chord { prefix, completion } => {
                Some((combo_of(&prefix)?, combo_of(&completion)?))
            }
            Binding::Single(_) => None,
        })
        .collect()
}

/// An action's name as the guide titles it: `move_line_end` → `"Move Line End"`.
fn action_title(name: &str) -> String {
    name.split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}
