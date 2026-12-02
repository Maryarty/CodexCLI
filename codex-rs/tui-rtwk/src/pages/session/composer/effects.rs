//! What reaches a composer from outside, and what it asks of outside (mod.rs: `effects`): a
//! listener widget around the composer, not a build. Five ends meet here, none of them keys:
//!
//! - the model's data for the popups: the commands that exist now (`SlashController::configure`),
//!   the skills, plugins, tasks and file matches (`MentionController::set_sources`), and whether
//!   the popups are allowed at all (not in a shell line, a search, Vim's Normal mode, nor in a
//!   restricted draft: `set_on`);
//! - the clipboard picture: [`ClipboardImage`] says a read is wanted (the key only asks), this
//!   widget sends the host its `PasteImage`, takes the answer from the model when it arrives (a
//!   file to attach, or the note that it failed) and tells the model the read is over;
//! - the external editor's text, handed to the thread's composer once (`features::handed`);
//! - the text a sheet left for the caret (`popovers::Intent::InsertText`), taken once;
//! - the history's file (C2's [`HistoryLink`], mounted here: the store in) and what the controllers
//!   ask of the page (the file search, a skill's usage, a lookup in the history file): each
//!   controller holds an [`Asks`], and an [`Asking`] around the composer sends the page what it
//!   says.
//!
//! The model's answers are read in `did_change_dependencies` (`select`: it comes again only when
//! the answer for this thread moved), the composer's own changes through a `Listening` on its
//! clipboard controller. Each answer is applied once: the model's number is kept, as the model
//! keeps the answer until it is told it was taken.

use std::cell::RefCell;
use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::Rebuild;
use rtwk::State;
use rtwk::StatefulWidget;
use rtwk::binding::AppBinding;
use rtwk::foundation::ChangeNotifier;
use rtwk::foundation::Listenable;
use rtwk::foundation::Listening;
use rtwk::foundation::VoidCallback;
use rtwk::impl_widget;
use rtwk::provider::{Provider, read, select};

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::features::FeatureStates;
use codex_tui_core::commands::Notice;
use codex_tui_core::ids::ClipboardRead;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::kit::vim::VimMode;
use codex_tui_core::screens::ScreenIntent;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::chat;
use codex_tui_core::screens::composer::restricted::Restricted;
use codex_tui_core::screens::popovers;
use codex_tui_core::threads::Note;
use codex_tui_core::threads::ThreadModel;

use super::controllers::ComposerControllers;
use super::history::HistoryLink;
use super::paste::ClipboardImage;
use super::popups::MentionSources;
use crate::pages::session::page_actions::hs;
use crate::pages::session::popup;

/// What a controller asks of the page, as the page's intents: every ask is kept until the page
/// is told (a frame may hold several; none is passed over by a later one), and the listeners are
/// told there is something to take.
#[derive(Clone, Default)]
pub struct Asks(Rc<AsksInner>);

#[derive(Default)]
struct AsksInner {
    waiting: RefCell<Vec<popovers::Intent>>,
    changed: ChangeNotifier,
}

impl Asks {
    /// Asks the page for `intents` (nothing: no ask).
    pub fn ask(&self, intents: impl IntoIterator<Item = popovers::Intent>) {
        let before = self.0.waiting.borrow().len();
        self.0.waiting.borrow_mut().extend(intents);
        if self.0.waiting.borrow().len() > before {
            self.0.changed.notify_listeners();
        }
    }

    /// What was asked since the last take, oldest first.
    pub fn take(&self) -> Vec<popovers::Intent> {
        std::mem::take(&mut *self.0.waiting.borrow_mut())
    }
}

impl Listenable for Asks {
    fn add_listener(&self, listener: VoidCallback) {
        self.0.changed.add_listener(listener);
    }
    fn remove_listener(&self, listener: &VoidCallback) {
        self.0.changed.remove_listener(listener);
    }
}

impl PartialEq for Asks {
    fn eq(&self, other: &Asks) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Sends the page what `asks` says whenever a controller asks, and shows `child`.
#[derive(Clone, PartialEq)]
pub struct Asking {
    pub asks: Asks,
    pub child: AnyWidget,
}

impl_widget!(stateful eq Asking);

/// The listening on the asks.
pub struct AskingState {
    listening: Option<Listening>,
}

impl StatefulWidget for Asking {
    type State = AskingState;

    fn create_state(&self) -> AskingState {
        AskingState { listening: None }
    }
}

impl State for AskingState {
    type Widget = Asking;
    type Msg = ();

    fn init_state(&mut self, w: &Asking, cx: &mut Cx<'_, Self>) {
        self.listening = Some(Listening::new(cx, Rc::new(w.asks.clone()), ()));
    }

    fn did_update_widget(&mut self, _old: &Asking, w: &Asking, _cx: &mut Cx<'_, Self>) {
        if let Some(listening) = &mut self.listening {
            listening.set(&(Rc::new(w.asks.clone()) as Rc<dyn Listenable>));
        }
    }

    fn dispose(&mut self) {
        if let Some(listening) = &self.listening {
            listening.cancel();
        }
    }

    fn update(&mut self, _msg: (), w: &Asking, cx: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(listening) = &self.listening {
            listening.handled();
        }
        let intents = w.asks.take();
        if intents.is_empty() || Provider::<crate::app::view::Hs>::maybe_of(cx, false).is_none() {
            return Rebuild::No;
        }
        let page = hs(cx);
        for intent in intents {
            cx.emit(&page.screen, ScreenIntent::from(intent));
        }
        Rebuild::No
    }

    fn build(&self, w: &Asking, _cx: &mut Cx<'_, Self>) -> AnyWidget {
        w.child.clone()
    }
}

/// The listener around one thread's composer.
#[derive(Clone)]
pub struct ComposerEffects {
    pub thread: ThreadId,
    pub c: ComposerControllers,
    /// Why the draft is restricted: no popup.
    pub restricted: Option<Restricted>,
    pub child: AnyWidget,
}

impl ComposerEffects {
    /// What `build` makes of the history and the child, and what two effects are compared by.
    fn link(&self) -> HistoryLink {
        HistoryLink {
            history: self.c.history.clone(),
            child: self.child.clone(),
        }
    }
}

impl PartialEq for ComposerEffects {
    fn eq(&self, other: &Self) -> bool {
        self.thread == other.thread
            && self.c == other.c
            && self.restricted == other.restricted
            && self.link() == other.link()
    }
}

impl_widget!(stateful eq ComposerEffects);

/// What was heard.
#[derive(Clone, Copy)]
pub enum Heard {
    /// The clipboard controller moved.
    Clipboard,
    /// The draft, the history or Vim moved: the popups may be allowed or not now.
    Gate,
}

/// The read told to the host and not yet told over, the listenings on the controllers, and the
/// numbers of the answers taken.
#[derive(Default)]
pub struct EffectsState {
    announced: Option<ClipboardRead>,
    clipboard: Option<Listening>,
    gate: Option<Listening>,
    edit: u64,
    insert: u64,
}

impl StatefulWidget for ComposerEffects {
    type State = EffectsState;

    fn create_state(&self) -> EffectsState {
        EffectsState::default()
    }
}

/// What makes the popups allowed or not: the draft's shell mode, the history search, Vim's mode.
fn gate_of(c: &ComposerControllers) -> Rc<dyn Listenable> {
    Rc::new(<dyn Listenable>::merge([
        Some(Rc::new(c.draft.clone()) as Rc<dyn Listenable>),
        Some(Rc::new(c.history.clone()) as Rc<dyn Listenable>),
        Some(Rc::new(c.vim.clone()) as Rc<dyn Listenable>),
    ]))
}

impl State for EffectsState {
    type Widget = ComposerEffects;
    type Msg = Heard;

    fn init_state(&mut self, w: &ComposerEffects, cx: &mut Cx<'_, Self>) {
        self.clipboard = Some(Listening::new(
            cx,
            w.c.clipboard.listenable(),
            Heard::Clipboard,
        ));
        self.gate = Some(Listening::new(cx, gate_of(&w.c), Heard::Gate));
        allow_popups(w);
    }

    fn did_update_widget(
        &mut self,
        old: &ComposerEffects,
        w: &ComposerEffects,
        cx: &mut Cx<'_, Self>,
    ) {
        if let Some(listening) = &mut self.clipboard {
            listening.set(&w.c.clipboard.listenable());
        }
        if let Some(listening) = &mut self.gate {
            listening.set(&gate_of(&w.c));
        }
        if old.restricted != w.restricted {
            allow_popups(w);
        }
        if old.thread != w.thread && Provider::<FeatureStates>::maybe_of(cx, false).is_some() {
            // a text the editor left for this thread may wait: the selection does not move
            let handed = crate::features::handed(&read::<FeatureStates, _>(cx));
            self.apply_edit(w, handed, cx);
        }
    }

    fn dispose(&mut self) {
        for listening in [&self.clipboard, &self.gate].into_iter().flatten() {
            listening.cancel();
        }
    }

    fn did_change_dependencies(&mut self, w: &ComposerEffects, cx: &mut Cx<'_, Self>) {
        feed_popups(w, cx);
        self.attach_or_note(w, cx);
        self.take_editor_text(w, cx);
        self.take_inserted_text(w, cx);
    }

    fn update(&mut self, heard: Heard, w: &ComposerEffects, cx: &mut Cx<'_, Self>) -> Rebuild {
        match heard {
            Heard::Clipboard => {
                if let Some(listening) = &self.clipboard {
                    listening.handled();
                }
                self.tell_host(w, cx);
            }
            Heard::Gate => {
                if let Some(listening) = &self.gate {
                    listening.handled();
                }
                allow_popups(w);
                // the search is over: the answer that waited for it is the draft's
                let Some(states) = Provider::<ScreenStates>::maybe_of(cx, false) else {
                    return Rebuild::No;
                };
                let answer = answered(&w.c.clipboard, &states);
                self.apply(w, answer, cx);
            }
        }
        Rebuild::No
    }

    fn build(&self, w: &ComposerEffects, _cx: &mut Cx<'_, Self>) -> AnyWidget {
        Asking {
            asks: w.c.draft.asks(),
            child: Asking {
                asks: w.c.history.asks(),
                child: w.link().into(),
            }
            .into(),
        }
        .into()
    }
}

/// The popups are allowed while the draft is no shell line, no search stands over it, Vim is not
/// in Normal mode and the draft is not restricted (an unavailable thread keeps slash command and
/// argument recovery popups open, without mentions).
fn allow_popups(w: &ComposerEffects) {
    let c = &w.c;
    let normal = c.vim.enabled() && c.vim.mode() == VimMode::Normal;
    let base = !c.draft.shell()
        && !c.history.searching()
        && !normal
        && c.vim.searching().is_none();
    c.slash.set_restricted(w.restricted);
    c.slash.set_on(base && matches!(w.restricted, None | Some(Restricted::UnavailableThread)));
    c.mentions.set_on(base && w.restricted.is_none());
}

/// The model's data the popups are made of, told when it moves: the commands that exist now
/// and the mention catalogs. Each `select` wakes this only when its slice changes.
fn feed_popups(w: &ComposerEffects, cx: &mut Cx<'_, EffectsState>) {
    if w.c.draft.is_plain() {
        return;
    }
    let (model, parent_owned) = select::<ThreadModel, (Option<String>, bool), _>(cx, |t| {
        (
            t.screen_slots().chat.model.clone(),
            t.screen_slots().chat.parent_owned,
        )
    });
    let tui = select::<TuiSettings, TuiSettings, _>(cx, |s| *s);
    let daybreak = select::<ThreadModel, popup::Thread, _>(cx, move |t| popup::Thread::of(t, &tui));
    let slash = select::<ScreenStates, popup::Slash, _>(cx, move |states| {
        popup::slash(states, model.as_deref(), &daybreak)
    });
    w.c.slash.set_parent_owned(parent_owned);
    w.c.slash.configure(popup::setup(&slash));
    let sources = select::<ScreenStates, MentionSources, _>(cx, |states| {
        let held = states.popovers.sources();
        MentionSources {
            mentions: held.mentions.to_vec(),
            tasks: held.tasks.to_vec(),
            usage: held.usage.clone(),
            file_matches: held.file_matches.clone(),
        }
    });
    w.c.mentions.set_sources(sources);
}

/// The host's answer to the read `clipboard` waits for: its file or why there is none.
fn answered(
    clipboard: &ClipboardImage,
    states: &ScreenStates,
) -> Option<Result<std::path::PathBuf, String>> {
    let read = clipboard.pending()?;
    states
        .popovers
        .pasted
        .result(&read.thread, read.number)
        .cloned()
}

impl EffectsState {
    /// The clipboard controller moved: the host is told of a new read, and that one is over.
    fn tell_host(&mut self, w: &ComposerEffects, cx: &mut Cx<'_, Self>) {
        let now = w.c.clipboard.pending();
        if now != self.announced {
            let Some(page) = Provider::<crate::app::view::Hs>::maybe_of(cx, false) else {
                return;
            };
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
    }

    /// The host's answer to the read this composer waits for: the file is attached, a failure is
    /// a note of the thread. Either way the read is over. While a history search stands over the
    /// draft the answer waits for it (it is the original draft's, not the preview's).
    fn attach_or_note(&mut self, w: &ComposerEffects, cx: &mut Cx<'_, Self>) {
        let clipboard = w.c.clipboard.clone();
        let answer = select::<ScreenStates, _, _>(cx, move |states| answered(&clipboard, states));
        self.apply(w, answer, cx);
    }

    fn apply(
        &mut self,
        w: &ComposerEffects,
        answer: Option<Result<std::path::PathBuf, String>>,
        cx: &mut Cx<'_, Self>,
    ) {
        let Some(result) = answer.filter(|_| !w.c.history.searching()) else {
            return;
        };
        let typed_after = w.c.clipboard.take_prefix();
        match result {
            Ok(path) => {
                let attach = || {
                    w.c.draft.attach_image(path);
                    if let Some(typed) = typed_after {
                        w.c.text.insert(&typed);
                        if let Some(binding) = AppBinding::maybe_of(cx) {
                            w.c.burst.extend_window(binding.clock().now());
                        }
                    }
                    true
                };
                if w.c.vim.enabled() {
                    w.c.vim.direct(attach);
                } else {
                    attach();
                }
            }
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
        w.c.clipboard.finish();
    }

    /// The text the external editor left for this thread, once.
    fn take_editor_text(&mut self, w: &ComposerEffects, cx: &mut Cx<'_, Self>) {
        // where the app's features are not provided (a composer shown alone) none is handed
        if Provider::<FeatureStates>::maybe_of(cx, false).is_none() {
            return;
        }
        let handed = select::<FeatureStates, _, _>(cx, crate::features::handed);
        self.apply_edit(w, handed, cx);
    }

    fn apply_edit<S: 'static>(
        &mut self,
        w: &ComposerEffects,
        handed: Option<(ThreadId, u64, String)>,
        cx: &mut Cx<'_, S>,
    ) {
        let Some((thread, number, text)) = handed else {
            return;
        };
        if thread != w.thread || number <= self.edit {
            return;
        }
        self.edit = number;
        // replacing the draft from $EDITOR ends any open history search and retires pending reads
        w.c.history.cancel();
        w.c.clipboard.finish();
        w.c.vim.text_replaced();
        w.c.vim.forget_recovery();
        w.c.draft.edited(&text);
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
        w.c.text.insert(&text);
        let page = hs(cx);
        cx.emit(
            &page.screen,
            ScreenIntent::from(popovers::Intent::Inserted(number)),
        );
    }
}
