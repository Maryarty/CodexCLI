//! The view half of the external editor (ADR-013): the words of its notes. The feature itself is
//! `codex_tui_core::features::external_editor` (the draft goes to the host's editor runner and
//! the text it left comes back as `State::edited`); it has no sheet of its own.

pub mod strings;

use rtwk::Cx;

use codex_tui_core::features::FeatureStates;
use codex_tui_core::features::external_editor::{ExternalEditor, Intent, Note};
use codex_tui_core::ids::ThreadId;
use codex_tui_core::keymap::actions::GLOBAL_OPEN_EXTERNAL_EDITOR;

use super::{FeatureAction, FeatureView};
use crate::app::view::Hs;
use crate::pages::session::strings::Strings as SessionStrings;

impl FeatureView for ExternalEditor {
    fn note_words(note: &Note, _words: &SessionStrings) -> String {
        strings::note(note)
    }

    /// The text the editor left, numbered, for the composer of its thread, until that composer
    /// applied it (`State::edited`).
    fn handed(states: &FeatureStates) -> Option<(ThreadId, u64, String)> {
        let edited = states.external_editor.edited.as_ref()?;
        Some((edited.thread.clone(), edited.seq, edited.text.clone()))
    }

    /// The composer applied the edit numbered `number`: the feature forgets it.
    fn taken<S: 'static>(number: u64, hs: &Hs, cx: &mut Cx<'_, S>) {
        super::verb_by(cx, hs, Intent::Applied { seq: number });
    }

    /// `Ctrl+G`: the draft as it stands goes to the editor (`launch_external_editor`).
    fn actions() -> Vec<FeatureAction> {
        vec![FeatureAction {
            id: GLOBAL_OPEN_EXTERNAL_EDITOR,
            also: &[],
            run: |cx| {
                let (thread, draft) = (cx.thread.clone(), cx.draft.to_owned());
                cx.say(Intent::Open { thread, draft });
            },
        }]
    }
}
