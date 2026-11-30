//! What the page sees before the composer's field does. A text field takes a key first (arrows,
//! Ctrl+X, Ctrl+D, digits, `?`), so the keys that are the page's while the composer has the
//! focus are read where Flutter reads them: `FocusNode.onKeyEvent` of the field's node, the
//! primary focus, which gets a key before any ancestor. `FieldKeys` owns that door for one
//! composer: its props are what the keys read (the thread's controllers, the keymap, what the
//! page drew), its `State` puts the handler on the node and takes it off, so the page keeps no
//! copy of what it reads and a build writes nothing.
//!
//! The handler is the keys of one owner after another, in the order the oracle reads them: the
//! menu of `/presets`, the reader's (activity, Find, copy, select, browsing, the selection), the
//! leader chords (`Ctrl+X b`), the transcript's pages, the banner's numbers, the queue's edit key,
//! Ctrl+D, `?` and `←` on an empty composer. A step that has none of the key's answers `None`, the
//! next one reads it; the last answers `Ignored`, which leaves the key to the field.

use std::rc::Rc;

use rtwk::binding::AppBinding;
use rtwk::focus::{FocusNode, KeyEventResult, KeyPress};
use rtwk::gestures::MouseTracker;
use rtwk::layout::SizedBox;
use rtwk::provider::Provider;
use rtwk::{AnyWidget, Cx, State, StatefulWidget, impl_widget};

use codex_tui_core::keymap::actions::{
    CHAT_EDIT_QUEUED_MESSAGE, CHAT_OPEN_PRESETS, GLOBAL_CHANGE_HOST, GLOBAL_OPEN_TRANSCRIPT,
    GLOBAL_SELECT_TRANSCRIPT, PAGER_CLOSE_TRANSCRIPT, VOICE_TOGGLE_VOICE_MUTE,
};
use codex_tui_core::keymap::{Keymap, fixed};

use crate::keymap::press::PaneActivationGuard;
use crate::keymap::{chords_of, holds_ctrl_or_alt, pressed, pressed_fixed, unmodified};
use crate::pages::session::banners::BannerGate;
use crate::pages::session::composer::editing::completes_editor_chord;
use crate::pages::session::composer::vim;
use crate::pages::session::keys::ChatAction;
use crate::pages::session::live::browse::{self, Browse};
use crate::pages::session::side_pane;
use crate::pages::session::transcript::activity_focus::{self, Step as ActivityStep};
use crate::pages::session::transcript::copy::{self as copying, Step as CopyStep};
use crate::pages::session::transcript::select::{self as caret, Step};
use crate::pages::session::transcript::selection::Key as SelectionKey;
use crate::pages::session::transcript::{self, find};
use crate::sheets::select::hud::Step as PresetStep;
use crate::widgets::finder::Mode as FindMode;
use crate::widgets::thread_ui::{Input, ThreadUi};

use super::ChatMsg;
use super::bindings::find_selection_key;

use KeyEventResult::{Handled, Ignored};

/// What keeps the banner's keys from the banner (`handle_inline_banner_key`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct BannerBlocked {
    /// A turn runs: the number keys and Esc are the turn's.
    pub running: bool,
    /// The shortcut overlay is open: Esc closes it.
    pub overlay: bool,
    /// Questions wait (the editor is closed) or messages are queued: the edit-queued key is the
    /// chat's before it is the field's (`Shift+Left` would select).
    pub edit: bool,
}

/// What the keys read: one value per build, equal while none of it changed.
#[derive(Clone)]
pub(super) struct Keys {
    /// The composer's node.
    pub node: FocusNode,
    /// The controllers of the thread the page shows.
    pub ui: Rc<ThreadUi>,
    pub keymap: Rc<Keymap>,
    /// Where the page's messages go (`ChatState::update`).
    pub send: Rc<dyn Fn(ChatMsg)>,
    /// The backend banner and the page: what it shows, and its rows' cursor.
    pub banner: BannerGate,
    pub blocked: BannerBlocked,
    /// The backend control shows: its chord (`change_host`, `Ctrl+X b`) is live.
    pub control: bool,
    /// A voice control owns the voice keys: the mute chord is live.
    pub voice: bool,
    /// The pane is one of a workspace's: the workspace's shortcuts are live.
    pub workspace: bool,
}

impl PartialEq for Keys {
    fn eq(&self, other: &Keys) -> bool {
        self.node == other.node
            && Rc::ptr_eq(&self.ui, &other.ui)
            && Rc::ptr_eq(&self.keymap, &other.keymap)
            && Rc::ptr_eq(&self.send, &other.send)
            && self.banner == other.banner
            && self.blocked == other.blocked
            && self.control == other.control
            && self.voice == other.voice
            && self.workspace == other.workspace
    }
}

/// The page's keys before the field, and what they are the page of.
#[derive(Clone, PartialEq)]
pub(super) struct FieldKeys {
    pub keys: Keys,
}

impl_widget!(stateful eq FieldKeys);

impl StatefulWidget for FieldKeys {
    type State = FieldKeysState;

    fn create_state(&self) -> FieldKeysState {
        FieldKeysState {
            node: self.keys.node.clone(),
        }
    }
}

pub(super) struct FieldKeysState {
    node: FocusNode,
}

impl FieldKeysState {
    /// The handler of `keys` on its node; what the keys take from the tree (the pointer, the
    /// clock, the pane's activation) it takes here.
    fn install(&mut self, keys: &Keys, cx: &mut Cx<'_, Self>) {
        self.node = keys.node.clone();
        let page = Page {
            keys: keys.clone(),
            mouse: MouseTracker::of(cx),
            binding: AppBinding::maybe_of(cx),
            activation: Provider::<PaneActivationGuard>::maybe_of(cx, false),
        };
        keys.node
            .set_on_key_event(Some(Rc::new(move |_, key| page.press(key))));
    }
}

impl State for FieldKeysState {
    type Widget = FieldKeys;
    type Msg = ();

    fn init_state(&mut self, w: &FieldKeys, cx: &mut Cx<'_, Self>) {
        self.install(&w.keys, cx);
    }

    fn did_update_widget(&mut self, old: &FieldKeys, w: &FieldKeys, cx: &mut Cx<'_, Self>) {
        if old.keys != w.keys {
            old.keys.node.set_on_key_event(None);
            self.install(&w.keys, cx);
        }
    }

    fn dispose(&mut self) {
        self.node.set_on_key_event(None);
    }

    fn build(&self, _: &FieldKeys, _: &mut Cx<'_, Self>) -> AnyWidget {
        SizedBox::shrink().into()
    }
}

/// Whether Esc-less close keys of a detailed reader are its own: nothing else of the transcript
/// holds the keys (browsing, Find, copy and select modes, a selection, a stop in focus).
pub(super) fn may_close_transcript(ui: &ThreadUi) -> bool {
    ui.modes.detailed()
        && !ui.modes.browsing()
        && ui.input() == Input::Plain
        && !ui.selection.held()
        && !caret::of(&ui.find).extending()
        && !activity_focus::of(&ui.find).focused()
}

/// The handler: `keys` and what it took from the tree.
struct Page {
    keys: Keys,
    mouse: Option<MouseTracker>,
    binding: Option<AppBinding>,
    activation: Option<Rc<PaneActivationGuard>>,
}

impl Page {
    fn press(&self, key: KeyPress) -> KeyEventResult {
        if let Some(activation) = &self.activation {
            activation.fresh(&key);
        }
        let key = &key;
        self.menu(key)
            .or_else(|| self.reader(key))
            .or_else(|| self.chords(key))
            .or_else(|| self.scroll(key))
            .or_else(|| self.empty_composer(key))
            .unwrap_or(Ignored)
    }

    fn send(&self, msg: ChatMsg) {
        (self.keys.send)(msg);
    }

    /// The menu of `/presets` is open: its keys come first, any other key closes it and goes on
    /// to the field (`handle_quick_dial_menu`).
    fn menu(&self, key: &KeyPress) -> Option<KeyEventResult> {
        if !self.keys.banner.quick_menu.get() {
            return None;
        }
        let pressed = PresetStep::of(key);
        if pressed != PresetStep::Hold {
            self.send(ChatMsg::Presets(pressed));
        }
        Some(if pressed.is_taken() { Handled } else { Ignored })
    }

    /// The transcript's own keys, whatever the composer holds: a fold or cell in focus (F4), the
    /// match of Find being read, copy mode, select mode, browsing the prompts, the selection.
    fn reader(&self, key: &KeyPress) -> Option<KeyEventResult> {
        let (ui, keymap) = (&self.keys.ui, &*self.keys.keymap);
        let finder = &ui.find;
        // a fold or a cell in focus: the keys of a list, any other key lets go of it and goes on
        // to the field (`handle_disclosure_key`). They come before Find's while a match is read,
        // and not while its query is edited.
        if finder.mode() != FindMode::Editing
            && !ui.modes.detailed()
            && let Some(step) = activity_focus::of(finder).key(keymap, key)
        {
            return Some(match step {
                ActivityStep::Taken => Handled,
                ActivityStep::Left => Ignored,
            });
        }
        if let Some(step) = find_selection_key(finder, key) {
            self.send(ChatMsg::Selection(step));
            return Some(Handled);
        }
        // a match being read (Find accepted): `Ctrl+P`, `Ctrl+N`, Enter (swallowed), Esc and
        // `Ctrl+C` are Find's (`handle_search_key`)
        if finder.reading()
            && let Some(taken) = find::key(finder.mode(), key)
            && finder.take(taken)
        {
            return Some(Handled);
        }
        // copy mode (`/copy`): its keys are the only ones there are (`handle_copy_mode_key`: a key
        // that is none of its own does nothing)
        let copier = copying::mode_of(finder);
        if copier.active()
            && !finder.active()
            && let Some(step) = copier.key(key)
        {
            match step {
                CopyStep::Moved => {}
                CopyStep::Copy => {
                    // the target is what the area selects: the copy sends it, and the target's
                    // own source where it has one (`copying` keeps it for that copy)
                    copier.copying();
                    self.send(ChatMsg::Selection(SelectionKey::CopyAndFollow));
                    ui.modes.hold(Input::Plain);
                }
                CopyStep::Exit => {
                    copier.end(&ui.selection);
                    if let Some(follow) = copier.reader() {
                        follow.jump_to_latest();
                    }
                    ui.modes.hold(Input::Plain);
                }
                CopyStep::Page(pages) => self.send(ChatMsg::Page(pages)),
            }
            return Some(Handled);
        }
        // select mode: the caret's keys come before the field's, while Find is not asking
        // (`handle_select_mode_key`); a key of the mode ends here, one that is not goes on
        let caret = caret::of(finder);
        if caret.take(keymap, key, &ui.selection, finder, &|step| match step {
            Step::Copy => self.send(ChatMsg::Selection(SelectionKey::Copy)),
            Step::CopyAndFollow => {
                self.send(ChatMsg::Selection(SelectionKey::CopyAndFollow));
                ui.modes.hold(Input::Plain);
            }
            Step::Exit => ui.modes.hold(Input::Plain),
            Step::Moved | Step::Find => {}
        }) {
            return Some(Handled);
        }
        // browsing the prompts: its keys come first, any other key ends it and goes on to the
        // field (a chord of `open_transcript` shows the details with browsing going on: its keys
        // are the leader chords')
        if ui.modes.browsing() {
            let opens = chords_of(keymap, GLOBAL_OPEN_TRANSCRIPT);
            let chord = ui.draft.chord_is_leader()
                || opens.iter().any(|(prefix, _)| prefix.accepts_press(key));
            if !chord {
                match browse::key(keymap, key) {
                    Some(step) => {
                        self.send(ChatMsg::Browse(step));
                        return Some(Handled);
                    }
                    None => self.send(ChatMsg::Browse(Browse::Leave)),
                }
            }
        }
        // The mouse range owns arrows as well as its copy and clear keys while it is held.
        if !finder.active() && caret.extend(key, &ui.selection) {
            return Some(Handled);
        }
        if !caret.active()
            && (ui.selection.held() || caret.extending())
            && let Some(step) = transcript::selection::key(key)
        {
            self.send(ChatMsg::Selection(step));
            return Some(Handled);
        }
        if let Some(mouse) = &self.mouse
            && ui.selection.owns_pointer_point(mouse.presses())
        {
            let step = transcript::selection::key(key);
            if step != Some(SelectionKey::CopyAndFollow) {
                ui.selection.clear_pointer_point();
            }
            if matches!(
                step,
                Some(SelectionKey::CopyAndFollow | SelectionKey::Clear)
            ) {
                return Some(Handled);
            }
        }
        None
    }

    /// The close key of a detailed reader (before the chat's shortcuts; plain Esc still goes
    /// through the editor and the page's Escape ladder), then the leader chords: `change_host`
    /// (`Ctrl+X b`) is live while the backend control shows (`visible_new_backend_control`),
    /// `open_presets` (`Ctrl+X p`) opens the menu of `/presets` where the page is free
    /// (`no_modal_or_popup_active`), `select_transcript` (`Ctrl+X [`) begins select mode; all
    /// work with a draft in the composer.
    fn chords(&self, key: &KeyPress) -> Option<KeyEventResult> {
        let (ui, keymap) = (&self.keys.ui, &*self.keys.keymap);
        let may_close = may_close_transcript(ui);
        if may_close
            && !pressed_fixed(fixed::ESCAPE, key)
            && pressed(keymap, PAGER_CLOSE_TRANSCRIPT, key)
        {
            self.send(ChatMsg::Key(ChatAction::CloseTranscript));
            return Some(Handled);
        }
        if self.keys.workspace
            && let Some(action) = side_pane::single(keymap, key)
        {
            self.send(ChatMsg::Workspace(action));
            return Some(Handled);
        }
        // the chords of the page: the prefix, the key that ends it, what it asks
        let mut chords = Vec::new();
        if self.keys.workspace {
            let panes = side_pane::chords(keymap);
            chords.extend(
                panes
                    .into_iter()
                    .map(|(p, d, a)| (p, d, ChatMsg::Workspace(a))),
            );
        }
        let browsing = ui.modes.browsing();
        let opens = chords_of(keymap, GLOBAL_OPEN_TRANSCRIPT);
        for (live, id, msg) in [
            (
                may_close,
                PAGER_CLOSE_TRANSCRIPT,
                ChatMsg::Key(ChatAction::CloseTranscript),
            ),
            (
                self.keys.voice,
                VOICE_TOGGLE_VOICE_MUTE,
                ChatMsg::Key(ChatAction::VoiceMute),
            ),
            (self.keys.control, GLOBAL_CHANGE_HOST, ChatMsg::Cycle),
            (true, CHAT_OPEN_PRESETS, ChatMsg::Presets(PresetStep::Open)),
            (
                true,
                GLOBAL_SELECT_TRANSCRIPT,
                ChatMsg::Key(ChatAction::Select),
            ),
        ] {
            if live {
                let rows = chords_of(keymap, id).into_iter();
                chords.extend(rows.map(|(prefix, done)| (prefix, done, msg.clone())));
            }
        }
        if browsing {
            let details = ChatMsg::Browse(Browse::Details);
            chords.extend(opens.iter().map(|(p, d)| (*p, *d, details.clone())));
        }
        // The prefix of a leader chord is held in the draft, as the editor chords' first key is
        // (one `KeyChordMatcher::pending`), and never expires (`persistent`). What comes with it
        // held (`KeyChordMatcher::advance`): a completion of the leader's, Esc or the prefix again
        // cancels, a completion of an editor chord of that prefix is the field's, any other key
        // is an ordinary one.
        let draft = &ui.draft;
        let held = draft
            .chord_is_leader()
            .then(|| draft.chord().map(|(first, _)| first))
            .flatten();
        if let Some(first) = held {
            let of_first = |prefix: &rtwk::focus::KeyCombo| prefix.accepts_press(&first);
            if let Some((_, _, msg)) = chords
                .iter()
                .find(|(prefix, done, _)| of_first(prefix) && done.accepts_press(key))
            {
                draft.set_chord(None);
                self.send(msg.clone());
                return Some(Handled);
            }
            if chords
                .iter()
                .any(|(prefix, _, _)| of_first(prefix) && prefix.accepts_press(key))
                || (unmodified(key) && pressed_fixed(fixed::DISMISS, key))
            {
                draft.set_chord(None);
                return Some(Handled);
            }
            // Normal mode and a search in the field read their own keys, not the editor chords
            let own = vim::mode(draft);
            if !own.normal && !own.searching && completes_editor_chord(keymap, &first, key) {
                return Some(Ignored);
            }
            draft.set_chord(None);
            // a key that is not the chord's end is an ordinary one: it ends browsing
            if browsing && !opens.is_empty() {
                self.send(ChatMsg::Browse(Browse::Leave));
            }
        }
        if chords
            .iter()
            .any(|(prefix, _, _)| prefix.accepts_press(key))
        {
            let now = self.binding.as_ref().map(|binding| binding.clock().now());
            draft.set_leader_chord(Some((key.clone(), now.unwrap_or_default())));
            return Some(Handled);
        }
        None
    }

    /// The transcript's pages, and Ctrl+Home, Ctrl+End and their Alt twins, which jump it
    /// wherever the caret is (`JumpTarget::from_key`; the field would move its caret to the
    /// text's ends). A key past them ends a selection that was held.
    fn scroll(&self, key: &KeyPress) -> Option<KeyEventResult> {
        let ui = &self.keys.ui;
        if let Some(pages) = transcript::follow::pager_key(key, &ui.composer) {
            self.send(ChatMsg::Page(pages));
            return Some(Handled);
        }
        let to_top = pressed_fixed(fixed::TRANSCRIPT_TOP, key)
            || pressed_fixed(fixed::TRANSCRIPT_TOP_ALT, key);
        let to_latest = pressed_fixed(fixed::TRANSCRIPT_LATEST, key)
            || pressed_fixed(fixed::TRANSCRIPT_LATEST_ALT, key);
        if to_top || to_latest {
            self.send(if to_top {
                ChatMsg::Beginning
            } else {
                ChatMsg::Latest
            });
            return Some(Handled);
        }
        let caret = caret::of(&ui.find);
        if !ui.find.active() && !caret.active() && (ui.selection.held() || caret.extending()) {
            caret.end_extension();
            ui.selection.controller().clear();
        }
        None
    }

    /// The page's keys of an empty composer: the banner's numbers and Esc, the queue's edit key,
    /// Ctrl+D (the field would take it for delete-forward, which is nothing here), `?` and `←`.
    /// Text in the field, a paste under way (`is_in_paste_burst`) or Ctrl or Alt leave the key to
    /// the field.
    fn empty_composer(&self, key: &KeyPress) -> Option<KeyEventResult> {
        let (ui, keymap) = (&self.keys.ui, &*self.keys.keymap);
        let (banner, blocked) = (&self.keys.banner, self.keys.blocked);
        let empty = ui.composer.text().is_empty();
        let burst = ui.draft.in_burst();
        // no turn running and no modifier (`handle_inline_banner_key`; a popup needs text)
        if empty
            && !burst
            && unmodified(key)
            && let Some(shown) = banner.keys.get().backend
            && !blocked.running
        {
            let keys = banner.keys.get();
            if pressed_fixed(fixed::DISMISS, key) && keys.dismissible && !blocked.overlay {
                self.send(ChatMsg::BannerDismiss(shown));
                return Some(Handled);
            }
            if let Some(row) = key
                .text()
                .and_then(|digit| digit.parse::<usize>().ok())
                .filter(|n| (1..=keys.actions).contains(n))
            {
                banner.options.set(row - 1);
                self.send(ChatMsg::BannerPick(shown, row - 1));
                return Some(Handled);
            }
        }
        // the edit-queued key goes to the questions or the queue before the field's own keys
        // (`handle_question_key`, the queue's pop)
        if blocked.edit && !burst && pressed(keymap, CHAT_EDIT_QUEUED_MESSAGE, key) {
            self.send(ChatMsg::EditQueued);
            return Some(Handled);
        }
        if empty && !burst && pressed_fixed(fixed::QUIT_ON_EMPTY, key) {
            self.send(ChatMsg::CtrlD);
            return Some(Handled);
        }
        if !empty || burst || holds_ctrl_or_alt(key) {
            return Some(Ignored);
        }
        // Normal mode's search keys come first (`wants_vim_search_key`: `?` searches backward)
        if vim::wants_search_key(&ui.draft, keymap, key) {
            return Some(Ignored);
        }
        if pressed_fixed(fixed::OPEN_SHORTCUTS, key) {
            self.send(ChatMsg::Shortcuts);
        } else if pressed_fixed(fixed::OPEN_AGENTS_FROM_LEFT, key)
            // the plain Left only (`key_hint::plain(KeyCode::Left)`): Shift+Left is the edit-queued
            // key when it is bound, and nothing when it is not
            && unmodified(key)
            && vim::agents_key_available(&ui.draft, keymap)
            && !pressed(keymap, CHAT_EDIT_QUEUED_MESSAGE, key)
        {
            self.send(ChatMsg::Agents);
        } else {
            return Some(Ignored);
        }
        Some(Handled)
    }
}
