//! F4: the keys of the chat walk the disclosures of the list (a turn's fold, a run of tool calls,
//! a cell with a `+ Show details` control) by FOCUS, as Flutter's focus walks the tiles of an
//! accordion.
//!
//! Each disclosure is a focusable control with its own `FocusNode` (`fold_tile.rs`: an
//! `ExpansionTile`'s header, a cell's control), so what is in focus is the focus tree's answer and
//! nothing here keeps a second one. The tile's own keys do Enter, Space, `←` and `→` (they write
//! the open set as a tap does); this file adds what the tiles do not have: [`ActivityController`]
//! knows the tiles (they attach their node when they are made), F4 puts the focus on the last one,
//! and [`ActivityKeys`], a layer around the list, turns the walking keys (↑ ↓ Page Up Page Down
//! Home End Esc) into [`Move`]s over the tiles in the order of the tree. A cell that draws no
//! control never mounts its node, so it is not a stop: which cells disclose is the cell's own word.
//!
//! The walk reaches the tiles that are built; a stop beyond the window waits for the list's
//! addressing (`address.rs`: show it, then focus it).

use std::rc::Rc;

use rtwk::focus::{Focus, FocusNode, KeyBindings};
use rtwk::foundation::{Listenable, ListenableBuilder, ValueListenableBuilder, ValueNotifier};
use rtwk::layout::SizedBox;
use rtwk::style::Style;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget};

use codex_tui_core::keymap::actions::{
    LIST_ACCEPT, LIST_CANCEL, LIST_JUMP_BOTTOM, LIST_JUMP_TOP, LIST_MOVE_DOWN, LIST_MOVE_UP,
    LIST_PAGE_DOWN, LIST_PAGE_UP,
};

use super::modes::{OpenSet, Opened};
use crate::app::theme::Tokens;
use crate::keymap::{bindings, keymap, label};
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
}

impl Default for ActivityController {
    fn default() -> Self {
        ActivityController {
            group: FocusNode::new(),
            stops: Rc::new(ValueNotifier::new(Vec::new())),
        }
    }
}

impl ActivityController {
    /// A tile made: its node is a stop while the tile lives.
    pub fn attach(&self, what: Opened, node: FocusNode) {
        self.stops.update(|stops| stops.push(Stop { what, node }));
    }

    /// A tile gone.
    pub fn detach(&self, node: &FocusNode) {
        self.stops.update(|stops| stops.retain(|s| s.node != *node));
    }

    /// `child` as the list of disclosures: the walking keys go to the controller while a tile is in
    /// focus. The list is built inside it.
    pub fn layer(&self, child: impl Into<AnyWidget>) -> AnyWidget {
        ActivityKeys {
            activity: self.clone(),
            child: child.into(),
        }
        .into()
    }

    /// The stops that are mounted, in the order of the tree (the order of the list).
    pub fn walk(&self) -> Vec<Stop> {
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

    /// The stop in focus.
    pub fn focused(&self) -> Option<Stop> {
        self.walk().into_iter().find(|s| s.node.has_primary_focus())
    }

    /// Something is in focus.
    pub fn is_active(&self) -> bool {
        self.focused().is_some()
    }

    /// F4: the focus goes to the last stop (none: nothing happens), or leaves when it is on one.
    pub fn toggle(&self) {
        if self.is_active() {
            self.leave();
        } else if let Some(last) = self.walk().last() {
            last.node.request_focus();
        }
    }

    /// Lets go of the focus.
    pub fn leave(&self) {
        if let Some(stop) = self.focused() {
            stop.node.unfocus();
        }
    }

    /// One step of the walk from the stop in focus; the ends stop it.
    pub fn go(&self, step: Move) {
        let walk = self.walk();
        let Some(at) = walk.iter().position(|s| s.node.has_primary_focus()) else {
            return;
        };
        let last = walk.len() - 1;
        let to = match step {
            Move::Up => at.saturating_sub(1),
            Move::Down => (at + 1).min(last),
            Move::PageUp => at.saturating_sub(PAGE),
            Move::PageDown => (at + PAGE).min(last),
            Move::First => 0,
            Move::Last => last,
            Move::Leave => return self.leave(),
        };
        walk[to].node.request_focus();
    }
}

/// The layer around the list that gives the walking keys to the controller.
#[derive(Clone)]
struct ActivityKeys {
    activity: ActivityController,
    child: AnyWidget,
}

impl PartialEq for ActivityKeys {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.activity.stops, &other.activity.stops) && self.child == other.child
    }
}

impl StatefulWidget for ActivityKeys {
    type State = KeysState;

    fn create_state(&self) -> KeysState {
        KeysState
    }
}

impl_widget!(stateful eq ActivityKeys);

struct KeysState;

impl State for KeysState {
    type Widget = ActivityKeys;
    type Msg = Move;

    fn update(&mut self, step: Move, w: &ActivityKeys, _: &mut Cx<'_, Self>) -> Rebuild {
        w.activity.go(step);
        Rebuild::No
    }

    fn build(&self, w: &ActivityKeys, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let keys = keymap(cx);
        let table: Vec<_> = KEYS
            .iter()
            .flat_map(|(id, step)| bindings(&keys, *id, &cx.send(*step)))
            .collect();
        let group = Focus::new(w.child.clone())
            .focus_node(w.activity.group.clone())
            .can_request_focus(false)
            .skip_traversal(true);
        KeyBindings::new(table, group).into()
    }
}

/// The footer while a stop is in focus: `↑ previous · ↓ next · enter expand · esc back`, the keys
/// as the keymap names them, the walking keys dropped first where the width asks. Nothing (no row)
/// while nothing is in focus.
#[derive(Clone)]
pub struct ActivityFooter {
    pub activity: ActivityController,
    pub open: OpenSet,
}

impl PartialEq for ActivityFooter {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.activity.stops, &other.activity.stops)
            && Rc::ptr_eq(&self.open, &other.open)
    }
}

impl_widget!(stateless eq ActivityFooter);

impl StatelessWidget for ActivityFooter {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let keys = keymap(cx);
        let words = chat_strings::of(cx);
        let dim: Style = Tokens::of(cx).dim();
        let (activity, open) = (self.activity.clone(), self.open.clone());
        // the stops come and go with the list's window; each says when the focus is on it
        ValueListenableBuilder::new(activity.stops.clone(), move |_, stops: &Vec<Stop>, _| {
            let nodes = stops
                .iter()
                .map(|s| Some(Rc::new(s.node.clone()) as Rc<dyn Listenable>));
            let changes =
                <dyn Listenable>::merge(nodes.chain([Some(open.clone() as Rc<dyn Listenable>)]));
            let (activity, open) = (activity.clone(), open.clone());
            let (keys, dim) = (keys.clone(), dim.clone());
            ListenableBuilder::new(Rc::new(changes), move |_, _| {
                let Some(now) = activity.focused() else {
                    return SizedBox::shrink().into();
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
                footer_fit(variants, Style::new(), dim.clone(), " · ", 2)
            })
            .into()
        })
        .into()
    }
}
