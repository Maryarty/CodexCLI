//! Per-thread UI controllers (R2, R14): the composer's controllers of each thread
//! (`ComposerControllers`), the reader of its transcript (`Follow`) and the mode it is read in
//! (`Modes`). They are UI state, never seen by `apply`; `ingest` creates a thread's controllers
//! after the thread appears. The transcript's own modes (Find, select, copy, F4) are
//! `transcript::TranscriptModes`, the thread's too (`reader`): the page gives them to its tree
//! by a `Provider`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use rtwk::{GlobalKey, Key};
use rtwk::foundation::{ChangeNotifier, Listenable, ValueNotifier};
use rtwk::scroll::{ListController, ScrollController};

use codex_tui_core::ids::ThreadId;
use codex_tui_core::kit::backtrack::{Backtrack, Chosen as Selection, EscStep, Targets};

use super::composer::ComposerControllers;
use super::transcript::TranscriptModes;
use super::transcript::copy::CopyWish;
use super::transcript::inline::Presented;
use super::transcript_ui::{FirstPrompt, QuestionsHold};
use crate::l10n::Lang;
use crate::sheets::dialogs::ShortcutView;
use crate::widgets::composer_sparkle::SparkleController;

/// The controllers of one thread.
#[derive(Clone, PartialEq)]
pub struct ThreadUi {
    /// The composer's controllers, one per concern (a draft survives a thread switch).
    pub composer: ComposerControllers,
    /// Where the reader of the transcript is, and what it has not seen.
    pub follow: Follow,
    /// The mode the transcript is read in (details, browsing the prompts).
    pub modes: Modes,
    /// The controllers of the reader's modes: Find, select, copy, F4, the selection.
    pub reader: TranscriptModes,
    /// The composer's sparkle: what the draft did to it, what shows.
    pub sparkle: SparkleController,
    /// Cached first prompt for unnamed workspace tab labels.
    pub first_prompt: FirstPrompt,
    /// Async-questions editor open flag and saved drafts.
    pub questions: QuestionsHold,
    /// `/copy` on this transcript: the page's copy mode takes it.
    pub copy_wish: CopyWish,
    /// Inline, how far the terminal's history has this thread's rows.
    pub presented: Presented,
}

/// What the bottom pane shows over the composer (`FooterMode::ShortcutOverlay`, `quick_dial_menu`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overlay {
    #[default]
    None,
    Shortcuts(ShortcutView),
    Presets,
}

impl Overlay {
    pub const fn is_shortcuts(self) -> bool {
        matches!(self, Overlay::Shortcuts(_))
    }

    pub const fn shortcut_view(self) -> Option<ShortcutView> {
        match self {
            Overlay::Shortcuts(view) => Some(view),
            _ => None,
        }
    }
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
        ThreadUi::new(Lang::default())
    }
}

impl ThreadUi {
    /// The controllers of an empty thread, the draft's words in `lang`.
    pub fn new(lang: Lang) -> ThreadUi {
        let composer = ComposerControllers::new(lang);
        let follow = Follow::default();
        ThreadUi {
            reader: TranscriptModes::new(composer.node.clone()),
            composer,
            modes: Modes::new(follow.clone()),
            follow,
            sparkle: SparkleController::default(),
            first_prompt: FirstPrompt::default(),
            questions: QuestionsHold::default(),
            copy_wish: CopyWish::default(),
            presented: Presented::default(),
        }
    }

    /// What the leaves that draw the composer's place listen to (what stands there, the overlay
    /// over it, a history search, a startup draft that waits): the overlay, the questions' editor
    /// and the draft's flags.
    pub fn stand_listenable<S: 'static>(&self, cx: &mut rtwk::Cx<'_, S>) -> Rc<Rc<dyn Listenable>> {
        merged([
            OverlayController::listen(cx),
            self.questions.listenable(),
            self.draft_flags(),
        ])
    }

    /// A history search (Ctrl+R) stands over the draft.
    pub fn searching(&self) -> bool {
        self.composer.history.searching()
    }

    /// What a leaf that tells a search from none listens to.
    pub fn search_listenable(&self) -> Rc<dyn Listenable> {
        Rc::new(self.composer.history.clone())
    }

    /// What a leaf that reads the draft's flags (shell mode, a confirmed startup, a search over
    /// it) listens to: the draft and the history.
    pub fn draft_flags(&self) -> Rc<dyn Listenable> {
        let parts: [Rc<dyn Listenable>; 2] = [
            Rc::new(self.composer.draft.clone()),
            Rc::new(self.composer.history.clone()),
        ];
        Rc::new(<dyn Listenable>::merge(parts.map(Some)))
    }
}

/// Where the reader is in the transcript.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// At the last row: it follows what comes.
    Tail,
    /// The first row in view is the list's item `item`, `rows` of its rows above the window.
    At { item: usize, rows: usize },
}

/// Where the reader stood in a presentation it left: the row (by its key, which an older page or
/// a new entry does not move) first in the window and how many of its rows were above it.
#[derive(Clone, Debug, PartialEq)]
pub struct Parked {
    pub row: Key,
    pub rows: usize,
}

/// Where the transcript list should land after switching presentations (`old.detailed != w.detailed`).
#[derive(Clone, Debug, PartialEq)]
pub enum SwitchTarget {
    /// Prompt browsing is active and positions its marked prompt itself.
    Browsing,
    /// Browsing ended and restored the origin presentation's reading position.
    Restore(Reading),
    /// Normal switch between plain and detailed presentations: resume the other's parked row.
    Parked(Option<Parked>),
}

#[derive(Default)]
enum PresentationReturn {
    #[default]
    Park,
    Restore(Reading),
}

/// The mode of one thread's transcript reader, as Flutter's `ChangeNotifier` a controller owns:
/// whether the detailed transcript is open (Ctrl+T), the backtrack machine of core (primed by the
/// first Esc, which prompt is highlighted; never thread data), and parked positions per
/// presentation. Whoever draws what depends on the mode listens to `listenable()`; the keys that
/// move it call the methods.
#[derive(Clone)]
pub struct Modes(Rc<ModesInner>);

#[derive(Default)]
struct ModesData {
    machine: Backtrack,
    /// The transcript shows its details (Ctrl+T).
    detailed: bool,
    /// Whether it showed them when browsing began: browsing shows the plain transcript, and
    /// ending it puts the presentation back.
    origin: Option<bool>,
    /// Where the reader stood in each presentation, the plain one and the details, when it left
    /// it (none: at the last row): the oracle's overlay is a view of its own over a chat that
    /// stays where it was. The reader's rows own the entries (`switch_presentation`).
    parked: [Option<Parked>; 2],
    /// Where the reader stood when `Rows` unmounted (e.g. switching threads), tagged with
    /// `Follow::moves()` so programmatic jumps while unmounted supersede it.
    unmounted: Option<(u64, Reading)>,
    /// Where the reader stood before the first Esc: browsing ends where it began.
    before: Option<Reading>,
    /// Explicit return transition when leaving browsing flips `detailed` back to `origin`.
    pending_return: PresentationReturn,
}

impl ModesData {
    /// Browsing shows the plain transcript, and remembers how it looked.
    fn begin_browsing(&mut self) {
        self.origin = Some(self.detailed);
        self.detailed = false;
        self.pending_return = PresentationReturn::Park;
    }

    /// Restores the presentation browsing began in and returns any reading position to resume
    /// immediately (when staying in the same presentation).
    fn end_browsing(&mut self) -> Option<Reading> {
        let was_detailed = self.detailed;
        if let Some(detailed) = self.origin.take() {
            self.detailed = detailed;
        }
        let reading = self.before.take()?;
        if self.detailed != was_detailed {
            self.pending_return = PresentationReturn::Restore(reading);
            None
        } else {
            self.pending_return = PresentationReturn::Park;
            Some(reading)
        }
    }
}

struct ModesInner {
    /// The reader of the transcript whose presentations these are.
    follow: Follow,
    state: RefCell<ModesData>,
    changed: Rc<ChangeNotifier>,
}

impl PartialEq for Modes {
    fn eq(&self, other: &Modes) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Modes {
    /// The modes of the reader `follow`: no mode, the plain transcript.
    pub fn new(follow: Follow) -> Modes {
        Modes(Rc::new(ModesInner {
            follow,
            state: RefCell::default(),
            changed: Rc::new(ChangeNotifier::new()),
        }))
    }

    /// Transitions parked state when `Rows` switches presentations (`old.detailed != w.detailed`)
    /// and returns where the new presentation should land.
    pub fn switch_presentation(&self, was: bool, left: Option<Parked>) -> SwitchTarget {
        let mut state = self.0.state.borrow_mut();
        if let PresentationReturn::Restore(reading) =
            std::mem::replace(&mut state.pending_return, PresentationReturn::Park)
        {
            return SwitchTarget::Restore(reading);
        }
        if matches!(state.machine, Backtrack::Browsing { .. }) {
            return SwitchTarget::Browsing;
        }
        let there = state.parked[usize::from(!was)].take();
        state.parked[usize::from(was)] = left;
        SwitchTarget::Parked(there)
    }

    /// Saves the reading position on unmount of `Rows`, tagged with `moves` (`Follow::moves()`).
    pub fn park_unmounted(&self, moves: u64, reading: Reading) {
        self.0.state.borrow_mut().unmounted = Some((moves, reading));
    }

    /// Takes the unmounted reading position if no programmatic scroll happened since it was parked.
    pub fn take_unmounted(&self, moves: u64) -> Option<Reading> {
        let (saved_moves, reading) = self.0.state.borrow_mut().unmounted.take()?;
        (saved_moves == moves).then_some(reading)
    }

    fn moved<R>(&self, f: impl FnOnce(&mut ModesData) -> R) -> R {
        let result = f(&mut self.0.state.borrow_mut());
        self.0.changed.notify_listeners();
        result
    }

    /// The first Esc has been pressed: the next starts browsing.
    pub fn primed(&self) -> bool {
        self.0.state.borrow().machine.is_primed()
    }

    /// The transcript shows its details.
    pub fn detailed(&self) -> bool {
        self.0.state.borrow().detailed
    }

    /// Ctrl+T: the details show, or hide. While prompts are browsed it only changes what the
    /// browsed transcript shows (`handle_backtrack_preview_key`).
    pub fn toggle_detailed(&self) {
        if self.browsing() {
            self.moved(|state| state.detailed = !state.detailed);
        } else if self.detailed() {
            self.close();
        } else {
            self.open();
        }
    }

    /// Shows the details (F3 and Ctrl+T), whatever mode the chat was in.
    pub fn open(&self) {
        self.moved(|state| {
            state.machine.reset();
            state.origin = None;
            state.before = None;
            state.pending_return = PresentationReturn::Park;
            state.detailed = true;
        });
    }

    /// Back to the chat: no details (`close_transcript_overlay`).
    pub fn close(&self) {
        self.moved(|state| {
            state.machine.reset();
            state.origin = None;
            state.before = None;
            state.pending_return = PresentationReturn::Park;
            state.detailed = false;
        });
    }

    /// Esc in the chat (`handle_backtrack_esc_key`): the first primes, the second begins browsing
    /// the prompts, the newest marked.
    pub fn chat_esc(
        &self,
        thread: Option<&ThreadId>,
        composer_empty: bool,
        targets: Targets,
    ) -> EscStep {
        let reading = self.0.follow.place();
        self.moved(|state| {
            let step = state.machine.esc(thread, composer_empty, targets);
            match step {
                EscStep::Primed { .. } => state.before = Some(reading),
                EscStep::Browse { .. } => state.begin_browsing(),
                _ => {}
            }
            step
        })
    }

    /// Any other input between the two Escs ends the pair (`cancel_primed_browsing_for_event`).
    pub fn interrupt(&self) {
        if self.primed() {
            self.moved(|state| {
                state.before = None;
                state.machine.interrupt();
            });
        }
    }

    /// Prompts are being browsed.
    pub fn browsing(&self) -> bool {
        matches!(self.0.state.borrow().machine, Backtrack::Browsing { .. })
    }

    /// The prompt highlighted, the nth from the oldest.
    pub fn selected(&self) -> Option<usize> {
        self.0.state.borrow().machine.selected()
    }

    /// Esc on the detailed transcript with an empty composer: browsing starts
    /// (`begin_overlay_backtrack_preview`).
    pub fn esc(&self, thread: Option<&ThreadId>, targets: Targets) -> EscStep {
        let reading = self.0.follow.place();
        let (step, resume) = {
            let mut state = self.0.state.borrow_mut();
            if matches!(state.machine, Backtrack::Browsing { .. }) {
                state.machine.reset();
                (EscStep::Cancelled, state.end_browsing())
            } else {
                let step = state.machine.begin_from_detailed(thread, targets);
                if matches!(step, EscStep::Browse { .. }) {
                    state.before = Some(reading);
                    state.begin_browsing();
                }
                (step, None)
            }
        };
        if let Some(reading) = resume {
            self.0.follow.resume(reading);
        }
        self.0.changed.notify_listeners();
        step
    }

    /// Esc while browsing, or a key that is the composer's: browsing ends and the transcript is as
    /// it was (`cancel_transcript_browsing`).
    pub fn leave_browsing(&self) {
        let resume = {
            let mut state = self.0.state.borrow_mut();
            if !matches!(state.machine, Backtrack::Browsing { .. }) {
                return;
            }
            state.machine.reset();
            state.end_browsing()
        };
        if let Some(reading) = resume {
            self.0.follow.resume(reading);
        }
        self.0.changed.notify_listeners();
    }

    /// Left: the next older prompt.
    pub fn older(&self, count: usize) -> Option<usize> {
        self.moved(|state| state.machine.older(count))
    }

    /// Right: the next newer prompt.
    pub fn newer(&self, count: usize) -> Option<usize> {
        self.moved(|state| state.machine.newer(count))
    }

    /// Enter: the prompt chosen, when there is one.
    pub fn confirm(&self, thread: Option<&ThreadId>, count: usize) -> Option<Selection> {
        self.moved(|state| state.machine.confirm(thread, count))
    }

    /// Back to no mode (the sheet closed).
    pub fn reset(&self) {
        self.moved(|state| {
            state.origin = None;
            state.before = None;
            state.pending_return = PresentationReturn::Park;
            state.machine.reset();
        });
    }

    /// Notifies when the mode moves.
    pub fn listenable(&self) -> Rc<ChangeNotifier> {
        self.0.changed.clone()
    }
}

/// The reader of one thread's transcript (oracle `transcript_view`'s `position`, `tail_visible`
/// and `unseen_activity`): the scroll controller, which says whether the last row is in view, the
/// list's own controller, which names the items, and whether the transcript changed at its end
/// while it was not. Flutter's `ScrollController` plus a `ValueNotifier<bool>`; whoever draws what
/// depends on them listens to `listenable()`.
#[derive(Clone)]
pub struct Follow {
    /// The scroll view's: it keeps to the end.
    scroll: ScrollController,
    /// Stable identity of the scroll view across `WheelPolicy` changes and for viewport queries.
    scroll_key: GlobalKey,
    /// What names the items of the lazy list (visible items, points, jumps): the list's own
    /// controller, apart from the scroll view's.
    list: ListController,
    unseen: Rc<ValueNotifier<bool>>,
    /// How many times the reader moved the view by a key (a page, a jump), also where the view
    /// stays (a page at the last row).
    moved: Rc<ValueNotifier<u64>>,
    /// The reader asked for the first row while older pages are still to come (oracle
    /// `TranscriptHistoryState::LoadingBeginning`): the view holds where it is, each page that
    /// arrives asks for the next, and the last takes the reader to the first row. Any other move
    /// of the view (a key, the wheel), or the way back to the latest row, ends the wait. The wait
    /// is at that many rows above the last row: a page that joins above moves the offset and not
    /// the view, nor that distance.
    beginning: Rc<ValueNotifier<Option<i64>>>,
    /// The last row the reader holds (oracle `held_reading`): a range was selected at the end, and
    /// the rows the thread brings after it stay out of the list until the reader goes to the end
    /// (the control, a key, the wheel, a submit). Clearing the range does not end it.
    held: Rc<ValueNotifier<Option<Key>>>,
}

impl Default for Follow {
    fn default() -> Self {
        Follow {
            scroll: ScrollController::with(0, true),
            scroll_key: GlobalKey::new(),
            list: ListController::new(),
            unseen: Rc::new(ValueNotifier::new(false)),
            moved: Rc::new(ValueNotifier::new(0)),
            beginning: Rc::new(ValueNotifier::new(None)),
            held: Rc::new(ValueNotifier::new(None)),
        }
    }
}

impl PartialEq for Follow {
    fn eq(&self, other: &Follow) -> bool {
        self.scroll == other.scroll
            && Rc::ptr_eq(&self.unseen, &other.unseen)
            && Rc::ptr_eq(&self.moved, &other.moved)
            && Rc::ptr_eq(&self.beginning, &other.beginning)
            && Rc::ptr_eq(&self.held, &other.held)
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
    /// The controller of the transcript's scroll view.
    pub fn scroll(&self) -> ScrollController {
        self.scroll.clone()
    }

    /// The stable `GlobalKey` of the transcript's scroll view.
    pub fn scroll_key(&self) -> GlobalKey {
        self.scroll_key.clone()
    }

    /// The controller of the transcript's lazy list: the items on screen, their points, the jump
    /// to an item.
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
    }

    /// The view is `below` rows above the last row, after a move: not where a wait for the first
    /// row waits, so the reader moved it (the wheel; a page joining above moves the offset, not
    /// this).
    pub fn viewed(&self, below: i64) {
        if self.beginning.with(|at| at.is_some_and(|at| at != below)) {
            self.cancel_beginning();
        }
    }

    /// The wheel (or a key) went past the last row: past the last of the rows held it goes on to
    /// the rows after them (the oracle's overscroll).
    pub fn overscrolled(&self) {
        if self.holding() && self.at_tail() {
            self.jump_to_latest();
        }
    }

    /// How many rows above the last row the view is.
    fn below(&self) -> i64 {
        self.scroll.try_position().ok().map_or(0, |position| {
            position
                .max_scroll_extent()
                .saturating_sub(position.pixels())
        })
    }

    /// The rows the reader holds end at `last`: what the thread brings after it waits.
    pub fn hold(&self, last: Key) {
        self.held.set_value(Some(last));
    }

    /// Whether rows are held.
    pub fn holding(&self) -> bool {
        self.held.with(Option::is_some)
    }

    /// The last row held, if rows are.
    pub fn held(&self) -> Option<Key> {
        self.held.with(Clone::clone)
    }

    /// The reader goes on to the rows that came after the held ones.
    pub fn release(&self) {
        if self.holding() {
            self.held.set_value(None);
        }
    }

    /// Notifies when rows are held or let go.
    pub fn held_listenable(&self) -> Rc<ValueNotifier<Option<Key>>> {
        self.held.clone()
    }

    /// Current scroll offset in rows from the first row (0 when unattached).
    pub fn pixels(&self) -> i64 {
        self.scroll
            .try_position()
            .ok()
            .map_or(0, |position| position.pixels())
    }

    /// Where the reader is.
    pub fn place(&self) -> Reading {
        let seen = self.away().then(|| self.list.visible_items()).flatten();
        seen.map_or(Reading::Tail, |seen| Reading::At {
            item: seen.first,
            rows: usize::try_from(seen.first_rows_above).unwrap_or(0),
        })
    }

    /// The reader goes back to `reading`, as the list is next laid out.
    pub fn resume(&self, reading: Reading) {
        match reading {
            Reading::Tail => self.jump_to_latest(),
            Reading::At { item, rows } => {
                self.cancel_beginning();
                self.moving();
                // off the end first: a jump to the latest still waiting for the next layout
                // would stick the list to its end over the row asked for
                self.scroll.jump_to(0);
                self.list.jump_to_index_rows(item, rows);
            }
        }
    }

    /// The last row is in view (a list not laid out yet, or with no row of room, follows:
    /// `area.is_empty()` in the oracle's `follow_control_label`).
    pub fn at_tail(&self) -> bool {
        let Ok(position) = self.scroll.try_position() else {
            return true;
        };
        position.viewport_dimension() <= 0 || position.pixels() >= position.max_scroll_extent()
    }

    /// The reader has paused above the last row, or at the last of the rows held.
    pub fn away(&self) -> bool {
        !self.at_tail() || self.holding()
    }

    /// Offer the jump when the live tail is outside the reader's view.
    pub fn show_latest(&self) -> bool {
        !self.at_tail() || self.unseen()
    }

    /// The reader is away from the last row, or waits for the first one to arrive: the way back
    /// to the latest is offered (`can_return_to_latest`).
    pub fn reading(&self) -> bool {
        self.away() || self.beginning()
    }

    /// The reader waits for the older pages to bring the first row.
    pub fn beginning(&self) -> bool {
        self.beginning.with(Option::is_some)
    }

    /// The reader asks for the first row while older pages are still to come: the view holds.
    pub fn begin(&self) {
        self.beginning.set_value(Some(self.below()));
    }

    /// Another move of the view supersedes the wait for the first row; what the pages brought
    /// stays.
    pub fn cancel_beginning(&self) {
        if self.beginning() {
            self.beginning.set_value(None);
        }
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
        self.release();
        self.moving();
        self.scroll.jump_to(i64::MAX);
        self.clear_unseen();
    }

    /// To the first row (`jump_top`).
    pub fn jump_to_first(&self) {
        self.cancel_beginning();
        self.moving();
        self.scroll.jump_to(0);
        self.list.jump_to_index(0);
    }

    /// Half the rows in view, rounded up, towards the last row (a negative count: towards the
    /// first) (`ctrl-d`, `ctrl-u`).
    pub fn half_page(&self, pages: i64) {
        let Ok(position) = self.scroll.try_position() else {
            return;
        };
        let half = position.viewport_dimension().saturating_add(1) / 2;
        self.scroll_by(pages.saturating_mul(half.max(1)));
    }

    /// `rows` towards the last row (a negative count towards the first).
    pub fn scroll_by(&self, rows: i64) {
        self.cancel_beginning();
        // down from the last row held goes on to the latest (the oracle's overscroll)
        if rows > 0 && self.holding() && self.at_tail() {
            self.jump_to_latest();
            return;
        }
        self.moving();
        let Ok(position) = self.scroll.try_position() else {
            return;
        };
        self.scroll.jump_to(position.pixels().saturating_add(rows));
    }

    /// A page towards the last row, less the one row kept in view (a negative count: towards the
    /// first).
    pub fn page(&self, pages: i64) {
        let Ok(position) = self.scroll.try_position() else {
            return;
        };
        self.scroll_by(pages.saturating_mul((position.viewport_dimension() - 1).max(1)));
    }

    /// Notifies when the reader moves, the content changes or the news does.
    pub fn listenable(&self) -> Rc<dyn Listenable> {
        let scroll: Rc<dyn Listenable> = Rc::new(self.scroll.clone());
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

    /// Makes the controllers of `thread` if it has none (the draft's words in `lang`). The draft
    /// typed before the thread existed moves to the first one. With `vim_default`
    /// (`tui.vim_mode_default`) a new draft is edited modally, in Insert mode.
    pub fn ensure(&mut self, thread: &ThreadId, vim_default: bool, lang: Lang) {
        if self.threads.contains_key(thread) {
            return;
        }
        let ui = if self.threads.is_empty() {
            std::mem::take(&mut self.blank)
        } else {
            Rc::new(ThreadUi::new(lang))
        };
        if vim_default && !ui.composer.vim.enabled() {
            ui.composer.vim.set_enabled(true);
            ui.composer.vim.reset_for_new_buffer();
        }
        self.threads.insert(thread.clone(), ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_holds_its_own_controllers() {
        let (one, other) = (ThreadUi::default(), ThreadUi::default());
        assert!(one == one.clone());
        assert!(one.modes == one.clone().modes);
        assert!(one.first_prompt == one.clone().first_prompt);
        // another thread has its own independent handles
        assert!(one != other);
        assert!(one.modes != other.modes);
        // the controller goes with the thread
        let weak = Rc::downgrade(&one.first_prompt.0);
        drop(one);
        assert!(weak.upgrade().is_none());
    }
}
