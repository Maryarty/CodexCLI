//! The transcript's modes: one controller each, one mode at a time. Owned by the SessionPage
//! State, given down by `Provider<TranscriptModes>`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rtwk::focus::FocusNode;
use rtwk::foundation::{ChangeNotifier, Listenable, ValueNotifier, VoidCallback};
use rtwk::gestures::SelectionAreaController;

use super::activity::ActivityController;
use super::copy::CopyController;
use super::find::FindController;
use super::select::SelectController;
use codex_tui_core::threads::{Item, ItemKey};

/// Which mode takes the transcript's keys now (the composer's mode layer mounts only its keys).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Reading,
    Find,
    Select,
    Copy,
    Activity,
}

/// What is open in the list: a fold of the rows (turn details, a run of tool calls) or the
/// disclosure of one cell. Two kinds, so a fold headed by a call and the call's own cell stay
/// apart.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Opened {
    Fold(ItemKey),
    Cell(ItemKey),
}

/// The open set: the truth of every disclosure of the list. A tile follows it (a rebuild reads
/// it), a tap on a tile writes it, F4 and Find write it too.
pub type OpenSet = Rc<ValueNotifier<HashSet<Opened>>>;

/// Opens what is closed and closes what is open.
pub fn toggle(open: &OpenSet, what: Opened) {
    let mut set = open.value();
    if !set.remove(&what) {
        set.insert(what);
    }
    open.set_value(set);
}

/// The area's controller as a `Listenable` of what it holds (a range comes to be selected, or
/// none is any more): what a footer or a gap listens to (rtwk's gallery spells it the same way).
#[derive(Clone)]
pub struct Held(pub SelectionAreaController);

impl Listenable for Held {
    fn add_listener(&self, listener: VoidCallback) {
        self.0.add_listener(listener);
    }

    fn remove_listener(&self, listener: &VoidCallback) {
        self.0.remove_listener(listener);
    }
}

/// The controllers of the transcript's modes; clones share them.
#[derive(Clone)]
pub struct TranscriptModes {
    pub mode: Rc<ValueNotifier<Mode>>,
    pub area: SelectionAreaController,
    pub find: FindController,
    pub select: SelectController,
    pub copy: CopyController,
    pub activity: ActivityController,
    /// What is open in the list (the union of manual disclosures and Find's temporary reveal).
    pub open: OpenSet,
    /// Disclosures opened manually by the reader (or pinned when accepting Find into Select).
    manual_open: Rc<RefCell<HashSet<Opened>>>,
    /// Disclosures opened temporarily by Find for the current match only.
    find_open: Rc<RefCell<HashSet<Opened>>>,
    /// For a folded tool run (`FoldKind::Calls`), the single member temporarily revealed by Find.
    pub find_member: Rc<ValueNotifier<HashMap<ItemKey, ItemKey>>>,
    /// Snapshots of mutable/live items retained while Find or Select holds a revision.
    pub retained: Rc<ValueNotifier<HashMap<ItemKey, Item>>>,
    /// The latest known viewport width of the transcript list in columns.
    pub width: Rc<Cell<i32>>,
    /// Notifies listeners when the transcript viewport width changes.
    pub resized: Rc<ChangeNotifier>,
    /// Notifies listeners after `Selectable` has rebuilt `Rows` and laid out updated disclosures,
    /// folded-run reveals, or retained snapshots.
    pub text_laid: Rc<ChangeNotifier>,
    /// Live `DisclosureTile` focus nodes indexed by item key, so a `FoldTile` mounting over
    /// previously-unfolded cells can detach any stale nodes still sitting in `ListView::kept`.
    cell_nodes: Rc<RefCell<HashMap<ItemKey, FocusNode>>>,
    /// Click multiplicity of the most recent left-button mouse selection (1 = char/drag, 2 = word,
    /// 3 = line) so entering Select mode preserves word/line units.
    pub mouse_unit: Rc<Cell<u8>>,
    /// Preserved display column for vertical arrow extension of a mouse selection across short
    /// lines (since `ListView` rehome resets rtwk's internal caret goal each frame).
    pub arrow_goal: Rc<Cell<Option<usize>>>,
    /// The click on text that selected nothing, as the press (`MouseTracker::presses`) that
    /// made it: Enter keeps it (neither copied nor sent) until another press, a scroll or a
    /// key lets it go (rtwk's `SelectionArea::on_press`).
    pub point: Rc<ValueNotifier<Option<u64>>>,
    /// Which reading surface the reader is on: a copy asked on an earlier one does nothing to
    /// the page once it is confirmed ([`retire`](Self::retire)).
    epoch: Rc<Cell<u64>>,
    retired: Rc<ChangeNotifier>,
    /// Whether the latest completed mouse drag ended before its press origin, so the first
    /// keyboard arrow extension swaps caret and anchor to keep moving the release endpoint.
    backwards_drag: Rc<Cell<bool>>,
}

impl PartialEq for TranscriptModes {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.mode, &other.mode)
    }
}

impl TranscriptModes {
    /// The modes of a reader whose keys go back to `home` (the composer) when a walk ends.
    pub fn new(home: FocusNode) -> TranscriptModes {
        TranscriptModes {
            mode: Rc::new(ValueNotifier::new(Mode::Reading)),
            area: SelectionAreaController::new(),
            find: FindController::default(),
            select: SelectController::default(),
            copy: CopyController::default(),
            activity: ActivityController::new(home),
            open: Rc::new(ValueNotifier::new(HashSet::new())),
            manual_open: Rc::new(RefCell::new(HashSet::new())),
            find_open: Rc::new(RefCell::new(HashSet::new())),
            find_member: Rc::new(ValueNotifier::new(HashMap::new())),
            retained: Rc::new(ValueNotifier::new(HashMap::new())),
            width: Rc::new(Cell::new(80)),
            resized: Rc::new(ChangeNotifier::new()),
            text_laid: Rc::new(ChangeNotifier::new()),
            cell_nodes: Rc::new(RefCell::new(HashMap::new())),
            mouse_unit: Rc::new(Cell::new(1)),
            arrow_goal: Rc::new(Cell::new(None)),
            point: Rc::new(ValueNotifier::new(None)),
            epoch: Rc::new(Cell::new(0)),
            retired: Rc::new(ChangeNotifier::new()),
            backwards_drag: Rc::new(Cell::new(false)),
        }
    }

    /// Records whether the latest mouse selection drag ended before its press origin.
    pub fn set_backwards_drag(&self, backwards: bool) {
        self.backwards_drag.set(backwards);
    }

    /// Consumes the backwards-drag flag for the first keyboard extension after a mouse drag.
    pub fn take_backwards_drag(&self) -> bool {
        self.backwards_drag.replace(false)
    }

    fn sync_open(&self) {
        let mut effective = self.manual_open.borrow().clone();
        effective.extend(self.find_open.borrow().iter().cloned());
        if self.open.with(|current| *current != effective) {
            self.open.set_value(effective);
        }
    }

    /// Sets a disclosure manually: opening remembers it across Find; closing ends both manual and
    /// Find-opened disclosures on that item.
    pub fn set_manual(&self, what: Opened, on: bool) {
        if on {
            self.manual_open.borrow_mut().insert(what.clone());
        } else {
            self.manual_open.borrow_mut().remove(&what);
            self.find_open.borrow_mut().remove(&what);
        }
        if let Opened::Fold(head) = &what
            && self.find_member.with(|m| m.contains_key(head))
        {
            let mut members = self.find_member.value();
            members.remove(head);
            self.find_member.set_value(members);
        }
        self.sync_open();
    }

    /// Toggles a disclosure manually.
    pub fn toggle_manual(&self, what: Opened) {
        let on = !self.open.with(|set| set.contains(&what));
        self.set_manual(what, on);
    }

    /// Whether `what` is currently opened manually by the reader.
    pub fn is_manual(&self, what: &Opened) -> bool {
        self.manual_open.borrow().contains(what)
    }

    /// Replaces Find's temporary disclosures and folded tool-run member reveal.
    pub fn set_found_disclosure(
        &self,
        open: HashSet<Opened>,
        member: HashMap<ItemKey, ItemKey>,
    ) {
        *self.find_open.borrow_mut() = open;
        if self.find_member.with(|current| *current != member) {
            self.find_member.set_value(member);
        }
        self.sync_open();
    }

    /// Collapses everything Find opened temporarily, keeping manual disclosures untouched.
    pub fn clear_found_disclosure(&self) {
        let had_open = !self.find_open.borrow().is_empty();
        let had_member = self.find_member.with(|m| !m.is_empty());
        if !had_open && !had_member {
            return;
        }
        self.find_open.borrow_mut().clear();
        if had_member {
            self.find_member.set_value(HashMap::new());
        }
        self.sync_open();
    }

    /// Keeps Find's currently revealed cells/commentary open after accepting into Select mode.
    pub fn pin_found_disclosure(&self) {
        let found: Vec<Opened> = self.find_open.borrow_mut().drain().collect();
        if !found.is_empty() {
            let mut manual = self.manual_open.borrow_mut();
            for item in found {
                manual.insert(item);
            }
        }
        self.sync_open();
    }

    /// Retains snapshots of live/mutable items so the shown revision stays stable while reading.
    pub fn retain(&self, items: HashMap<ItemKey, Item>) {
        if self.retained.with(|current| *current != items) {
            self.retained.set_value(items);
        }
    }

    /// Releases any retained live/mutable item snapshots.
    pub fn clear_retained(&self) {
        if self.retained.with(|current| !current.is_empty()) {
            self.retained.set_value(HashMap::new());
        }
    }

    /// Records the transcript viewport's width and notifies listeners when it changed.
    pub fn set_width(&self, width: i32) {
        if width > 0 && self.width.get() != width {
            self.width.set(width);
            self.resized.notify_listeners();
        }
    }

    pub fn register_cell_node(&self, key: ItemKey, node: FocusNode) {
        self.cell_nodes.borrow_mut().insert(key, node);
    }

    pub fn unregister_cell_node(&self, key: &ItemKey, node: &FocusNode) {
        let mut map = self.cell_nodes.borrow_mut();
        if map.get(key) == Some(node) {
            map.remove(key);
        }
    }

    pub fn take_cell_node(&self, key: &ItemKey) -> Option<FocusNode> {
        self.cell_nodes.borrow_mut().remove(key)
    }

    /// The reading surface now: what a copy asked on it carries (`CopyJob::at`).
    pub fn epoch(&self) -> u64 {
        self.epoch.get()
    }

    /// Notifies when [`retire`](Self::retire) advances the reading surface epoch.
    pub fn retired(&self) -> Rc<dyn Listenable> {
        self.retired.clone()
    }

    /// The reader moved on (pressed elsewhere, scrolled, the page was covered): the copies
    /// asked so far have no say over the selection or the list when they are confirmed.
    pub fn retire(&self) {
        self.epoch.set(self.epoch.get() + 1);
        self.retired.notify_listeners();
    }

    /// Enters `mode`: what the mode before it marked is cleared first. Find and select keep their
    /// own state and begin it themselves (`find.begin`, `select.begin`); select keeps an existing
    /// selection for `enter_caret` and avoids queueing an `area.clear()` that would wipe its
    /// initial caret keys in the same frame.
    pub fn enter(&self, mode: Mode) {
        if self.mode.value() != mode {
            if mode == Mode::Select {
                self.point.set_value(None);
                self.backwards_drag.set(false);
                self.area.clear_decorations();
                self.activity.leave();
                self.copy.end();
            } else {
                self.clear();
            }
        }
        self.mode.set_value(mode);
    }

    /// Back to reading: the held range, the marks of every mode and the F4 walk are let go, and
    /// the copy mode's walk is dropped.
    pub fn leave(&self) {
        self.clear();
        self.mode.set_value(Mode::Reading);
    }

    /// Nothing held: no range, no clicked point.
    pub fn let_go(&self) {
        self.arrow_goal.set(None);
        self.area.clear();
        self.point.set_value(None);
        self.backwards_drag.set(false);
    }

    /// Nothing marked, nothing held, nothing in focus.
    fn clear(&self) {
        self.arrow_goal.set(None);
        self.select.end(&self.area);
        self.clear_found_disclosure();
        self.clear_retained();
        self.point.set_value(None);
        self.backwards_drag.set(false);
        self.area.clear_decorations();
        self.activity.leave();
        self.copy.end();
    }
}
