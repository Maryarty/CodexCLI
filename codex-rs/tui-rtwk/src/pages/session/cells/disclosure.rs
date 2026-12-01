//! The disclosure of an activity cell (oracle transcript_view/layout.rs
//! `activity_layout`, text.rs `with_control`): the cell's rows, then a
//! control (`+ Show details`, `− Hide details`) a quarter of the width in, at
//! most four columns. Built on `ExpansionTile` + `ExpansionController`: tap,
//! Enter, Space, `←` and `→` are the tile's own, and the open state drives
//! the controller one-way (`did_update_widget`), while the tile reports user
//! changes back only through `on_expansion_changed`.
//!
//! The door to F4: a row of the transcript puts its cell in a `tile_with`, which says which cell it
//! is, whether it is open and in focus, and gives its control the node F4 walks to; a cell reads
//! `expanded` and `focused`, and its control calls the owner's toggle, so a key reaches it as a tap
//! does. The cell's own flag stays for a cell outside a tile (the sheets, the tests).

use std::time::Duration;

use rtwk::focus::FocusNode;
use rtwk::gestures::{AbsorbPointer, ExcludeSelection, GestureDetector, PointerEvent};
use rtwk::layout::{
    Column, CrossAxisAlignment, EdgeInsets, ExpansionController, ExpansionTile, MainAxisSize,
    Padding, SizedBox,
};
use rtwk::provider::Provider;
use rtwk::style::{Attrs, Style, Theme};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State, StatefulWidget, Str, impl_widget};

use codex_tui_core::threads::ItemKey;

use super::text::{Part, Room};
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
            && self.node == other.node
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

/// `content` with the control beneath it; a tap or key on the control flips `expanded` through
/// `ExpansionTile` (`on_expansion_changed`). Only the control takes the tap (the oracle's
/// `toggle_disclosure_at`: the control's row): the rows above it are the selection's, a click on a
/// line of the output selects it.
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
        let toggle = tile.toggle.clone();
        let on_change = cx.callback_with(move |_, _: bool, cx| {
            cx.emit(&toggle, ());
            Rebuild::No
        });
        ControlTile {
            label: label.into(),
            style,
            expanded: tile.open,
            node: Some(tile.node.clone()),
            on_change,
        }
        .into()
    } else {
        ControlTile {
            label: label.into(),
            style,
            expanded,
            node: None,
            on_change: cx.map(|on: bool| on),
        }
        .into()
    };
    Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .child(content)
        .child(control)
        .into()
}

/// The disclosure control row built on `ExpansionTile` + `ExpansionController`.
///
/// The owner's `expanded` drives `controller.set_expanded` one-way in `did_update_widget`; user
/// taps and keys flip the tile's controller and reach the owner only through
/// `on_expansion_changed` when the new value differs from `expanded`.
#[derive(Clone)]
struct ControlTile {
    label: String,
    style: Style,
    expanded: bool,
    node: Option<FocusNode>,
    on_change: Handler<bool>,
}

impl PartialEq for ControlTile {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label
            && self.style == other.style
            && self.expanded == other.expanded
            && self.node == other.node
            && self.on_change == other.on_change
    }
}

struct ControlTileState {
    controller: ExpansionController,
}

impl StatefulWidget for ControlTile {
    type State = ControlTileState;

    fn create_state(&self) -> ControlTileState {
        ControlTileState {
            controller: ExpansionController::new(self.expanded),
        }
    }
}

impl_widget!(stateful eq ControlTile);

#[derive(Clone, Copy, PartialEq, Eq)]
enum ControlMsg {
    Changed(bool),
    Tap,
}

impl State for ControlTileState {
    type Widget = ControlTile;
    type Msg = ControlMsg;

    fn did_update_widget(&mut self, _: &ControlTile, w: &ControlTile, _: &mut Cx<'_, Self>) {
        if self.controller.expanded() != w.expanded {
            self.controller.set_expanded(w.expanded);
        }
    }

    fn dispose(&mut self) {
        self.controller.dispose();
    }

    fn update(&mut self, msg: ControlMsg, w: &ControlTile, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            ControlMsg::Changed(on) => {
                if on != w.expanded {
                    cx.emit(&w.on_change, on);
                }
            }
            ControlMsg::Tap => {
                self.controller.toggle();
                if let Some(node) = &w.node {
                    node.request_focus();
                }
            }
        }
        Rebuild::No
    }

    fn build(&self, w: &ControlTile, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (mark, rest, pad_adjust) = split_mark(&w.label);
        let mut data = (*Theme::of(cx)).clone();
        data.glyphs.collapsed = Str::Static(mark);
        data.glyphs.expanded = Str::Static(mark);
        data.muted = w.style.clone();
        data.primary = w.style.clone();

        let mut tile = ExpansionTile::new(
            Text::new(rest).style(w.style.clone()),
            SizedBox::new(Some(0), Some(0), None),
        )
        .controller(self.controller.clone())
        .duration(Duration::ZERO)
        .indent(0)
        .header_style(w.style.clone())
        .hover_style(Style::new())
        .on_expansion_changed(cx.map(ControlMsg::Changed));
        if let Some(node) = &w.node {
            tile = tile.focus_node(node.clone());
        }
        let body: AnyWidget = if w.node.is_some() {
            // Focus on release, not press (`Pressable`'s): the activity hint bar takes a row from
            // a standalone transcript and shifts the control out from under the pointer before up.
            GestureDetector::new()
                .on_tap(cx.map(|_: PointerEvent| ControlMsg::Tap))
                .child(AbsorbPointer::new().child(tile))
                .into()
        } else {
            tile.into()
        };
        let themed: AnyWidget = Theme::new(data, ExcludeSelection::new(body)).into();
        let row = move |width: i32| {
            let left = ((width / 4).min(4) - pad_adjust).max(0);
            Padding::new(EdgeInsets::only(left, 0, 0, 0), themed.clone()).into()
        };
        match Room::told(cx) {
            Some(width) => row(width),
            None => LayoutBuilder::new(move |_, room| row(room.max_width)).into(),
        }
    }
}

/// The two gutter `Text` nodes `ExpansionTile` mounts for `label`: its mark (`"+ "`, `"− "` or
/// `" "`) and the label text behind it (`text_contract`).
pub(super) fn parts(label: &str) -> [Part; 2] {
    let (mark, rest, _) = split_mark(label);
    [Part::gutter(format!("{mark} ")), Part::gutter(rest)]
}

/// Splits a leading `+ ` or `− ` mark from `label` so `ExpansionTile` paints it as its glyph.
/// Labels without a leading mark keep an empty glyph (one leading space from the tile, taken off
/// the row's left padding).
fn split_mark(label: &str) -> (&'static str, String, i32) {
    if let Some(rest) = label.strip_prefix("+ ") {
        ("+", rest.to_owned(), 0)
    } else if let Some(rest) = label.strip_prefix("\u{2212} ") {
        ("\u{2212}", rest.to_owned(), 0)
    } else {
        ("", label.to_owned(), 1)
    }
}

#[cfg(test)]
mod tests {
    use rtwk::app::AppView;
    use rtwk::focus::FocusNode;
    use rtwk::style::Style;
    use rtwk_test::{Options, Tester};

    use super::{ControlTile, Part, parts};

    #[test]
    fn control_tile_rebinds_when_focus_node_changes() {
        struct Host {
            node: FocusNode,
            expanded: bool,
        }
        let a = FocusNode::new();
        let b = FocusNode::new();
        let mut tester = Tester::with(Options::new().size(30, 4));
        tester.pump_app(AppView::new(
            Host {
                node: a,
                expanded: false,
            },
            |app, cx| {
                ControlTile {
                    label: if app.expanded {
                        "\u{2212} Hide details"
                    } else {
                        "+ Show details"
                    }
                    .into(),
                    style: Style::new(),
                    expanded: app.expanded,
                    node: Some(app.node.clone()),
                    on_change: cx.on_with(|app, on: bool, _| app.expanded = on),
                }
                .into()
            },
        ));
        let next = b.clone();
        tester.update_app(move |app: &mut Host, _| app.node = next);
        tester.pump();
        b.request_focus();
        tester.pump();
        tester.press("enter");
        tester.pump();
        tester.read_app(|app: &Host| assert!(app.expanded));
    }

    #[test]
    fn disclosure_parts_match_expansion_tile_nodes() {
        assert_eq!(
            parts("+ Show details"),
            [Part::gutter("+ "), Part::gutter("Show details")]
        );
        assert_eq!(
            parts("\u{2212} Hide details"),
            [Part::gutter("\u{2212} "), Part::gutter("Hide details")]
        );
        assert_eq!(
            parts("Details"),
            [Part::gutter(" "), Part::gutter("Details")]
        );
    }
}
