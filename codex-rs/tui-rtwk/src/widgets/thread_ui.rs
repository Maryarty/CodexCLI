//! Per-thread UI controllers (R2, R14): the composer's text controller of
//! each thread and its draft's elements (`widgets::composer_draft`), and the
//! reader of its transcript (`Follow`). They are UI state, never seen by
//! `apply`; `ingest` creates a thread's controllers after the thread appears.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};

use rtwk::editing::TextEditingController;
use rtwk::focus::FocusNode;
use rtwk::foundation::{Listenable, ValueNotifier};
use rtwk::gestures::SelectionAreaController;
use rtwk::scroll::ListController;
use rtwk::{Eid, Key};

use codex_tui_core::ids::ThreadId;
use codex_tui_core::kit::backtrack::{Backtrack, Chosen as Selection, EscStep, Targets};
use codex_tui_core::threads::ItemKey;

use crate::widgets::composer_draft::ComposerDraft;
use crate::widgets::composer_sparkle::SparkleController;
use crate::widgets::finder::Finder;
use crate::widgets::transcript_ui::{
    Activity, CopyMode, DismissedRefusal, FirstPrompt, HeldFind, InlineHistory, Marks,
    QuestionsHold, Select, SelectedRevision, SelectedTool,
};

/// The controllers of one thread.
#[derive(Clone, PartialEq)]
pub struct ThreadUi {
    pub composer: TextEditingController,
    /// Focus node of this thread's composer (shared across solo and workspace panes).
    pub composer_node: FocusNode,
    /// The composer's paste placeholders and kill ring, kept in step with
    /// `composer`'s text.
    pub draft: ComposerDraft,
    /// Where the reader of the transcript is, and what it has not seen.
    pub follow: Follow,
    /// The modes of the transcript reader (detailed policy, browsing prompts, input mode).
    pub modes: Modes,
    /// The composer's sparkle: what the draft did to it, what shows.
    pub sparkle: SparkleController,
    /// What the reader has selected in the transcript (Flutter's `SelectableRegion` controller):
    /// the transcript's selection area is served by it, and the page's keys (copy, Esc) and a
    /// right click read it from outside the area.
    pub selection: TextSelection,
    /// Find over the transcript (F3): its query, its match and the position it came from. Its
    /// mode is the truth of `Input::Find`.
    pub find: Finder,
    /// Disclosed activity cells (`+ Show details`), shared by clicks, F4 and Find.
    pub disclosed: Disclosed,
    /// F4 activity focus controller over turn-detail folds and disclosing cells.
    pub activity: Activity,
    /// Keyboard select mode controller (`leader [`).
    pub select: Select,
    /// Copy mode controller (`/copy`).
    pub copy: CopyMode,
    /// Markdown copy marks for rich selections.
    pub marks: Marks,
    /// Record of rows already committed into inline terminal scrollback.
    pub inline_history: InlineHistory,
    /// Cached first prompt for unnamed workspace tab labels.
    pub first_prompt: FirstPrompt,
    /// Dismissed safety refusal turn id for this thread.
    pub refusal: DismissedRefusal,
    /// Async-questions editor open flag and saved drafts.
    pub questions: QuestionsHold,
    /// Retained thread snapshot while Find highlights a live-tail match.
    pub held_find: HeldFind,
    /// Retained thread snapshot while select mode reads a running tool.
    pub selected_tool: SelectedTool,
    /// Retained thread snapshot while a native selection holds the live tail.
    pub selected_revision: SelectedRevision,
}

/// What the bottom pane shows over the composer (`FooterMode::ShortcutOverlay`, `quick_dial_menu`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overlay {
    #[default]
    None,
    Shortcuts,
    Presets,
}

/// The overlay a thread's bottom pane shows, shared by the widgets that read it and the keys that
/// change it; equal to its clones (by pointer).
#[derive(Clone)]
pub struct OverlayController(Rc<ValueNotifier<Overlay>>);

impl Default for OverlayController {
    fn default() -> Self {
        OverlayController(Rc::new(ValueNotifier::new(Overlay::None)))
    }
}

impl PartialEq for OverlayController {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl OverlayController {
    /// The overlay of the page above (a fresh one, shared with nobody, where no page stands).
    pub fn of<S: 'static>(cx: &mut rtwk::Cx<'_, S>) -> OverlayController {
        rtwk::provider::Provider::<OverlayController>::maybe_of(cx, false)
            .map_or_else(OverlayController::default, |overlay| (*overlay).clone())
    }

    /// What a leaf listens to for the page's overlay to change.
    pub fn listen<S: 'static>(cx: &mut rtwk::Cx<'_, S>) -> Rc<dyn Listenable> {
        Self::of(cx).listenable()
    }

    /// What stands over the composer now.
    pub fn value(&self) -> Overlay {
        self.0.value()
    }

    /// Shows `overlay` (listeners hear a change only).
    pub fn set_value(&self, overlay: Overlay) {
        self.0.set_value(overlay);
    }

    /// What a widget listens to for the overlay to change.
    pub fn listenable(&self) -> Rc<dyn Listenable> {
        self.0.clone()
    }
}

/// What a leaf listens to: the parts it reads, each leaf its own set.
pub fn merged<const N: usize>(parts: [Rc<dyn Listenable>; N]) -> Rc<Rc<dyn Listenable>> {
    Rc::new(<dyn Listenable>::merge(parts.map(Some)))
}

impl Default for ThreadUi {
    fn default() -> Self {
        let disclosed = Disclosed::default();
        let activity = Activity::new(disclosed.clone());
        let marks = Marks::default();
        let select = Select::default();
        let copy = CopyMode::new(marks.clone(), select.ticks());
        ThreadUi {
            composer: TextEditingController::default(),
            composer_node: FocusNode::new(),
            draft: ComposerDraft::default(),
            follow: Follow::default(),
            modes: Modes::default(),
            sparkle: SparkleController::default(),
            selection: TextSelection::default(),
            find: Finder::default(),
            disclosed,
            activity,
            select,
            copy,
            marks,
            inline_history: InlineHistory::default(),
            first_prompt: FirstPrompt::default(),
            refusal: DismissedRefusal::default(),
            questions: QuestionsHold::default(),
            held_find: HeldFind::default(),
            selected_tool: SelectedTool::default(),
            selected_revision: SelectedRevision::default(),
        }
    }
}

impl ThreadUi {
    /// What the leaves that draw the composer's place listen to (what stands there, the overlay
    /// over it, a history search): the overlay, the questions' editor and the draft's flags.
    pub fn stand_listenable<S: 'static>(&self, cx: &mut rtwk::Cx<'_, S>) -> Rc<Rc<dyn Listenable>> {
        merged([
            OverlayController::listen(cx),
            self.questions.listenable(),
            self.draft.flags(),
        ])
    }

    /// The cells of this thread's transcript that disclose details and which of them the reader
    /// opened (`+ Show details`): the controller a tap on a cell's control and a key (F4) both
    /// go through.
    pub fn disclosed(&self) -> Disclosed {
        self.disclosed.clone()
    }

    /// How the transcript takes keys now: Find while it is open (editing the query or reading a
    /// match), else the mode the reader holds (`Modes::input`).
    pub fn input(&self) -> Input {
        if self.find.active() {
            Input::Find
        } else {
            self.modes.input()
        }
    }

    /// The detailed transcript (Ctrl+T) is open with no other mode of the reader on it: its close
    /// key (and Esc) closes it.
    pub fn may_close_transcript(&self) -> bool {
        self.modes.detailed()
            && !self.modes.browsing()
            && self.input() == Input::Plain
            && !self.selection.held()
            && !self.select.extending()
            && !self.activity.focused()
    }
}

/// The activity cells of a transcript that disclose details and which of them are open (Flutter:
/// the `ExpansionTileController` of each tile, held for the thread like its scroll controller).
/// A cell's own `State` cannot be reached from a key; this is, so that a tap on the control, `Enter`
/// and F4 all come to the same fact. A cell is told which it is by its row
/// (`cells::disclosure::tile`); a cell outside one keeps its own flag. Equal to its clones.
#[derive(Clone)]
pub struct Disclosed(Rc<Cells>);

struct Cells {
    open: RefCell<BTreeSet<ItemKey>>,
    /// The cell Find shows its match in: open while the match is there, and in no set of the
    /// reader's (`ExpansionTileController.expand()` of the match, `collapse()` when Find leaves).
    found: RefCell<Option<ItemKey>>,
    /// Details pinned by accepting a Find result into keyboard selection.
    pinned: RefCell<BTreeSet<ItemKey>>,
    /// The cells that have a control, in the order they were first built.
    known: RefCell<Vec<ItemKey>>,
    ticks: Rc<ValueNotifier<u32>>,
}

impl Default for Disclosed {
    fn default() -> Disclosed {
        Disclosed(Rc::new(Cells {
            open: RefCell::default(),
            found: RefCell::default(),
            pinned: RefCell::default(),
            known: RefCell::default(),
            ticks: Rc::new(ValueNotifier::new(0)),
        }))
    }
}

impl PartialEq for Disclosed {
    fn eq(&self, other: &Disclosed) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Disclosed {
    /// Whether the cell of `key` is open: the reader opened it, or Find is showing its match there.
    pub fn is_open(&self, key: &ItemKey) -> bool {
        self.0.open.borrow().contains(key) || self.0.found.borrow().as_ref() == Some(key)
    }

    /// Opens or closes the cell of `key`; the cells hear it when it was not so. A close is the
    /// reader's and wins over what Find opened: the cell stays shut for the match it holds.
    pub fn set(&self, key: &ItemKey, open: bool) {
        let changed = if open {
            self.0.open.borrow_mut().insert(key.clone())
        } else {
            let was_open = self.0.open.borrow_mut().remove(key);
            self.0.pinned.borrow_mut().remove(key);
            let was_found = {
                let mut found = self.0.found.borrow_mut();
                found.as_ref() == Some(key) && found.take().is_some()
            };
            was_open || was_found
        };
        if changed {
            self.tick();
        }
    }

    /// The cell Find shows its match in.
    pub fn found(&self) -> Option<ItemKey> {
        self.0.found.borrow().clone()
    }

    /// Find shows its match in the cell of `key` (`None`: it shows none). The cell is open while it
    /// does, and it is shut again when Find leaves it, the cells the reader opened apart; the
    /// reader's own open and shut are not touched. The cells hear it when it changed.
    pub fn set_found(&self, key: Option<ItemKey>) {
        let changed = *self.0.found.borrow() != key;
        if changed {
            *self.0.found.borrow_mut() = key;
            self.tick();
        }
    }

    /// Keep the matched row visible after Find hands the caret to select mode.
    /// A row that has a cell disclosure also keeps it open.
    pub fn pin(&self, key: &ItemKey, expandable: bool) {
        if self.0.pinned.borrow_mut().insert(key.clone()) {
            if expandable {
                self.set(key, true);
            } else {
                self.tick();
            }
        }
    }

    pub fn pins(&self) -> Vec<ItemKey> {
        self.0.pinned.borrow().iter().cloned().collect()
    }

    fn tick(&self) {
        self.0.ticks.set_value(self.0.ticks.value().wrapping_add(1));
    }

    /// Opens a closed cell and closes an open one; whether it is open now.
    pub fn toggle(&self, key: &ItemKey) -> bool {
        let open = !self.is_open(key);
        self.set(key, open);
        open
    }

    /// A cell says it has a control (`cells::disclosure::disclosing` does, as it builds). Not a
    /// change: nothing is told.
    pub fn note(&self, key: &ItemKey) {
        let mut known = self.0.known.borrow_mut();
        if !known.contains(key) {
            known.push(key.clone());
        }
    }

    /// The cells that have a control, in the order they were first built (a list that knows the
    /// transcript puts them in its own order, as F4's walk needs).
    pub fn known(&self) -> Vec<ItemKey> {
        self.0.known.borrow().clone()
    }

    /// Ticks whenever a cell opens or closes.
    pub fn listenable(&self) -> Rc<ValueNotifier<u32>> {
        self.0.ticks.clone()
    }
}

/// The controller of the transcript's selection, shared by the area it serves, the keys of the
/// page and the footer that hints at them; equal to its own clones. It lives as long as the
/// thread's controllers do (its listener holds it), so the footer can listen to whether
/// something is selected: Flutter's `ValueNotifier<bool>` over `SelectableRegion`'s controller.
#[derive(Clone)]
pub struct TextSelection(Rc<Selected>);

struct Selected {
    controller: SelectionAreaController,
    held: Rc<ValueNotifier<bool>>,
    copy_state: Rc<Cell<CopySelectionState>>,
    pointer_point: Cell<Option<(CopySelectionState, u64)>>,
    /// Whether a click's point is held (its Enter and Esc are the selection's keys).
    point: Rc<ValueNotifier<bool>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CopySelectionState {
    surface: Option<Eid>,
    revision: u64,
    range_started: u64,
}

/// The mounted area and selection revision at the time a copy was asked for.
#[derive(Clone, Debug)]
pub struct SelectionIdentity {
    controller: Weak<Cell<CopySelectionState>>,
    state: CopySelectionState,
}

impl PartialEq for SelectionIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.controller.ptr_eq(&other.controller) && self.state == other.state
    }
}

impl Eq for SelectionIdentity {}

impl SelectionIdentity {
    pub fn belongs_to(&self, surface: Eid) -> bool {
        self.state.surface == Some(surface)
    }
}

impl Default for TextSelection {
    fn default() -> TextSelection {
        let controller = SelectionAreaController::new();
        let held = Rc::new(ValueNotifier::new(false));
        let copy_state = Rc::new(Cell::new(CopySelectionState::default()));
        let (watched, notifier) = (controller.clone(), held.clone());
        let copy = copy_state.clone();
        controller.add_listener(Rc::new(move || {
            let mut state = copy.get();
            state.revision = state.revision.wrapping_add(1);
            let held = watched.has_selection();
            if held && !notifier.value() {
                state.range_started = state.revision;
            }
            copy.set(state);
            notifier.set_value(held);
        }));
        TextSelection(Rc::new(Selected {
            controller,
            held,
            copy_state,
            pointer_point: Cell::new(None),
            point: Rc::new(ValueNotifier::new(false)),
        }))
    }
}

impl TextSelection {
    /// The controller the selection area is given.
    pub fn controller(&self) -> SelectionAreaController {
        self.0.controller.clone()
    }

    /// Whether something is selected.
    pub fn held(&self) -> bool {
        self.0.held.value()
    }

    /// The beginning of the current native range, including one formed after a clear in
    /// the same frame.
    pub fn range_started_at(&self) -> Option<u64> {
        self.held().then(|| self.0.copy_state.get().range_started)
    }

    /// Notifies when something comes to be selected and when nothing is any more.
    pub fn listenable(&self) -> Rc<dyn Listenable> {
        self.0.held.clone()
    }

    /// An area owns this selection while its route and reader are current.
    pub fn set_copy_surface(&self, surface: Eid, current: bool) {
        let mut state = self.0.copy_state.get();
        let owner = if current {
            Some(surface)
        } else {
            state.surface.filter(|owner| *owner != surface)
        };
        if owner != state.surface {
            state.surface = owner;
            state.revision = state.revision.wrapping_add(1);
            self.0.copy_state.set(state);
        }
    }

    /// A new pointer selection or presentation invalidates the old area's clipboard answers.
    pub fn revise_copy_surface(&self, surface: Eid) {
        let mut state = self.0.copy_state.get();
        if state.surface == Some(surface) {
            state.revision = state.revision.wrapping_add(1);
            self.0.copy_state.set(state);
        }
    }

    pub fn copy_identity(&self) -> Option<SelectionIdentity> {
        let state = self.0.copy_state.get();
        state.surface.map(|_| SelectionIdentity {
            controller: Rc::downgrade(&self.0.copy_state),
            state,
        })
    }

    /// A real transcript click holds Enter even before there is a native range.
    pub fn hold_pointer_point(&self, surface: Eid, press: u64) {
        let state = self.0.copy_state.get();
        if state.surface == Some(surface) && !self.held() {
            self.0.pointer_point.set(Some((state, press)));
            self.0.point.set_value(true);
        }
    }

    /// A click's point is held (it may be stale: `owns_pointer_point` says).
    pub fn has_pointer_point(&self) -> bool {
        self.0.point.value()
    }

    /// Notifies when a click's point is held or let go.
    pub fn point_listenable(&self) -> Rc<dyn Listenable> {
        self.0.point.clone()
    }

    pub fn owns_pointer_point(&self, press: u64) -> bool {
        self.0.pointer_point.get() == Some((self.0.copy_state.get(), press))
    }

    pub fn clear_pointer_point(&self) {
        self.0.pointer_point.set(None);
        self.0.point.set_value(false);
    }
}

impl PartialEq for TextSelection {
    fn eq(&self, other: &TextSelection) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SavedPosition {
    Tail,
    Anchor {
        key: Key,
        inset: usize,
        fallback: i64,
    },
    Pixels(i64),
}

impl SavedPosition {
    fn of(follow: &Follow, visible: Option<(Key, usize)>) -> Self {
        if !follow.away() {
            Self::Tail
        } else if let Some((key, inset)) = visible {
            Self::Anchor {
                key,
                inset,
                fallback: follow.pixels(),
            }
        } else {
            Self::Pixels(follow.pixels())
        }
    }
}

#[derive(Default)]
struct PairedPosition {
    other: Option<SavedPosition>,
    entered_gen: u64,
    diverged: bool,
}

/// The mode of one thread's transcript reader, as Flutter's
/// `ValueNotifier<Mode>` a controller owns: whether the detailed transcript
/// is open (Ctrl+T), the backtrack machine of core (primed by the first Esc,
/// which prompt is highlighted; never thread data) and a notifier that ticks
/// when either moves. Whoever draws what depends on the mode listens to
/// `listenable()`; the keys that move it call the methods.
#[derive(Clone)]
pub struct Modes {
    machine: Rc<RefCell<Backtrack>>,
    /// The mode of input the reader holds the transcript in (select, copy).
    input: Rc<Cell<Input>>,
    /// The transcript shows its details (Ctrl+T).
    detailed: Rc<Cell<bool>>,
    /// Whether it showed them when browsing began: browsing shows the plain
    /// transcript, and ending it puts the presentation back
    /// (`remember_browsing_origin`, `set_browsing_details`).
    origin: Rc<Cell<Option<bool>>>,
    /// Last measured top visible row `(key, inset)` when scrolled away from the tail.
    visible_anchor: Rc<RefCell<Option<(Key, usize)>>>,
    /// Where the reader stood before prompt browsing began, restored on cancel.
    browsing_position: Rc<RefCell<Option<SavedPosition>>>,
    /// Independent compact/detailed scroll positions once the reader scrolls in one.
    paired: Rc<RefCell<PairedPosition>>,
    /// Position queued for restoration once the target presentation has laid out.
    pending_restore: Rc<RefCell<Option<(bool, SavedPosition)>>>,
    ticks: Rc<ValueNotifier<u32>>,
}

/// How the transcript takes keys over the chat's: the plain chat, the cursor that selects text
/// (oracle `select_mode`), the picker that copies a block (`copy_mode`), Find (F3: the query's
/// field, then the match being read; `ThreadUi::input` says it while the finder is open). The
/// state each mode keeps is its own (its page or sheet, the finder); this is only which one is
/// held, so that the keys, the footer and the area that selects read the same answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Input {
    #[default]
    Plain,
    Select,
    Copy,
    Find,
}

impl Default for Modes {
    fn default() -> Self {
        Modes {
            machine: Rc::default(),
            input: Rc::default(),
            detailed: Rc::default(),
            origin: Rc::default(),
            visible_anchor: Rc::default(),
            browsing_position: Rc::default(),
            paired: Rc::default(),
            pending_restore: Rc::default(),
            ticks: Rc::new(ValueNotifier::new(0)),
        }
    }
}

impl PartialEq for Modes {
    fn eq(&self, other: &Modes) -> bool {
        Rc::ptr_eq(&self.machine, &other.machine)
    }
}

impl Modes {
    fn moved<R>(&self, f: impl FnOnce(&mut Backtrack) -> R) -> R {
        let result = f(&mut self.machine.borrow_mut());
        self.ticks.set_value(self.ticks.value().wrapping_add(1));
        result
    }

    /// How the transcript takes keys now.
    pub fn input(&self) -> Input {
        self.input.get()
    }

    /// The transcript takes keys as `input` says; leaving a mode is `Input::Plain`.
    pub fn hold(&self, input: Input) {
        if self.input.get() != input {
            self.moved(|_| self.input.set(input));
        }
    }

    /// The first Esc has been pressed: the next starts browsing.
    pub fn primed(&self) -> bool {
        self.machine.borrow().is_primed()
    }

    /// The transcript shows its details.
    pub fn detailed(&self) -> bool {
        self.detailed.get()
    }

    /// Ctrl+T: the details show, or hide. While prompts are browsed it only
    /// changes what the browsed transcript shows (`handle_backtrack_preview_key`).
    pub fn toggle_detailed(&self) {
        if self.browsing() {
            self.moved(|_| self.detailed.set(!self.detailed()));
        } else if self.detailed() {
            self.close();
        } else {
            self.open();
        }
    }

    /// Shows the details (F3 and Ctrl+T), whatever mode the chat was in.
    pub fn open(&self) {
        self.moved(|machine| {
            machine.reset();
            self.origin.set(None);
            self.detailed.set(true);
        });
    }

    /// Back to the chat: no mode, no details (`close_transcript_overlay`).
    pub fn close(&self) {
        self.moved(|machine| {
            machine.reset();
            self.origin.set(None);
            self.input.set(Input::Plain);
            self.detailed.set(false);
        });
    }

    /// Esc in the chat (`handle_backtrack_esc_key`): the first primes, the
    /// second begins browsing the prompts, the newest marked.
    pub fn chat_esc(
        &self,
        thread: Option<&ThreadId>,
        composer_empty: bool,
        targets: Targets,
    ) -> EscStep {
        self.moved(|machine| {
            let step = machine.esc(thread, composer_empty, targets);
            if matches!(step, EscStep::Browse { .. }) {
                self.begin_browsing();
            }
            step
        })
    }

    /// Browsing shows the plain transcript, and remembers how it looked.
    fn begin_browsing(&self) {
        self.origin.set(Some(self.detailed()));
        self.detailed.set(false);
    }

    /// Records the top visible `(key, inset)` measured after layout for resize-safe restore.
    pub fn note_visible(&self, anchor: Option<(Key, usize)>) {
        *self.visible_anchor.borrow_mut() = anchor;
    }

    /// Switches compact <-> detailed (or closes detailed when `close_only`), keeping each
    /// presentation's reading position once the reader scrolls away in one of them.
    pub fn switch_details(&self, follow: &Follow, find_active: bool, close_only: bool) {
        if close_only && (!self.detailed() || self.browsing()) {
            return;
        }
        if self.browsing() || find_active {
            self.toggle_detailed();
            return;
        }
        let visible = self.visible_anchor.borrow().clone();
        let mut paired = self.paired.borrow_mut();
        let scroll_gen = follow.scroll_gen();
        if paired.other.is_some() && scroll_gen != paired.entered_gen {
            paired.diverged = true;
        }
        let next_detailed = !self.detailed();
        if paired.diverged {
            let current = SavedPosition::of(follow, visible);
            let target = paired.other.replace(current);
            paired.entered_gen = scroll_gen;
            drop(paired);
            *self.pending_restore.borrow_mut() = target.map(|position| (next_detailed, position));
            if next_detailed {
                self.open();
            } else {
                self.close();
            }
        } else {
            if paired.other.is_none() {
                paired.other = Some(SavedPosition::of(follow, visible));
            } else {
                paired.other = None;
            }
            paired.entered_gen = scroll_gen;
            drop(paired);
            *self.pending_restore.borrow_mut() = None;
            if next_detailed {
                self.open();
            } else {
                self.close();
            }
        }
    }

    /// Remembers where the reader stood before priming/entering prompt browsing.
    pub fn remember_browsing(&self, follow: &Follow) {
        let visible = self.visible_anchor.borrow().clone();
        *self.browsing_position.borrow_mut() = Some(SavedPosition::of(follow, visible));
    }

    /// Ends prompt browsing and queues restoration of the pre-browsing position once laid out.
    pub fn cancel_browsing(&self, _follow: &Follow) {
        if !self.browsing() {
            return;
        }
        let target_detailed = self.origin.get().unwrap_or_else(|| self.detailed());
        if let Some(saved) = self.browsing_position.borrow_mut().take() {
            *self.pending_restore.borrow_mut() = Some((target_detailed, saved));
        }
        self.leave_browsing();
    }

    /// Takes a queued scroll restoration matching the currently displayed presentation.
    pub fn take_restore(&self, detailed: bool) -> Option<SavedPosition> {
        let mut slot = self.pending_restore.borrow_mut();
        if slot.as_ref().is_some_and(|(target, _)| *target == detailed) {
            slot.take().map(|(_, position)| position)
        } else {
            None
        }
    }

    /// Any other input between the two Escs ends the pair
    /// (`cancel_primed_browsing_for_event`).
    pub fn interrupt(&self) {
        if self.primed() {
            *self.browsing_position.borrow_mut() = None;
            self.moved(Backtrack::interrupt);
        }
    }

    /// Prompts are being browsed.
    pub fn browsing(&self) -> bool {
        matches!(*self.machine.borrow(), Backtrack::Browsing { .. })
    }

    /// The prompt highlighted, the nth from the oldest.
    pub fn selected(&self) -> Option<usize> {
        self.machine.borrow().selected()
    }

    /// Esc on the detailed transcript with an empty composer: browsing
    /// starts (`begin_overlay_backtrack_preview`).
    pub fn esc(&self, thread: Option<&ThreadId>, targets: Targets) -> EscStep {
        self.moved(|machine| {
            if matches!(machine, Backtrack::Browsing { .. }) {
                machine.reset();
                self.end_browsing();
                EscStep::Cancelled
            } else {
                let step = machine.begin_from_detailed(thread, targets);
                if matches!(step, EscStep::Browse { .. }) {
                    self.begin_browsing();
                }
                step
            }
        })
    }

    /// Esc while browsing, or a key that is the composer's: browsing ends and
    /// the transcript is as it was (`cancel_transcript_browsing`).
    pub fn leave_browsing(&self) {
        if self.browsing() {
            self.moved(|machine| {
                machine.reset();
                self.end_browsing();
            });
        }
    }

    fn end_browsing(&self) {
        if let Some(detailed) = self.origin.take() {
            self.detailed.set(detailed);
        }
    }

    /// Left: the next older prompt.
    pub fn older(&self, count: usize) -> Option<usize> {
        self.moved(|machine| machine.older(count))
    }

    /// Right: the next newer prompt.
    pub fn newer(&self, count: usize) -> Option<usize> {
        self.moved(|machine| machine.newer(count))
    }

    /// Enter: the prompt chosen, when there is one.
    pub fn confirm(&self, thread: Option<&ThreadId>, count: usize) -> Option<Selection> {
        self.moved(|machine| machine.confirm(thread, count))
    }

    /// Back to no mode (the sheet closed).
    pub fn reset(&self) {
        self.origin.set(None);
        self.moved(Backtrack::reset);
    }

    /// Notifies when the mode moves.
    pub fn listenable(&self) -> Rc<ValueNotifier<u32>> {
        self.ticks.clone()
    }
}

/// The reader of one thread's transcript (oracle `transcript_view`'s
/// `position`, `tail_visible` and `unseen_activity`): the list's scroll
/// controller, which says whether the last row is in view, and whether the
/// transcript changed at its end while it was not. Flutter's
/// `ScrollController` plus a `ValueNotifier<bool>`; whoever draws what depends
/// on them listens to `listenable()`.
#[derive(Clone)]
pub struct Follow {
    scroll: ListController,
    /// What names the items of `transcript_v2`'s lazy list (visible items, points, jumps): the
    /// list's own controller, apart from the scroll view's `scroll` (rtwk `lazy-window-index`).
    /// When the old `transcript/` goes, `scroll` becomes a plain `ScrollController`.
    list: ListController,
    unseen: Rc<ValueNotifier<bool>>,
    /// A native range holds the revision being read. Clearing the range alone can
    /// leave that reading position behind the live transcript.
    selection: Rc<RefCell<Weak<Selected>>>,
    /// How many times the reader moved the view by a key (a page, a jump), also where the view
    /// stays (a page at the last row).
    moved: Rc<ValueNotifier<u64>>,
    /// Monotonic counter bumped on explicit user scrolls (keys and wheel, never layout settling).
    scroll_gen: Rc<Cell<u64>>,
    /// The reader asked for the first row while older pages are still to come (oracle
    /// `TranscriptHistoryState::LoadingBeginning`): the view holds where it is, each page that
    /// arrives asks for the next, and the last takes the reader to the first row. Any other
    /// move of the view, or the way back to the latest row, ends the wait.
    /// Stores the scroll offset where the wait began so a prior frame's queued notification
    /// does not cancel a wait started in the same input batch.
    beginning: Rc<ValueNotifier<Option<i64>>>,
}

impl Default for Follow {
    fn default() -> Self {
        Follow {
            // keeps to the end of the transcript: offset 0 of the old reverse list, the last row
            // of the new one (`transcript_v2`'s scroll view)
            scroll: ListController::with(0, true),
            list: ListController::new(),
            unseen: Rc::new(ValueNotifier::new(false)),
            selection: Rc::new(RefCell::new(Weak::new())),
            moved: Rc::new(ValueNotifier::new(0)),
            scroll_gen: Rc::new(Cell::new(0)),
            beginning: Rc::new(ValueNotifier::new(None)),
        }
    }
}

impl PartialEq for Follow {
    fn eq(&self, other: &Follow) -> bool {
        self.scroll == other.scroll
            && Rc::ptr_eq(&self.unseen, &other.unseen)
            && Rc::ptr_eq(&self.selection, &other.selection)
            && Rc::ptr_eq(&self.moved, &other.moved)
            && Rc::ptr_eq(&self.scroll_gen, &other.scroll_gen)
            && Rc::ptr_eq(&self.beginning, &other.beginning)
    }
}

impl std::fmt::Debug for Follow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Follow")
            .field("away", &self.away())
            .field("unseen", &self.unseen())
            .finish()
    }
}

impl Follow {
    /// The controller of the transcript's list.
    pub fn scroll(&self) -> ListController {
        self.scroll.clone()
    }

    /// The controller of the transcript's lazy list: the items on screen, their points, the jump to
    /// an item.
    pub fn list(&self) -> ListController {
        self.list.clone()
    }

    /// How many times the reader moved the view by a key.
    pub fn moves(&self) -> u64 {
        self.moved.value()
    }

    /// Notifies when the reader moves the view by a key.
    pub fn moves_listenable(&self) -> Rc<dyn Listenable> {
        self.moved.clone()
    }

    fn moving(&self) {
        self.moved.set_value(self.moved.value() + 1);
        self.note_scroll();
    }

    /// Generation bumped on explicit user scrolls (keys and wheel, never layout settling).
    pub fn scroll_gen(&self) -> u64 {
        self.scroll_gen.get()
    }

    fn note_scroll(&self) {
        self.scroll_gen.set(self.scroll_gen.get().wrapping_add(1));
    }

    /// Records an explicit user scroll notification (wheel / pointer drag) at `pixels`.
    pub fn on_scroll_notification(&self, pixels: i64) {
        if self.beginning.value().is_some_and(|at| at != pixels) {
            self.cancel_beginning();
        }
        self.note_scroll();
    }

    /// Current scroll offset in rows from the newest edge (0 when unattached).
    pub fn pixels(&self) -> i64 {
        self.scroll
            .as_scroll_controller()
            .try_position()
            .ok()
            .map_or(0, |position| position.pixels())
    }

    /// Restores a saved scroll offset from the newest edge without marking a user scroll.
    pub fn restore_pixels(&self, pixels: i64) {
        self.cancel_beginning();
        self.scroll.as_scroll_controller().jump_to(pixels);
    }

    /// The last row is in view (a list not laid out yet, or with no row of
    /// room, follows: `area.is_empty()` in the oracle's `follow_control_label`).
    pub fn at_tail(&self) -> bool {
        let Ok(position) = self.scroll.as_scroll_controller().try_position() else {
            return true;
        };
        if position.viewport_dimension() <= 0 {
            return true;
        }
        if position.reverse() {
            position.pixels() <= 0
        } else {
            position.pixels() >= position.max_scroll_extent()
        }
    }

    /// The reader has paused above the last row or is holding a selection's revision.
    pub fn away(&self) -> bool {
        !self.at_tail() || self.holding_selection()
    }

    /// Offer the jump when the live tail is outside the reader's view.
    pub fn show_latest(&self) -> bool {
        !self.at_tail() || self.unseen()
    }

    pub fn holding_selection(&self) -> bool {
        self.selection.borrow().strong_count() > 0
    }

    /// The range went away, but the reader has not yet requested the live tail.
    pub fn selection_cleared(&self) -> bool {
        self.selection
            .borrow()
            .upgrade()
            .is_some_and(|selection| !selection.held.value())
    }

    pub fn hold_selection(&self, selection: &TextSelection) {
        *self.selection.borrow_mut() = Rc::downgrade(&selection.0);
    }

    /// Release a revision when another reading mode takes over or the history changes.
    pub fn release_selection(&self) {
        let held = self.take_selection();
        if held.is_some() && self.at_tail() {
            self.clear_unseen();
        }
    }

    fn take_selection(&self) -> Option<Rc<Selected>> {
        std::mem::take(&mut *self.selection.borrow_mut()).upgrade()
    }

    /// The reader is away from the last row, or waits for the first one to arrive: the way back
    /// to the latest is offered (`can_return_to_latest`).
    pub fn reading(&self) -> bool {
        self.away() || self.beginning()
    }

    /// The reader waits for the older pages to bring the first row.
    pub fn beginning(&self) -> bool {
        self.beginning.value().is_some()
    }

    /// The reader asks for the first row while older pages are still to come: the view holds.
    pub fn begin(&self) {
        self.beginning.set_value(Some(self.pixels()));
    }

    /// Another move of the view supersedes the wait for the first row; what the pages brought
    /// stays.
    pub fn cancel_beginning(&self) {
        self.beginning.set_value(None);
    }

    /// The last page came: to the first row.
    pub fn finish_beginning(&self) {
        self.cancel_beginning();
        self.jump_to_first();
    }

    /// The transcript changed at its end while the reader was away.
    pub fn unseen(&self) -> bool {
        self.unseen.value() && self.away()
    }

    /// The end of the transcript changed: a reader that is away has news.
    pub fn note_activity(&self) {
        if self.away() {
            self.unseen.set_value(true);
        }
    }

    /// The reader is at the end: it has seen what there is.
    pub fn clear_unseen(&self) {
        self.unseen.set_value(false);
    }

    /// Back to the last row.
    pub fn jump_to_latest(&self) {
        self.cancel_beginning();
        if let Some(selection) = self.take_selection() {
            selection.controller.clear();
        }
        self.moving();
        let controller = self.scroll.as_scroll_controller();
        let reverse = controller
            .try_position()
            .map(|position| position.reverse())
            .unwrap_or(true);
        controller.jump_to(if reverse { 0 } else { i64::MAX });
        self.clear_unseen();
    }

    /// To the first row (`jump_top`).
    pub fn jump_to_first(&self) {
        self.cancel_beginning();
        self.moving();
        let controller = self.scroll.as_scroll_controller();
        let reverse = controller
            .try_position()
            .map(|position| position.reverse())
            .unwrap_or(true);
        controller.jump_to(if reverse { i64::MAX } else { 0 });
    }

    /// Half the rows in view, rounded up, towards the last row (a negative
    /// count: towards the first) (`ctrl-d`, `ctrl-u`).
    pub fn half_page(&self, pages: i64) {
        let Ok(position) = self.scroll.as_scroll_controller().try_position() else {
            return;
        };
        let half = position.viewport_dimension().saturating_add(1) / 2;
        self.scroll_by(pages.saturating_mul(half.max(1)));
    }

    /// `rows` towards the last row (a negative count towards the first).
    pub fn scroll_by(&self, rows: i64) {
        if rows > 0 && self.selection_cleared() && self.at_tail() {
            self.jump_to_latest();
            return;
        }
        self.cancel_beginning();
        self.moving();
        let controller = self.scroll.as_scroll_controller();
        let Ok(position) = controller.try_position() else {
            return;
        };
        // a reverse list counts its offset from its end
        let rows = if position.reverse() { -rows } else { rows };
        controller.jump_to(position.pixels().saturating_add(rows));
    }

    /// A page towards the last row, less the one row kept in view (a negative
    /// count: towards the first).
    pub fn page(&self, pages: i64) {
        let Ok(position) = self.scroll.as_scroll_controller().try_position() else {
            return;
        };
        self.scroll_by(pages.saturating_mul((position.viewport_dimension() - 1).max(1)));
    }

    /// Notifies when the reader moves, the content changes or the news does.
    pub fn listenable(&self) -> Rc<dyn Listenable> {
        let scroll: Rc<dyn Listenable> = Rc::new(self.scroll.as_scroll_controller().clone());
        let unseen: Rc<dyn Listenable> = self.unseen.clone();
        let moved: Rc<dyn Listenable> = self.moved.clone();
        let beginning: Rc<dyn Listenable> = self.beginning.clone();
        <dyn Listenable>::merge([Some(scroll), Some(unseen), Some(moved), Some(beginning)])
    }
}

/// The controllers of every thread, and of the blank "no thread yet" one.
#[derive(Clone, Default)]
pub struct ThreadUiMap {
    blank: Rc<ThreadUi>,
    threads: BTreeMap<ThreadId, Rc<ThreadUi>>,
}

impl ThreadUiMap {
    /// The controllers of `thread`, or the blank ones.
    pub fn get(&self, thread: Option<&ThreadId>) -> Rc<ThreadUi> {
        thread
            .and_then(|id| self.threads.get(id))
            .cloned()
            .unwrap_or_else(|| self.blank.clone())
    }

    /// Makes the controllers of `thread` if it has none. The draft typed
    /// before the thread existed moves to the first one. With `vim_default`
    /// (`tui.vim_mode_default`) a new draft is edited modally, in Insert mode.
    pub fn ensure(&mut self, thread: &ThreadId, vim_default: bool) {
        if self.threads.contains_key(thread) {
            return;
        }
        let ui = if self.threads.is_empty() {
            std::mem::take(&mut self.blank)
        } else {
            Rc::new(ThreadUi::default())
        };
        if vim_default && !ui.draft.vim_enabled() {
            ui.draft.start_in_vim_insert(&ui.composer);
        }
        self.threads.insert(thread.clone(), ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_of_input_is_held_until_the_transcript_closes() {
        let modes = Modes::default();
        assert_eq!(modes.input(), Input::Plain);
        let ticks = modes.listenable().value();
        modes.hold(Input::Select);
        assert_eq!(modes.input(), Input::Select);
        assert_ne!(modes.listenable().value(), ticks);
        // holding the same mode again is no news
        let ticks = modes.listenable().value();
        modes.hold(Input::Select);
        assert_eq!(modes.listenable().value(), ticks);
        modes.close();
        assert_eq!(modes.input(), Input::Plain);
    }

    #[test]
    fn a_thread_holds_the_controllers_of_its_modes_and_drops_them_with_it() {
        let (one, other) = (ThreadUi::default(), ThreadUi::default());
        assert!(one.select == one.clone().select);
        assert!(one.copy == one.clone().copy);
        assert!(one.activity == one.clone().activity);
        assert!(one.disclosed == one.clone().disclosed);
        assert!(one.marks == one.clone().marks);
        assert!(one.inline_history == one.clone().inline_history);
        assert!(one.first_prompt == one.clone().first_prompt);
        assert!(one.refusal == one.clone().refusal);
        // another thread has its own independent handles
        assert!(one.select != other.select);
        assert!(one.copy != other.copy);
        assert!(one.activity != other.activity);
        assert!(one.disclosed != other.disclosed);
        // the controller goes with the thread
        let weak = Rc::downgrade(&one.first_prompt.0);
        drop(one);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn the_selection_tells_whether_something_is_selected() {
        let selection = TextSelection::default();
        assert!(!selection.held());
        assert!(selection == selection.clone());
        assert!(selection != TextSelection::default());
    }
}
