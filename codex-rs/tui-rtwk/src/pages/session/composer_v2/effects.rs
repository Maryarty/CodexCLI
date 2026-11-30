//! What reaches a composer from outside, and what it asks of outside (mod.rs: `effects`): a
//! listener widget around the composer, not a build. Four ends meet here, none of them keys:
//!
//! - the clipboard picture: [`ClipboardImage`] says a read is wanted (the key only asks), this
//!   widget sends the host its `PasteImage`, takes the answer from the model when it arrives (a
//!   file to attach, or the note that it failed) and tells the model the read is over;
//! - the external editor's text, handed to the thread's composer once (`features::handed`);
//! - the text a sheet left for the caret (`popovers::Intent::InsertText`), taken once;
//! - the history's file (C2's [`HistoryLink`], mounted here: answers in, asks out).
//!
//! The model's answers are read in `did_change_dependencies` (`select`: it comes again only when
//! the answer for this thread moved), the composer's own changes through a `Listening` on its
//! clipboard controller. Each answer is applied once: the model's number is kept, as the model
//! keeps the answer until it is told it was taken.

use std::path::PathBuf;
use std::rc::Rc;

use rtwk::editing::TextEditingController;
use rtwk::foundation::Listening;
use rtwk::provider::select;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::commands::Notice;
use codex_tui_core::ids::{ClipboardRead, ThreadId};
use codex_tui_core::screens::{ScreenIntent, ScreenStates, chat, popovers};
use codex_tui_core::threads::Note;

use super::history::{HistoryController, HistoryLink};
use super::paste::ClipboardImage;
use crate::pages::session::page_actions::hs;

/// What the draft does with what arrived (`DraftController` implements it).
pub trait Arrivals {
    /// The clipboard's picture is at `path`: attached as the next `[Image #n]`.
    fn attach_image(&self, path: PathBuf);

    /// The external editor left `text`: it is the draft now, the caret at its end.
    fn edited(&self, text: &str);
}

/// The listener around one thread's composer.
#[derive(Clone)]
pub struct ComposerEffects {
    pub thread: ThreadId,
    pub text: TextEditingController,
    pub draft: Rc<dyn Arrivals>,
    pub clipboard: ClipboardImage,
    pub history: HistoryController,
    pub child: AnyWidget,
}

impl ComposerEffects {
    /// What `build` makes of the history and the child, and what two effects are compared by.
    fn link(&self) -> HistoryLink {
        HistoryLink {
            history: self.history.clone(),
            child: self.child.clone(),
        }
    }
}

impl PartialEq for ComposerEffects {
    fn eq(&self, other: &Self) -> bool {
        self.thread == other.thread
            && self.text == other.text
            // the draft is the one of this text: a new `Rc` of it is not a change
            && self.clipboard == other.clipboard
            && self.link() == other.link()
    }
}

impl_widget!(stateful eq ComposerEffects);

/// The read told to the host and not yet told over, the listening on the clipboard, and the
/// numbers of the answers taken.
#[derive(Default)]
pub struct EffectsState {
    announced: Option<ClipboardRead>,
    listening: Option<Listening>,
    edit: u64,
    insert: u64,
}

impl StatefulWidget for ComposerEffects {
    type State = EffectsState;

    fn create_state(&self) -> EffectsState {
        EffectsState::default()
    }
}

impl State for EffectsState {
    type Widget = ComposerEffects;
    type Msg = ();

    fn init_state(&mut self, w: &ComposerEffects, cx: &mut Cx<'_, Self>) {
        self.listening = Some(Listening::new(cx, w.clipboard.listenable(), ()));
    }

    fn did_update_widget(
        &mut self,
        _old: &ComposerEffects,
        w: &ComposerEffects,
        _cx: &mut Cx<'_, Self>,
    ) {
        if let Some(listening) = &mut self.listening {
            listening.set(&w.clipboard.listenable());
        }
    }

    fn dispose(&mut self) {
        if let Some(listening) = &self.listening {
            listening.cancel();
        }
    }

    fn did_change_dependencies(&mut self, w: &ComposerEffects, cx: &mut Cx<'_, Self>) {
        self.attach_or_note(w, cx);
        self.take_editor_text(w, cx);
        self.take_inserted_text(w, cx);
    }

    /// The clipboard controller moved: the host is told of a new read, and that one is over.
    fn update(&mut self, _msg: (), w: &ComposerEffects, cx: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(listening) = &self.listening {
            listening.handled();
        }
        let now = w.clipboard.pending();
        if now != self.announced {
            let page = hs(cx);
            match (&self.announced, &now) {
                (_, Some(read)) => {
                    let intent = popovers::Intent::PasteImage(read.clone());
                    cx.emit(&page.screen, ScreenIntent::from(intent));
                }
                (Some(over), None) => {
                    let intent = popovers::Intent::ClipboardReadFinished(over.clone());
                    cx.emit(&page.screen, ScreenIntent::from(intent));
                }
                (None, None) => {}
            }
            self.announced = now;
        }
        Rebuild::No
    }

    fn build(&self, w: &ComposerEffects, _cx: &mut Cx<'_, Self>) -> AnyWidget {
        w.link().into()
    }
}

impl EffectsState {
    /// The host's answer to the read this composer waits for: the file is attached, a failure is
    /// a note of the thread. Either way the read is over.
    fn attach_or_note(&mut self, w: &ComposerEffects, cx: &mut Cx<'_, Self>) {
        let clipboard = w.clipboard.clone();
        let answer = select::<ScreenStates, _, _>(cx, move |states| {
            let read = clipboard.pending()?;
            let result = states.popovers.pasted.result(&read.thread, read.number)?;
            Some((read.number, result.clone()))
        });
        let Some((_, result)) = answer else {
            return;
        };
        match result {
            Ok(path) => w.draft.attach_image(path),
            Err(error) => {
                let page = hs(cx);
                let note = Note::from(Notice::ClipboardReadFailed(error));
                let intent = chat::Intent::Note {
                    thread: Some(w.thread.clone()),
                    note,
                };
                cx.emit(&page.screen, ScreenIntent::from(intent));
            }
        }
        w.clipboard.finish();
    }

    /// The text the external editor left for this thread, once.
    fn take_editor_text(&mut self, w: &ComposerEffects, cx: &mut Cx<'_, Self>) {
        let Some((number, text)) = crate::features::handed(&w.thread, cx) else {
            return;
        };
        if number <= self.edit {
            return;
        }
        self.edit = number;
        w.draft.edited(&text);
        let page = hs(cx);
        crate::features::taken(number, &page, cx);
    }

    /// The text a sheet left for the caret, once.
    fn take_inserted_text(&mut self, w: &ComposerEffects, cx: &mut Cx<'_, Self>) {
        let handed = select::<ScreenStates, _, _>(cx, |states| states.popovers.handed_text());
        let Some((number, text)) = handed else {
            return;
        };
        if number <= self.insert {
            return;
        }
        self.insert = number;
        w.text.insert(&text);
        let page = hs(cx);
        cx.emit(
            &page.screen,
            ScreenIntent::from(popovers::Intent::Inserted(number)),
        );
    }
}
