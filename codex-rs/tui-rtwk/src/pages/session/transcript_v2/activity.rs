//! F4: the keys of the chat walk the disclosures of the list (a turn's fold, a run of tool calls,
//! a cell with a `+ Show details` control) as Flutter's focus walks the tiles of an accordion.
//!
//! The walk is one `Option<Opened>`: the disclosure in focus. What is open is the list's open set
//! (`TranscriptModes::open`), which Enter, Space, `←` and `→` write exactly as a tap does; a row
//! reads both (a `FoldTile` and the disclosing cell of `rows.rs`) and draws itself in focus. The
//! walk is not a `Mode`: it is on while something is in focus, and the mode layer asks
//! [`ActivityController::is_active`] before it gives it a key.
//!
//! What can be walked is read from the thread when a key comes ([`Walk::of`]), never kept: the
//! plan of rows (`plan.rs`) and, for each cell, whether its own text carries a control (the
//! contract of `cells/text.rs`: a gutter that begins `+ ` or `− `).

use std::rc::Rc;

use rtwk::focus::KeyPress;
use rtwk::foundation::{Listenable, ListenableBuilder, ValueNotifier};
use rtwk::layout::SizedBox;
use rtwk::provider::{Provider, read};
use rtwk::scroll::ListController;
use rtwk::style::Style;
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{
    GLOBAL_FOCUS_ACTIVITY, LIST_ACCEPT, LIST_CANCEL, LIST_JUMP_BOTTOM, LIST_JUMP_TOP,
    LIST_MOVE_DOWN, LIST_MOVE_LEFT, LIST_MOVE_RIGHT, LIST_MOVE_UP, LIST_PAGE_DOWN, LIST_PAGE_UP,
};
use codex_tui_core::threads::{Item, ItemKey, ThreadModel, ToolActivity};

use super::modes::{OpenSet, Opened, toggle};
use super::plan::{At, Opts, Plan, Row};
use crate::app::theme::Tokens;
use crate::keymap::{keymap, label, pressed};
use crate::pages::session::cells::text::{Env, ReadContext, Room, Texts, texts_at, tool_texts};
use crate::pages::session::{cells, strings as chat_strings};
use crate::widgets::page_keys::{Variant, footer_fit};

/// How many disclosures Page Up and Page Down step over.
const PAGE: usize = 5;

/// The disclosure in focus.
#[derive(Clone)]
pub struct ActivityController {
    pub focused: Rc<ValueNotifier<Option<Opened>>>,
}

impl Default for ActivityController {
    fn default() -> Self {
        ActivityController {
            focused: Rc::new(ValueNotifier::new(None)),
        }
    }
}

/// What the walk goes over, as the thread is now: its disclosures in the order of the list, each
/// with the row of the plan it is in (an open fold's cells are in the fold's row).
pub struct Walk {
    targets: Vec<(Opened, usize)>,
    rows: usize,
    keys: Rc<Keymap>,
    open: OpenSet,
    list: ListController,
}

impl Walk {
    /// The walk over `thread`'s compact transcript. Read in an event handler or a key layer's
    /// update: nothing here subscribes.
    pub fn of<S: 'static>(cx: &mut Cx<'_, S>, open: &OpenSet, list: &ListController) -> Walk {
        let thread = read::<ThreadModel, _>(cx);
        let fold = Provider::<TuiSettings>::maybe_of(cx, false)
            .is_some_and(|settings| settings.collapse_turn_details);
        let plan = Plan::of(thread.transcript(), Opts::of(&thread, fold, false));
        let env = Env {
            cells: cells::strings::of(cx),
            chat: chat_strings::of(cx),
            detailed: false,
            expanded: false,
        };
        let mut targets = Vec::new();
        for (index, row) in plan.rows.iter().enumerate() {
            collect(&thread, row, index, open, &env, &mut targets);
        }
        Walk {
            targets,
            rows: plan.rows.len(),
            keys: read::<Keymap, _>(cx),
            open: open.clone(),
            list: list.clone(),
        }
    }

    /// The list shows `row`'s disclosure: the list is reversed, its item 0 is the newest row.
    fn reveal(&self, row: usize) {
        self.list.ensure_index_visible(self.rows - 1 - row);
    }
}

/// The disclosures of `row`: a fold, its cells while it is open, or the cell itself when its own
/// text says it has a control.
fn collect(
    thread: &ThreadModel,
    row: &Row,
    index: usize,
    open: &OpenSet,
    env: &Env<'_>,
    out: &mut Vec<(Opened, usize)>,
) {
    match row {
        Row::Header => {}
        Row::Cell { at, .. } => {
            if let Some(key) = disclosing(thread, at, env) {
                out.push((Opened::Cell(key), index));
            }
        }
        Row::Fold { head, hidden, .. } => {
            let fold = Opened::Fold(head.clone());
            let is_open = open.value().contains(&fold);
            out.push((fold, index));
            if is_open {
                for inside in hidden {
                    collect(thread, inside, index, open, env, out);
                }
            }
        }
    }
}

/// The key of the cell at `at` when it draws a disclosure control while closed.
fn disclosing(thread: &ThreadModel, at: &[At], env: &Env<'_>) -> Option<ItemKey> {
    let tr = thread.transcript();
    let items: Vec<(&ItemKey, &Item)> = at
        .iter()
        .filter_map(|a| tr.get(a.index).filter(|(k, _)| **k == a.key))
        .collect();
    let (key, first) = *items.first()?;
    let calls: Vec<&ToolActivity> = items
        .iter()
        .filter_map(|(_, item)| match item {
            Item::Tool(tool) => Some(tool.as_ref()),
            _ => None,
        })
        .collect();
    let parts = match first {
        Item::Tool(_) => tool_texts(&calls, env, Room::default(), false),
        _ => match texts_at(first, env, &ReadContext::default()) {
            Texts::Exact(parts) => Some(parts),
            Texts::Gap(_) => None,
        },
    }?;
    parts
        .iter()
        .any(|part| part.gutter && (part.text.starts_with("+ ") || part.text.starts_with("− ")))
        .then(|| key.clone())
}

impl ActivityController {
    /// Something is in focus: the mode layer gives this controller the keys.
    pub fn is_active(&self) -> bool {
        self.focused.value().is_some()
    }

    /// Lets go of the focus.
    pub fn leave(&self) {
        self.focused.set_value(None);
    }

    /// F4: the walk begins at the last disclosure (nothing to walk: nothing happens), or ends.
    pub fn toggle(&self, walk: &Walk) {
        if self.is_active() {
            self.leave();
        } else if let Some(last) = walk.targets.len().checked_sub(1) {
            self.go(walk, last);
        }
    }

    /// A tap on a disclosure: it opens or closes, and the focus is on it.
    pub fn tap(&self, open: &OpenSet, what: Opened) {
        toggle(open, what.clone());
        self.focused.set_value(Some(what));
    }

    /// A key while the walk is on; true when it is taken. A key the walk has no use for lets go
    /// of the focus and goes on to the composer (ordinary text resumes composing).
    pub fn key(&self, key: &KeyPress, walk: &Walk) -> bool {
        let Some(now) = self.focused.value() else {
            return false;
        };
        if pressed(&walk.keys, GLOBAL_FOCUS_ACTIVITY, key) {
            self.leave();
            return true;
        }
        let Some(at) = walk.targets.iter().position(|(what, _)| *what == now) else {
            self.leave();
            return false;
        };
        let last = walk.targets.len() - 1;
        let keys = &walk.keys;
        let is = |id| pressed(keys, id, key);
        if is(LIST_CANCEL) {
            self.leave();
        } else if is(LIST_ACCEPT) {
            toggle(&walk.open, now);
        } else if is(LIST_MOVE_RIGHT) || is(LIST_MOVE_LEFT) {
            // `→` opens what is shut and `←` shuts what is open; neither toggles twice
            if walk.open.value().contains(&now) != is(LIST_MOVE_RIGHT) {
                toggle(&walk.open, now);
            }
        } else if is(LIST_MOVE_UP) {
            self.go(walk, at.saturating_sub(1));
        } else if is(LIST_MOVE_DOWN) {
            self.go(walk, (at + 1).min(last));
        } else if is(LIST_PAGE_UP) {
            self.go(walk, at.saturating_sub(PAGE));
        } else if is(LIST_PAGE_DOWN) {
            self.go(walk, (at + PAGE).min(last));
        } else if is(LIST_JUMP_TOP) {
            self.go(walk, 0);
        } else if is(LIST_JUMP_BOTTOM) {
            self.go(walk, last);
        } else {
            self.leave();
            return false;
        }
        true
    }

    /// The focus on target `index`, shown by the list.
    fn go(&self, walk: &Walk, index: usize) {
        let (what, row) = walk.targets[index].clone();
        walk.reveal(row);
        self.focused.set_value(Some(what));
    }
}

/// The footer while the walk is on: `↑ previous · ↓ next · enter expand · esc back`, the keys as
/// the keymap names them, the walking keys dropped first where the width asks. Nothing (no row)
/// while nothing is in focus.
#[derive(Clone)]
pub struct ActivityFooter {
    pub activity: ActivityController,
    pub open: OpenSet,
}

impl PartialEq for ActivityFooter {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.activity.focused, &other.activity.focused)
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
        let both = <dyn Listenable>::merge([
            Some(activity.focused.clone() as Rc<dyn Listenable>),
            Some(open.clone() as Rc<dyn Listenable>),
        ]);
        ListenableBuilder::new(Rc::new(both), move |_, _| {
            let Some(now) = activity.focused.value() else {
                return SizedBox::shrink().into();
            };
            let toggling = if open.value().contains(&now) {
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
    }
}
