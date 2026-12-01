//! The composer's history: Up/Down recall and Ctrl+R reverse search (mod.rs: `history`). One
//! [`HistoryController`] per thread's draft holds the walk (core `kit::history`), the search with
//! the draft it will restore, and the search query as a `TextEditingController` (the one source of
//! the footer's field). The widgets are small: [`HistoryKeys`] (an `EditingKeys` layer, on the
//! path only while the keys it answers to exist), [`HistoryLink`] (the file's answers in, its
//! asks out; `ComposerEffects` mounts it) and, in footer.rs, the search row.
//!
//! The draft is the composer's own (`DraftController`, atomic elements, shell `!`, images); the
//! walk only needs it as an entry to save and to show, which is [`Recall`].

use std::cell::RefCell;
use std::rc::Rc;
use std::rc::Weak;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::State;
use rtwk::StatefulWidget;
use rtwk::StatelessWidget;
use rtwk::editing::EditingKeys;
use rtwk::editing::TextEditingController;
use rtwk::focus::FocusNode;
use rtwk::focus::KeyPress;
use rtwk::foundation::ChangeNotifier;
use rtwk::foundation::Listenable;
use rtwk::foundation::VoidCallback;
use rtwk::impl_widget;
use rtwk::provider::Provider;
use rtwk::provider::select;

use codex_tui_core::data::history::Lookup;
use codex_tui_core::data::history::Store;
use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::COMPOSER_HISTORY_SEARCH_NEXT;
use codex_tui_core::keymap::actions::COMPOSER_HISTORY_SEARCH_PREVIOUS;
use codex_tui_core::keymap::actions::VIM_NORMAL_REDO;
use codex_tui_core::keymap::actions::VIM_NORMAL_UNDO;
use codex_tui_core::keymap::fixed::HISTORY_NEXT;
use codex_tui_core::keymap::fixed::HISTORY_PREVIOUS;
use codex_tui_core::keymap::fixed::SEARCH_ACCEPT;
use codex_tui_core::keymap::fixed::SEARCH_CANCEL;
use codex_tui_core::keymap::fixed::SEARCH_CANCEL_BYTE;
use codex_tui_core::kit::history::HistoryEntry;
use codex_tui_core::kit::history::HistorySearch;
use codex_tui_core::kit::history::PromptWalk;
use codex_tui_core::kit::history::Response;
use codex_tui_core::kit::history::SearchPreview;
use codex_tui_core::kit::history::SearchStatus;
use codex_tui_core::kit::history::WalkDirection;
use codex_tui_core::kit::paste::sanitize_paste;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::Shared;
use codex_tui_core::screens::popovers;

use crate::keymap::c0_ctrl_h;
use crate::keymap::keymap;
use crate::keymap::pressed;
use crate::keymap::unmodified;

use super::effects::Asks;

/// What the walk needs of the draft (`DraftController` is it): the draft as an entry, where its
/// caret is in that entry's text (a shell draft's text has its `!`), and the draft rebuilt from
/// an entry, the caret at `caret` or at the end.
pub trait Recall {
    fn entry(&self) -> HistoryEntry;
    fn caret(&self) -> usize;
    fn recall(&self, entry: &HistoryEntry, caret: Option<usize>);

    /// The draft is a shell line: its `!` is the prompt, not in the text.
    fn shell(&self) -> bool {
        false
    }

    /// The draft as `entry()`, `shell()` and `caret()` gave it: literal text that begins with `!`
    /// is no shell line.
    fn put_back(&self, entry: &HistoryEntry, _shell: bool, caret: usize) {
        self.recall(entry, Some(caret));
    }
}

/// The draft a search set aside, which Esc brings back.
#[derive(Clone)]
struct Saved {
    entry: HistoryEntry,
    shell: bool,
    caret: usize,
}

impl Saved {
    fn of(draft: &dyn Recall) -> Saved {
        Saved {
            entry: draft.entry(),
            shell: draft.shell(),
            caret: draft.caret(),
        }
    }

    fn put_back(&self, draft: &dyn Recall) {
        draft.put_back(&self.entry, self.shell, self.caret);
    }
}

/// The search of Ctrl+R: its state in core, and the draft it puts back.
struct Search {
    state: HistorySearch,
    saved: Saved,
}

struct Inner {
    text: TextEditingController,
    /// The draft's field, which the focus returns to when the search ends.
    node: FocusNode,
    draft: Rc<dyn Recall>,
    store: RefCell<Shared<Store>>,
    walk: RefCell<PromptWalk>,
    search: RefCell<Option<Search>>,
    /// What the file is asked for (`Asking` sends the page the lookups).
    asks: Asks,
    /// The query as the footer shows it (a newline is `↵`, a tab `⇥`).
    query: TextEditingController,
    /// The query field's node; it takes the focus when the search opens.
    field: FocusNode,
    changed: ChangeNotifier,
    /// Tells when a match was accepted: the draft is the history's now.
    accepted: ChangeNotifier,
}

/// Up/Down recall and Ctrl+R search of one draft. Clones share it. It tells its listeners (the
/// footer, the layers) that the search or what it waits for moved.
#[derive(Clone)]
pub struct HistoryController(Rc<Inner>);

impl PartialEq for HistoryController {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Listenable for HistoryController {
    fn add_listener(&self, listener: VoidCallback) {
        self.0.changed.add_listener(listener);
    }
    fn remove_listener(&self, listener: &VoidCallback) {
        self.0.changed.remove_listener(listener);
    }
}

impl HistoryController {
    /// The walk over `draft`, whose field edits `text` and has `node`.
    pub fn new(text: TextEditingController, node: FocusNode, draft: impl Recall + 'static) -> Self {
        let inner = Rc::new(Inner {
            text,
            node,
            draft: Rc::new(draft),
            store: RefCell::default(),
            walk: RefCell::default(),
            search: RefCell::default(),
            asks: Asks::default(),
            query: TextEditingController::default(),
            field: FocusNode::new(),
            changed: ChangeNotifier::new(),
            accepted: ChangeNotifier::new(),
        });
        let me: Weak<Inner> = Rc::downgrade(&inner);
        inner.query.listenable().add_listener(Rc::new(move || {
            if let Some(inner) = me.upgrade() {
                HistoryController(inner).query_edited();
            }
        }));
        HistoryController(inner)
    }

    pub fn searching(&self) -> bool {
        self.0.search.borrow().is_some()
    }

    /// Where the search stands (idle without one).
    pub fn status(&self) -> SearchStatus {
        let search = self.0.search.borrow();
        search.as_ref().map(|s| s.state.status).unwrap_or_default()
    }

    pub fn query(&self) -> &TextEditingController {
        &self.0.query
    }

    /// The query field's node.
    pub fn field(&self) -> &FocusNode {
        &self.0.field
    }

    /// A submission or a cleared draft of this session, which Up brings back whole.
    pub fn record(&self, entry: HistoryEntry) {
        self.0.walk.borrow_mut().record_local_submission(entry);
    }

    /// A submission of a replayed transcript (resume), or a message sent for the user without the
    /// composer: kept for Up and Ctrl+R, and the file's copy not offered twice. One the walk holds
    /// already (the page seeds again from the whole list when older turns came) is not added twice.
    pub fn record_replayed(&self, entry: HistoryEntry) {
        let mut walk = self.0.walk.borrow_mut();
        if !walk.local().contains(&entry) {
            walk.record_replayed_submission(entry);
        }
    }

    /// The messages this walk holds, oldest first (what the answers of the async questions copy).
    pub fn local(&self) -> Vec<HistoryEntry> {
        self.0.walk.borrow().local().to_vec()
    }

    /// The walk of Up and Down starts over from the draft as it is.
    pub fn forget_walk(&self) {
        self.0.walk.borrow_mut().reset_navigation();
    }

    /// `edit` on the draft the search kept aside (Esc brings it back), not on the preview shown
    /// in its place; the preview is back after it (`edit_stored_draft`). Without a search it is
    /// `edit` itself.
    pub fn edit_stored(&self, edit: impl FnOnce()) {
        let i = &self.0;
        let Some(mut search) = i.search.borrow_mut().take() else {
            edit();
            return;
        };
        let shown = Saved::of(&*i.draft);
        search.saved.put_back(&*i.draft);
        edit();
        search.saved = Saved::of(&*i.draft);
        *i.search.borrow_mut() = Some(search);
        shown.put_back(&*i.draft);
    }

    /// The history file as the app holds it now. A read the walk waited for may be in it.
    pub fn bind(&self, store: Shared<Store>) {
        *self.0.store.borrow_mut() = store;
        let mut asks = Vec::new();
        let found = {
            let store = self.0.store.borrow();
            self.0.walk.borrow_mut().poll(&store, &mut asks)
        };
        match found {
            Some(Response::Found(entry)) => self.0.draft.recall(&entry, None),
            Some(Response::Search(result)) => {
                let preview = self
                    .0
                    .search
                    .borrow_mut()
                    .as_mut()
                    .map(|s| (s.state.apply(result), s.saved.clone()));
                if let Some((preview, saved)) = preview {
                    self.show(preview, &saved);
                }
            }
            Some(Response::Ignored) | None => {}
        }
        self.ask(asks);
    }

    /// What the walk asks of the history file.
    pub fn asks(&self) -> Asks {
        self.0.asks.clone()
    }

    /// Up (`older`) or Down: the draft shows the entry that way, when the walk answers to the
    /// draft as it is (empty, or the entry the last recall put there with the caret at an end,
    /// no selection). `resting`: Vim Normal's caret rests on the last character, which is the end
    /// of the text for the walk. Answers whether it took the key.
    pub fn walk(&self, older: bool, resting: bool) -> bool {
        let i = &self.0;
        let (entry, mut caret) = (i.draft.entry(), i.draft.caret());
        // the caret at the start of the text is the start of the line, in shell mode before the `!`
        if i.text.selection().extent_offset == 0 {
            caret = 0;
        }
        if resting {
            let text = i.text.text();
            let rests = i.text.buffer().character_start_before(text.len());
            if !text.is_empty() && i.text.selection().extent_offset == rests {
                caret = entry.text.len();
            }
        }
        let store = i.store.borrow().clone();
        let at_ends = i.text.selection().is_collapsed();
        if !at_ends
            || !i
                .walk
                .borrow()
                .should_handle_navigation(&store, &entry.text, caret)
        {
            return false;
        }
        let mut asks = Vec::new();
        let shown = {
            let mut walk = i.walk.borrow_mut();
            match older {
                true => walk.navigate_up(&store, &mut asks),
                false => walk.navigate_down(&store, &mut asks),
            }
        };
        self.ask(asks);
        match shown {
            Some(entry) => {
                i.draft.recall(&entry, None);
                true
            }
            None => false,
        }
    }

    /// Ctrl+R: the draft is saved, the query is empty and nothing is previewed yet.
    pub fn open(&self) {
        let i = &self.0;
        if self.searching() {
            return;
        }
        let saved = Saved::of(&*i.draft);
        i.walk.borrow_mut().reset_search();
        i.query.set_text("");
        *i.search.borrow_mut() = Some(Search {
            state: HistorySearch::new(),
            saved,
        });
        i.changed.notify_listeners();
    }

    /// The next older (Ctrl+R, Up) or newer (Ctrl+S, Down) match.
    pub fn step(&self, direction: WalkDirection) {
        let i = &self.0;
        let mut asks = Vec::new();
        let step = i.search.borrow_mut().as_mut().map(|s| {
            let store = i.store.borrow();
            let mut walk = i.walk.borrow_mut();
            let preview = s.state.step(direction, &mut walk, &store, &mut asks);
            (preview, s.saved.clone())
        });
        self.ask(asks);
        if let Some((preview, saved)) = step {
            self.show(preview, &saved);
        }
    }

    /// Enter: the match shown stays in the draft, to be edited. Nothing else is accepted.
    pub fn accept(&self) {
        if self.status() != SearchStatus::Match {
            return;
        }
        let i = &self.0;
        i.search.borrow_mut().take();
        i.walk.borrow_mut().reset_search();
        self.close();
        i.accepted.notify_listeners();
    }

    /// `listener` is told when a match is accepted (what waited for the draft as it was is
    /// no one's: a clipboard read).
    pub fn on_accept(&self, listener: VoidCallback) {
        self.0.accepted.add_listener(listener);
    }

    /// Esc, Ctrl+C: the draft as it was, the caret where it was, and the walk starts over.
    pub fn cancel(&self) {
        let i = &self.0;
        let Some(search) = i.search.borrow_mut().take() else {
            return;
        };
        i.walk.borrow_mut().reset_navigation();
        search.saved.put_back(&*i.draft);
        self.close();
    }

    /// A key of the query's field: Ctrl+R/Ctrl+S and Up/Down step to the next match, Esc and Ctrl+C
    /// cancel, Enter accepts a match (and is taken either way). The rest is the field's.
    pub fn search_key(&self, keys: &Keymap, key: &KeyPress) -> bool {
        let plain = unmodified(key);
        if pressed(keys, COMPOSER_HISTORY_SEARCH_PREVIOUS, key)
            || (pressed(keys, HISTORY_PREVIOUS, key) && plain)
        {
            self.step(WalkDirection::Older);
        } else if pressed(keys, COMPOSER_HISTORY_SEARCH_NEXT, key)
            || (pressed(keys, HISTORY_NEXT, key) && plain)
        {
            self.step(WalkDirection::Newer);
        } else if pressed(keys, SEARCH_CANCEL, key) || pressed(keys, SEARCH_CANCEL_BYTE, key) {
            self.cancel();
        } else if pressed(keys, SEARCH_ACCEPT, key) && plain {
            self.accept();
        } else if c0_ctrl_h(key).is_some() {
            // Ctrl+H, as a terminal without the kitty protocol sends it, is Backspace
            let query = &self.0.query;
            query.delete_to(
                query
                    .buffer()
                    .character_start_before(query.selection().extent_offset),
            );
        } else {
            return false;
        }
        true
    }

    /// A paste into the query: sanitized, newlines and tabs shown as marks.
    pub fn paste(&self, pasted: &str) {
        let shown: String = sanitize_paste(pasted)
            .chars()
            .map(|c| match c {
                '\n' => '↵',
                '\t' => '⇥',
                c => c,
            })
            .collect();
        self.0.query.insert(&shown);
    }

    /// The query is what the footer shows with the marks turned back into what they stand for.
    fn query_edited(&self) {
        let i = &self.0;
        let query: String = i
            .query
            .text()
            .chars()
            .map(|c| match c {
                '↵' => '\n',
                '⇥' => '\t',
                c => c,
            })
            .collect();
        let mut asks = Vec::new();
        let step = i.search.borrow_mut().as_mut().and_then(|s| {
            if s.state.query == query {
                return None;
            }
            let store = i.store.borrow();
            let mut walk = i.walk.borrow_mut();
            let preview = s.state.set_query(query, &mut walk, &store, &mut asks);
            Some((preview, s.saved.clone()))
        });
        self.ask(asks);
        if let Some((preview, saved)) = step {
            self.show(preview, &saved);
        }
    }

    /// What the draft shows after a search step.
    fn show(&self, preview: SearchPreview, saved: &Saved) {
        match preview {
            SearchPreview::Show(entry) => self.0.draft.recall(&entry, None),
            SearchPreview::Original => saved.put_back(&*self.0.draft),
            SearchPreview::Keep => {}
        }
        self.0.changed.notify_listeners();
    }

    fn ask(&self, asks: Vec<Lookup>) {
        if !asks.is_empty() {
            self.0
                .asks
                .ask(asks.into_iter().map(popovers::Intent::Lookup));
            self.0.changed.notify_listeners();
        }
    }

    /// The search is over: the field goes back to the draft.
    fn close(&self) {
        self.0.query.set_text("");
        self.0.node.request_focus();
        self.0.changed.notify_listeners();
    }
}

/// Ctrl+R opens the search and `move_up`/`move_down` walk the history, on the draft's field. The
/// two ids are the editor's, or Vim Normal's while it is in that mode (the composer says which;
/// none while an operator waits: it leaves this layer out).
#[derive(Clone)]
pub struct HistoryKeys {
    pub history: HistoryController,
    pub move_up: ActionId,
    pub move_down: ActionId,
    /// Vim Normal: its undo and redo keys (Ctrl+R) come before the search's, and the caret rests
    /// on the last character, which counts as the end of the text.
    pub normal: bool,
    pub child: AnyWidget,
}

impl PartialEq for HistoryKeys {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.history.0, &other.history.0)
            && self.move_up == other.move_up
            && self.move_down == other.move_down
            && self.normal == other.normal
            && self.child == other.child
    }
}

impl_widget!(stateless eq HistoryKeys);

impl StatelessWidget for HistoryKeys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let keys = keymap(cx);
        let (history, up, down) = (self.history.clone(), self.move_up, self.move_down);
        let normal = self.normal;
        EditingKeys::new(
            move |_, key, _| {
                if history.searching() {
                    return false;
                }
                let vim_edit = normal
                    && (pressed(&keys, VIM_NORMAL_REDO, key)
                        || pressed(&keys, VIM_NORMAL_UNDO, key));
                if pressed(&keys, COMPOSER_HISTORY_SEARCH_PREVIOUS, key) && !vim_edit {
                    history.open();
                    true
                } else if pressed(&keys, up, key) {
                    history.walk(true, normal)
                } else if pressed(&keys, down, key) {
                    history.walk(false, normal)
                } else {
                    false
                }
            },
            self.child.clone(),
        )
        .controller(self.history.0.text.clone())
        .into()
    }
}

/// The file's end of the history, around the composer: what the store says goes to the walk (what
/// the walk asks of the file leaves through [`HistoryController::asks`], `Asking`). No widget of
/// its own; its child is the composer.
#[derive(Clone)]
pub struct HistoryLink {
    pub history: HistoryController,
    pub child: AnyWidget,
}

impl PartialEq for HistoryLink {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.history.0, &other.history.0) && self.child == other.child
    }
}

impl_widget!(stateful eq HistoryLink);

/// Nothing to keep: the store is read as it moves.
pub struct LinkState;

impl StatefulWidget for HistoryLink {
    type State = LinkState;

    fn create_state(&self) -> LinkState {
        LinkState
    }
}

impl State for LinkState {
    type Widget = HistoryLink;
    type Msg = ();

    fn did_change_dependencies(&mut self, w: &HistoryLink, cx: &mut Cx<'_, Self>) {
        if Provider::<ScreenStates>::maybe_of(cx, false).is_none() {
            return;
        }
        let store = select::<ScreenStates, Shared<Store>, _>(cx, |s| s.popovers.history.clone());
        w.history.bind(store);
    }

    fn build(&self, w: &HistoryLink, _cx: &mut Cx<'_, Self>) -> AnyWidget {
        w.child.clone()
    }
}
