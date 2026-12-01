//! F4: the keys of the chat walk the disclosures of the list (a turn's fold, a run of tool calls,
//! a cell with a `+ Show details` control) by FOCUS, as Flutter's focus walks the tiles of an
//! accordion.
//!
//! Each disclosure is a focusable control with its own `FocusNode` (`fold_tile.rs`: an
//! `ExpansionTile`'s header, a cell's control), so what is in focus is the focus tree's answer and
//! nothing here keeps a second one. The tile's own keys do Enter, Space, `←` and `→` (they write
//! the open set as a tap does); this file adds what the tiles do not have: [`ActivityController`]
//! knows the tiles (they attach their node when they are made), F4 puts the focus on the last one,
//! and [`ActivityKeys`], a layer around the list, gives the tiles what the walk steps over; each
//! tile binds the walking keys (↑ ↓ Page Up Page Down Home End Esc) with [`walk_keys`] (`Shortcuts`
//! to an `Action` that moves the focus over the stops). A cell that
//! draws no control never mounts its node, so it is not a stop: which cells disclose is the cell's
//! own word.
//!
//! The walk is the plan's, not the tree's: the folds are known from the plan (`Provider<Rc<Plan>>`)
//! whether the list built them or not, so a step may land on a fold the list has not built. The
//! list is asked to show it (`ListController::jump_to_index`), and the focus goes to it when its
//! tile attaches (`wanted`). Plain ↑ ↓ are not `FocusNode::next_focus`/`previous_focus`: those wrap
//! at the ends, the walk stops there, and they only reach the tiles that are built.

use std::rc::Rc;

use rtwk::binding::AppBinding;
use rtwk::focus::{
    Action, ActionCx, Actions, AnyIntent, Focus, FocusNode, Intent, KeyEventResult, Shortcuts,
};
use rtwk::foundation::{Listenable, ListenableBuilder, ValueListenableBuilder, ValueNotifier};
use rtwk::provider::{Provider, watch};
use rtwk::scroll::ListController;
use rtwk::style::Style;
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::keymap::actions::{
    GLOBAL_FOCUS_ACTIVITY, LIST_ACCEPT, LIST_CANCEL, LIST_JUMP_BOTTOM, LIST_JUMP_TOP,
    LIST_MOVE_DOWN, LIST_MOVE_LEFT, LIST_MOVE_RIGHT, LIST_MOVE_UP, LIST_PAGE_DOWN, LIST_PAGE_UP,
};

use super::modes::{OpenSet, Opened};
use super::plan::{Plan, Row};
use crate::app::theme::Tokens;
use crate::keymap::press::is_suspend;
use crate::keymap::{first_of_each, keymap, label, names, pressed};
use crate::pages::session::strings as chat_strings;
use crate::widgets::page_keys::{Variant, footer_fit};

/// How many disclosures Page Up and Page Down step over.
const PAGE: usize = 5;

/// A disclosure of the list and the node that takes its focus.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub what: Opened,
    pub node: FocusNode,
}

/// A stop of the walk: its disclosure, where its row is in the list, and its node while its tile
/// is built.
#[derive(Clone, Debug)]
struct Place {
    what: Opened,
    row: usize,
    node: Option<FocusNode>,
}

/// A step of the walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    Leave,
}

/// The keys of the walk, as the keymap names them. Enter, Space and the arrows that open and
/// shut belong to the tile.
const KEYS: [(codex_tui_core::keymap::ActionId, Move); 7] = [
    (LIST_MOVE_UP, Move::Up),
    (LIST_MOVE_DOWN, Move::Down),
    (LIST_PAGE_UP, Move::PageUp),
    (LIST_PAGE_DOWN, Move::PageDown),
    (LIST_JUMP_TOP, Move::First),
    (LIST_JUMP_BOTTOM, Move::Last),
    (LIST_CANCEL, Move::Leave),
];

/// The disclosures of the list; clones share them.
#[derive(Clone)]
pub struct ActivityController {
    /// The node every tile of the list is below: the order of the walk is the order of its tree.
    group: FocusNode,
    stops: Rc<ValueNotifier<Vec<Stop>>>,
    /// The stop a step landed on before its tile was built: it takes the focus as it attaches.
    wanted: Rc<ValueNotifier<Option<Opened>>>,
    /// Where the focus goes back to when the walk ends: the composer's node.
    home: FocusNode,
}

impl Default for ActivityController {
    /// A walk with no home: the tiles' own, until they read the page's.
    fn default() -> Self {
        ActivityController::new(FocusNode::new())
    }
}

impl ActivityController {
    /// A walk that ends gives the focus to `home`.
    pub fn new(home: FocusNode) -> ActivityController {
        ActivityController {
            group: FocusNode::new(),
            stops: Rc::new(ValueNotifier::new(Vec::new())),
            wanted: Rc::new(ValueNotifier::new(None)),
            home,
        }
    }

    /// A tile made: its node is a stop while the tile lives. A tile a step reached before it was
    /// built asks [`wants`](Self::wants) and takes the focus in its `update`, once the tree has its
    /// node (`take_wanted`).
    pub fn attach(&self, what: Opened, node: FocusNode) {
        let wanted = self.wants(&what);
        self.stops.update(|stops| stops.push(Stop { what, node }));
        if wanted {
            // the tiles listen to `wanted_changes`: this one is told once it is built
            self.wanted.notifier().notify_listeners();
        }
    }

    /// What the tiles listen to for the focus a step gives them.
    pub fn wanted_changes(&self) -> Rc<dyn Listenable> {
        self.wanted.clone()
    }

    /// A step landed on `what` before its tile was built.
    pub fn wants(&self, what: &Opened) -> bool {
        self.wanted.value().as_ref() == Some(what)
    }

    /// The tile of `what`, built and in the tree, takes the focus a step reached it for.
    pub fn take_wanted(&self, what: &Opened, node: &FocusNode) {
        if self.wants(what) {
            self.wanted.set_value(None);
            node.request_focus();
        }
    }

    /// A tile gone.
    pub fn detach(&self, node: &FocusNode) {
        self.stops.update(|stops| stops.retain(|s| s.node != *node));
    }

    /// Detaches any stop for `what` (used when a `FoldTile` shadows previously uncollapsed
    /// `Opened::Cell` stops that may still sit in `ListView::kept`).
    pub fn detach_what(&self, what: &Opened) {
        self.stops.update(|stops| stops.retain(|s| s.what != *what));
    }

    /// `child` as the list of disclosures of `plan`'s rows: the walking keys move the focus
    /// while a tile is in focus. The list is built inside it, `list` is the one it scrolls by, and
    /// the layer is below the `PlanScope`.
    pub fn layer(&self, list: ListController, child: impl Into<AnyWidget>) -> AnyWidget {
        ActivityKeys {
            activity: self.clone(),
            list,
            child: child.into(),
        }
        .into()
    }

    /// The stops that are built, in the order of the tree (the order of the list).
    fn built(&self) -> Vec<Stop> {
        fn below(node: &FocusNode, out: &mut Vec<FocusNode>) {
            for child in node.children() {
                out.push(child.clone());
                below(&child, out);
            }
        }
        let mut nodes = Vec::new();
        below(&self.group, &mut nodes);
        let stops = self.stops.value();
        nodes
            .iter()
            .filter_map(|node| stops.iter().find(|s| s.node == *node).cloned())
            .collect()
    }

    /// Every stop of the plan in the order of the list: the folds of the rows (built or not) and
    /// the built tiles inside them.
    fn places(&self, plan: &Plan) -> Vec<Place> {
        let built = self.built();
        let node_of = |what: &Opened| {
            built
                .iter()
                .find(|s| s.what == *what)
                .map(|s| s.node.clone())
        };
        let mut found: Vec<(usize, usize, Place)> = Vec::new();
        for (row, r) in plan.rows.iter().enumerate() {
            if let Row::Fold { head, .. } = r {
                let what = Opened::Fold(head.clone());
                let node = node_of(&what);
                found.push((row, 0, Place { what, row, node }));
            }
        }
        for (tree, stop) in built.iter().enumerate() {
            if found.iter().any(|(_, _, p)| p.what == stop.what) {
                continue;
            }
            let (Opened::Fold(key) | Opened::Cell(key)) = &stop.what;
            let row = plan
                .rows
                .iter()
                .position(|r| r.items().iter().any(|at| at.key == *key))
                .unwrap_or(usize::MAX);
            let place = Place {
                what: stop.what.clone(),
                row,
                node: Some(stop.node.clone()),
            };
            found.push((row, tree + 1, place));
        }
        found.sort_by_key(|(row, tree, _)| (*row, *tree));
        found.into_iter().map(|(_, _, place)| place).collect()
    }

    /// The stop in focus.
    pub fn focused(&self) -> Option<Stop> {
        self.built()
            .into_iter()
            .find(|s| s.node.has_primary_focus())
    }

    /// Something is in focus.
    pub fn is_active(&self) -> bool {
        self.focused().is_some()
    }

    /// F4: the focus goes to the last stop of `plan` (none: nothing happens), or leaves when it is
    /// on one.
    pub fn toggle(&self, plan: &Plan, list: &ListController) {
        if self.is_active() {
            self.leave();
        } else if let Some(last) = self.places(plan).last() {
            self.focus(last, list);
        }
    }

    /// Lets go of the focus: the composer has it again.
    pub fn leave(&self) {
        self.wanted.set_value(None);
        if let Some(stop) = self.focused() {
            stop.node.unfocus();
            self.home.request_focus();
        }
    }

    /// The focus goes to `place` and the list shows its row: the tile takes the focus now, or as
    /// it is built.
    fn focus(&self, place: &Place, list: &ListController) {
        match &place.node {
            Some(node) => node.request_focus(),
            None => self.wanted.set_value(Some(place.what.clone())),
        }
        list.jump_to_index(place.row);
    }

    /// One step of the walk from the stop in focus; the ends stop it.
    pub fn go(&self, step: Move, plan: &Plan, list: &ListController) {
        let places = self.places(plan);
        let Some(at) = places
            .iter()
            .position(|p| p.node.as_ref().is_some_and(FocusNode::has_primary_focus))
        else {
            return;
        };
        let last = places.len() - 1;
        let to = match step {
            Move::Up => at.saturating_sub(1),
            Move::Down => (at + 1).min(last),
            Move::PageUp => at.saturating_sub(PAGE),
            Move::PageDown => (at + PAGE).min(last),
            Move::First => 0,
            Move::Last => last,
            Move::Leave => return self.leave(),
        };
        self.focus(&places[to], list);
    }
}

/// A step of the walk, as the keys raise it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Walk(Move);

impl Intent for Walk {}

/// What the walk steps over, given down by the layer around the list: the controller, the plan
/// whose folds are the stops, and the list that shows one that is not built.
#[derive(Clone)]
struct Walking {
    activity: ActivityController,
    plan: Rc<Plan>,
    list: ListController,
}

/// What the walking keys do, while a stop is in focus (otherwise the key is not taken and goes on
/// up).
struct Walker(Rc<Walking>);

impl Action<Walk> for Walker {
    fn is_enabled(&self, _: &Walk) -> bool {
        self.0.activity.is_active()
    }

    fn invoke(&self, intent: &Walk, _: &mut ActionCx<'_>) {
        let Walking {
            activity,
            plan,
            list,
        } = &*self.0;
        activity.go(intent.0, plan, list);
    }
}

/// `tile` with the walking keys bound around it, nearest the node that has the focus: the list's
/// own scrolling keys sit between a tile and anything above the list, and would take ↑ ↓ Page Up
/// Page Down Home End first. A tile outside a layer of the list is `tile` as it is.
pub fn walk_keys<S: 'static>(cx: &mut Cx<'_, S>, tile: AnyWidget) -> AnyWidget {
    let Some(walking) = Provider::<Walking>::maybe_of(cx, true) else {
        return tile;
    };
    let keys = keymap(cx);
    let mut repeat: Vec<(String, AnyIntent)> = Vec::new();
    let mut once: Vec<(String, AnyIntent)> = Vec::new();
    for (id, step) in KEYS {
        let target = if step == Move::Leave {
            &mut once
        } else {
            &mut repeat
        };
        for name in names(&keys, id) {
            target.push((name, AnyIntent::new(Walk(step))));
        }
    }
    let layer = Shortcuts::new(
        first_of_each(repeat),
        Actions::new(tile).action(Walker(walking)),
    );
    Shortcuts::new(first_of_each(once), layer)
        .include_repeats(false)
        .into()
}

/// The layer around the list: the stops' group node, and what the tiles' walking keys step over.
#[derive(Clone)]
struct ActivityKeys {
    activity: ActivityController,
    list: ListController,
    child: AnyWidget,
}

impl PartialEq for ActivityKeys {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.activity.stops, &other.activity.stops)
            && self.list == other.list
            && self.child == other.child
    }
}

impl_widget!(stateless eq ActivityKeys);

/// A tile key no tile acted on (e.g. `←` on an already collapsed tile, `→` on an already expanded
/// tile, or a repeated `Esc` that `walk_keys` ignored): swallowed while a stop is in focus so it
/// does not leave the walk and replay to the composer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Swallow;

impl Intent for Swallow {}

struct Swallower(ActivityController);

impl Action<Swallow> for Swallower {
    fn is_enabled(&self, _: &Swallow) -> bool {
        self.0.is_active()
    }

    fn invoke(&self, _: &Swallow, _: &mut ActionCx<'_>) {}
}

impl StatelessWidget for ActivityKeys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let walking = Walking {
            activity: self.activity.clone(),
            plan: watch::<Plan, _>(cx),
            list: self.list.clone(),
        };
        let km = keymap(cx);
        let mut swallow = Vec::new();
        for id in [LIST_MOVE_LEFT, LIST_MOVE_RIGHT, LIST_CANCEL] {
            for name in names(&km, id) {
                swallow.push((name, AnyIntent::new(Swallow)));
            }
        }
        let body: AnyWidget = Shortcuts::new(
            first_of_each(swallow),
            Actions::new(self.child.clone()).action(Swallower(self.activity.clone())),
        )
        .into();
        // Any other key (ordinary text, shortcuts) leaves the walk and replays to the composer
        // (oracle `handle_disclosure_key`); F4 and Ctrl+Z pass up as they are.
        // Sibling refocus-replay has no rtwk API yet, so `queue_key_press` stays here.
        let activity = self.activity.clone();
        let binding = AppBinding::maybe_of(cx);
        let group = Focus::new(body)
            .focus_node(self.activity.group.clone())
            .can_request_focus(false)
            .skip_traversal(true)
            .on_key_event(move |_, key| {
                if !activity.is_active()
                    || is_suspend(&key)
                    || pressed(&km, GLOBAL_FOCUS_ACTIVITY, &key)
                {
                    return KeyEventResult::Ignored;
                }
                let Some(binding) = &binding else {
                    return KeyEventResult::Ignored;
                };
                activity.leave();
                binding.queue_key_press(key);
                KeyEventResult::Handled
            });
        Provider::value_shared(Rc::new(walking)).child(group).into()
    }
}

/// The footer while a stop is in focus: `↑ previous · ↓ next · enter expand · esc back`, the keys
/// as the keymap names them, the walking keys dropped first where the width asks. `normal` (the
/// page's footer) while nothing is in focus.
#[derive(Clone)]
pub struct ActivityFooter {
    pub activity: ActivityController,
    pub open: OpenSet,
    pub margin: i32,
    pub normal: AnyWidget,
}

impl PartialEq for ActivityFooter {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.activity.stops, &other.activity.stops)
            && Rc::ptr_eq(&self.open, &other.open)
            && self.margin == other.margin
            && self.normal == other.normal
    }
}

impl_widget!(stateless eq ActivityFooter);

impl StatelessWidget for ActivityFooter {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let keys = keymap(cx);
        let words = chat_strings::of(cx);
        let dim: Style = Tokens::of(cx).dim();
        let (activity, open, margin, normal) = (
            self.activity.clone(),
            self.open.clone(),
            self.margin,
            self.normal.clone(),
        );
        // the stops come and go with the list's window; each says when the focus is on it
        ValueListenableBuilder::new(activity.stops.clone(), move |_, stops: &Vec<Stop>, _| {
            let nodes = stops
                .iter()
                .map(|s| Some(Rc::new(s.node.clone()) as Rc<dyn Listenable>));
            let changes =
                <dyn Listenable>::merge(nodes.chain([Some(open.clone() as Rc<dyn Listenable>)]));
            let (activity, open, normal) = (activity.clone(), open.clone(), normal.clone());
            let (keys, dim) = (keys.clone(), dim.clone());
            ListenableBuilder::new(Rc::new(changes), move |_, _| {
                let Some(now) = activity.focused() else {
                    return normal.clone();
                };
                let toggling = if open.value().contains(&now.what) {
                    words.activity_collapse
                } else {
                    words.activity_expand
                };
                let hints: Vec<(String, String)> = [
                    (LIST_MOVE_UP, words.activity_previous),
                    (LIST_MOVE_DOWN, words.activity_next),
                    (LIST_ACCEPT, toggling),
                    (LIST_CANCEL, words.activity_back),
                ]
                .into_iter()
                .filter_map(|(id, word)| label(&keys, id).map(|key| (key, word.to_owned())))
                .collect();
                // the walking keys go before the toggle and the way back
                let variants = (0..hints.len())
                    .map(|from| Variant {
                        min_width: 0,
                        entries: hints[from..].to_vec(),
                    })
                    .collect();
                footer_fit(variants, Style::new(), dim.clone(), " · ", margin)
            })
            .into()
        })
        .into()
    }
}
