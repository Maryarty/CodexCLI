//! The view half of `/rename` (ADR-013): the name prompt and the words of its notes. The feature
//! itself is `codex_tui_core::features::rename`; the presenter shows its wish through `shown`.
//! The prompt is the shared text prompt over the thread's name; it says it wants the thread's
//! title suggestion (`Interest`) for as long as it is open and shows what the feature kept of it:
//! in Flutter a `TextField` sheet with a `FutureBuilder` for the suggestion, which the prompt
//! puts in the field once, while the user has not typed (`apply_text_suggestion`).

pub mod strings;

use std::rc::Rc;

use rtwk::overlay::close_dialog;
use rtwk::provider::select;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::features::rename::{Intent, Interest, Note, Rename, Wish};
use codex_tui_core::features::{FeatureStates, Remote, Scope};
use codex_tui_core::ids::ThreadId;

use super::{FeatureView, Shown, verb};
use crate::features::prompt::{Suggest, TextPrompt};
use crate::pages::session::strings::Strings as SessionStrings;
use crate::widgets::interest::Interest as Wanted;

impl FeatureView for Rename {
    /// The prompt opens once for the wish, over the chat, at the bottom like the oracle's pane.
    fn shown(wish: &Wish, scope: &Scope) -> Option<Shown> {
        let Scope::Thread(thread) = scope else {
            return None;
        };
        let (thread, wish) = (thread.clone(), wish.clone());
        Some(Shown {
            held_by: None,
            open: Rc::new(move || NamePrompt(thread.clone(), wish.clone()).into()),
            options: crate::sheets::sheet_options(),
        })
    }

    fn note_words(note: &Note, words: &SessionStrings) -> String {
        strings::note(note, words)
    }
}

/// The name prompt of a thread, whose current name (empty: none) fills the field.
#[derive(Clone, Debug, PartialEq)]
struct NamePrompt(ThreadId, Wish);

impl StatefulWidget for NamePrompt {
    type State = NamePromptState;

    fn create_state(&self) -> NamePromptState {
        NamePromptState
    }
}

impl_widget!(stateful eq NamePrompt);

struct NamePromptState;

impl State for NamePromptState {
    type Widget = NamePrompt;
    /// The name submitted.
    type Msg = Rc<str>;

    fn update(&mut self, name: Rc<str>, w: &NamePrompt, cx: &mut Cx<'_, Self>) -> Rebuild {
        let NamePrompt(thread, Wish { generation, .. }) = w.clone();
        let name = name.to_string();
        verb(
            cx,
            Intent {
                thread,
                generation,
                name,
            },
        );
        close_dialog::<_, ()>(cx, None);
        Rebuild::No
    }

    fn build(&self, w: &NamePrompt, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let NamePrompt(
            thread,
            Wish {
                generation,
                existing,
            },
        ) = w.clone();
        let suggest = select::<FeatureStates, Suggest, _>(cx, move |features| {
            match features.rename.title(generation) {
                Some(Remote::Ready(title)) => Suggest::Ready(title.clone()),
                Some(Remote::Failed(_)) => Suggest::Ready(None),
                _ => Suggest::Waiting,
            }
        });
        let title = strings::title(!existing.is_empty());
        let prompt = TextPrompt::new(
            title,
            strings::PLACEHOLDER,
            existing,
            suggest,
            cx.map(std::convert::identity),
        )
        .keep_open();
        Wanted::new(Interest { thread, generation }, prompt).into()
    }
}
