//! The disclosure of an activity cell (oracle transcript_view/layout.rs
//! `activity_layout`, text.rs `with_control`): the cell's rows, then a
//! control (`+ Show details`, `− Hide details`) a quarter of the width in, at
//! most four columns. Flutter: the content and its `TextButton` (a `Pressable`: tap, Enter and
//! Space), the cell's `State` holding `expanded` as an `ExpansionTile` does.
//!
//! The door to F4: a row of the transcript puts its cell in a `tile`, which says which cell it is
//! and holds the thread's `Activity` above it; a cell reads `expanded` and `focused`, and its
//! control goes through the controller, so a key reaches it as a tap does (a tap puts the focus on
//! the cell, as F4 does). The cell's own flag stays for a cell outside a tile (the sheets, the
//! tests).

use std::rc::Rc;

use rtwk::controls::Pressable;
use rtwk::focus::FocusNode;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::{ExcludeSelection, PointerEvent};
use rtwk::layout::{Column, CrossAxisAlignment, EdgeInsets, MainAxisSize, Padding};
use rtwk::provider::Provider;
use rtwk::style::Attrs;
use rtwk::style::Style;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, LayoutBuilder, State};

use codex_tui_core::threads::ItemKey;

use crate::app::theme::Tokens;
use crate::pages::session::transcript::activity_focus::Activity;

/// What a row tells the disclosing cell in it: which item it is, whether it is open and in
/// focus, and what a tap on its control does (the owner of the answer decides).
#[derive(Clone)]
pub struct Tile {
    key: ItemKey,
    open: bool,
    focused: bool,
    /// The node the cell's control takes the focus by: F4's stop (the new transcript). None: the
    /// control is a mouse control and the focus is the owner's.
    node: Option<FocusNode>,
    toggle: Rc<dyn Fn()>,
    /// The cell says it has a control (the old transcript's F4 list; the new one reads its plan).
    seen: Option<Rc<dyn Fn()>>,
}

impl PartialEq for Tile {
    /// The callbacks of one owner do the same: only what the cell reads decides.
    fn eq(&self, other: &Tile) -> bool {
        self.key == other.key && self.open == other.open && self.focused == other.focused
    }
}

/// `cell` as the disclosing cell of the item `key`, `open` or not, `focused` when `node` has the
/// focus: its control, mounted on `node`, calls `toggle` (a tap, Enter, Space, `←` and `→`), and
/// the owner builds the row again with the new answer. A cell that draws no control never mounts
/// `node`.
pub fn tile_with(
    key: ItemKey,
    open: bool,
    focused: bool,
    node: FocusNode,
    toggle: Rc<dyn Fn()>,
    cell: AnyWidget,
) -> AnyWidget {
    Provider::value(Tile {
        key,
        open,
        focused,
        node: Some(node),
        toggle,
        seen: None,
    })
    .child(cell)
    .into()
}

/// `cell` as the disclosing cell of the item `key`: it builds again when the thread's controller
/// opens or closes it or moves the focus, and reads `expanded` and `focused` from the controller.
pub fn tile(activity: &Activity, key: ItemKey, cell: AnyWidget) -> AnyWidget {
    let activity = activity.clone();
    ListenableBuilder::new(activity.listenable(), move |_, _| {
        let (toggled, noted, id) = (activity.clone(), activity.clone(), key.clone());
        let toggle_key = key.clone();
        Provider::value(Tile {
            key: key.clone(),
            open: activity.disclosed().is_open(&key),
            focused: activity.is_focused(std::slice::from_ref(&key)),
            node: None,
            toggle: Rc::new(move || toggled.toggle_cell(&toggle_key)),
            seen: Some(Rc::new(move || noted.disclosed().note(&id))),
        })
        .child(cell.clone())
        .into()
    })
    .into()
}

/// Whether the cell is open: the thread's answer under a `tile`, else `local`, the cell's own flag.
/// The cell builds again when the answer changes.
pub fn expanded<S>(cx: &mut Cx<'_, S>, local: bool) -> bool {
    Provider::<Tile>::maybe_of(cx, true).map_or(local, |tile| tile.open)
}

/// Whether the thread has the focus on the cell (F4, or a tap on its control): its first row is
/// underlined and its control drawn in the accent (oracle `render_disclosure`). Never outside a
/// tile.
pub fn focused<S>(cx: &mut Cx<'_, S>) -> bool {
    Provider::<Tile>::maybe_of(cx, true).is_some_and(|tile| tile.focused)
}

/// `content` with the control beneath it; a tap on the control flips `expanded` through the
/// cell state's `update` (its message is the new value). Only the control takes the tap (the
/// oracle's `toggle_disclosure_at`: the control's row): the rows above it are the selection's, a
/// click on a line of the output selects it.
pub fn disclosing<S: State<Msg = bool>>(
    cx: &mut Cx<'_, S>,
    content: AnyWidget,
    label: impl Into<String>,
    style: Style,
    expanded: bool,
) -> AnyWidget {
    // under a tile the control opens and closes the cell through the thread's controller, as a
    // key does; the cell reads the answer back with `expanded`
    let control = if let Some(tile) = Provider::<Tile>::maybe_of(cx, false) {
        if let Some(seen) = &tile.seen {
            seen();
        }
        // in focus the control is the accent, bold and no longer dim
        let style = if tile.focused {
            Tokens::of(cx).accent().attrs(Attrs::BOLD)
        } else {
            style
        };
        let row = control(label.into(), style);
        let tap = tile.toggle.clone();
        let press = Pressable::new(move |_, _| row.clone())
            .on_tap(cx.callback(move |_, _: PointerEvent| tap()));
        match tile.node.clone() {
            // F4's stop: the keys of an `ExpansionTile`'s header
            Some(node) => {
                let (open, toggle) = (tile.open, tile.toggle.clone());
                let flip = |on: bool| {
                    let toggle = toggle.clone();
                    cx.callback(move |_, _: ()| {
                        if open != on {
                            toggle();
                        }
                    })
                };
                let switch = {
                    let toggle = toggle.clone();
                    cx.callback(move |_, _: ()| toggle())
                };
                press.focus_node(Some(node)).bindings([
                    ("enter", Some(switch.clone())),
                    ("space", Some(switch)),
                    ("right", Some(flip(true))),
                    ("left", Some(flip(false))),
                ])
            }
            // a control of the mouse: the composer keeps the keys, and the focus on a cell is the
            // old transcript's own (`activity_focus`), whose Enter toggles it
            None => press.can_request_focus(false),
        }
    } else {
        let row = control(label.into(), style);
        let toggle = cx.send(!expanded);
        Pressable::new(move |_, _| row.clone())
            .bindings([("enter", Some(toggle.clone())), ("space", Some(toggle))])
            .on_tap(cx.map(move |_| !expanded))
    };
    Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .child(content)
        .child(control)
        .into()
}

/// The control's row: indented a quarter of the width, at most four columns.
fn control(label: String, style: Style) -> AnyWidget {
    LayoutBuilder::new(move |_, room| {
        let indent = (room.max_width / 4).min(4);
        Padding::new(
            EdgeInsets::only(indent, 0, 0, 0),
            ExcludeSelection::new(Text::new(label.clone()).style(style.clone())),
        )
        .into()
    })
    .into()
}
