//! The disclosure of an activity cell (oracle transcript_view/layout.rs
//! `activity_layout`, text.rs `with_control`): the cell's rows, then a
//! control (`+ Show details`, `− Hide details`) a quarter of the width in, at
//! most four columns. Flutter: the content and its `TextButton` (a `Pressable`: tap, Enter and
//! Space), the cell's `State` holding `expanded` as an `ExpansionTile` does.
//!
//! The door to F4: a row of the transcript puts its cell in a `tile_with`, which says which cell it
//! is, whether it is open and in focus, and gives its control the node F4 walks to; a cell reads
//! `expanded` and `focused`, and its control calls the owner's toggle, so a key reaches it as a tap
//! does. The cell's own flag stays for a cell outside a tile (the sheets, the tests).

use rtwk::controls::Pressable;
use rtwk::focus::{Focus, FocusNode, KeyBindings};
use rtwk::gestures::{ExcludeSelection, GestureDetector, PointerEvent};
use rtwk::layout::{Column, CrossAxisAlignment, EdgeInsets, MainAxisSize, Padding};
use rtwk::provider::Provider;
use rtwk::style::Attrs;
use rtwk::style::Style;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State};

use codex_tui_core::threads::ItemKey;

use super::text::Room;
use crate::app::theme::Tokens;

/// What a row tells the disclosing cell in it: which item it is, whether it is open and in
/// focus, and what a tap on its control does (the owner of the answer decides).
#[derive(Clone)]
pub struct Tile {
    key: ItemKey,
    open: bool,
    focused: bool,
    /// The node the cell's control takes the focus by: F4's stop.
    node: FocusNode,
    toggle: Handler<()>,
}

impl PartialEq for Tile {
    fn eq(&self, other: &Tile) -> bool {
        self.key == other.key
            && self.open == other.open
            && self.focused == other.focused
            && self.toggle == other.toggle
    }
}

/// `cell` as the disclosing cell of the item `key`, `open` or not, `focused` when `node` has the
/// focus: its control, mounted on `node`, emits `toggle` (a tap, Enter, Space, `←` and `→`), and
/// the owner builds the row again with the new answer. A cell that draws no control never mounts
/// `node`.
pub fn tile_with(
    key: ItemKey,
    open: bool,
    focused: bool,
    node: FocusNode,
    toggle: Handler<()>,
    cell: AnyWidget,
) -> AnyWidget {
    Provider::value(Tile {
        key,
        open,
        focused,
        node,
        toggle,
    })
    .child(cell)
    .into()
}

/// Whether the cell is open: the owner's answer under a `tile_with`, else `local`, the cell's own flag.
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
    let control: AnyWidget = if let Some(tile) = Provider::<Tile>::maybe_of(cx, false) {
        // in focus the control is the accent, bold and no longer dim
        let style = if tile.focused {
            Tokens::of(cx).accent().attrs(Attrs::BOLD)
        } else {
            style
        };
        let row = control(cx, label.into(), style);
        let (open, toggle, node) = (tile.open, tile.toggle.clone(), tile.node.clone());
        // the focus comes with the tap, not with the press (`Pressable`'s): the hint row it
        // brings can take a row from the transcript and move the control from under the pointer
        // before the button is released
        let tapped = {
            let (toggle, node) = (toggle.clone(), node.clone());
            cx.callback_with(move |_, _: PointerEvent, cx| {
                cx.emit(&toggle, ());
                node.request_focus();
                Rebuild::No
            })
        };
        let press = GestureDetector::new().on_tap(tapped).child(row);
        // F4's stop: the keys of an `ExpansionTile`'s header
        let flip = |on: bool| {
            let toggle = toggle.clone();
            cx.callback_with(move |_, _: (), cx| {
                if open != on {
                    cx.emit(&toggle, ());
                }
                Rebuild::No
            })
        };
        let keys = KeyBindings::new(
            [
                ("enter", Some(toggle.clone())),
                ("space", Some(toggle.clone())),
                ("right", Some(flip(true))),
                ("left", Some(flip(false))),
            ],
            press,
        );
        Focus::new(keys).focus_node(node).into()
    } else {
        let row = control(cx, label.into(), style);
        let toggle = cx.send(!expanded);
        Pressable::new(move |_, _| row.clone())
            .bindings([("enter", Some(toggle.clone())), ("space", Some(toggle))])
            .on_tap(cx.map(move |_| !expanded))
            .into()
    };
    Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .child(content)
        .child(control)
        .into()
}

/// The control's row: indented a quarter of the width, at most four columns.
fn control<S>(cx: &mut Cx<'_, S>, label: String, style: Style) -> AnyWidget {
    let row = move |width: i32| {
        Padding::new(
            EdgeInsets::only((width / 4).min(4), 0, 0, 0),
            ExcludeSelection::new(Text::new(label.clone()).style(style.clone())),
        )
        .into()
    };
    match Room::told(cx) {
        Some(width) => row(width),
        None => LayoutBuilder::new(move |_, room| row(room.max_width)).into(),
    }
}
