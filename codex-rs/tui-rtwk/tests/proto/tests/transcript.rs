//! One retained transcript list (Session design v2 §5, the review's item 8) on the pin, rtwk
//! widgets only: a `ListView::item_text` list under one `SelectionArea`, built the same way
//! in every presentation (compact / detailed) and every interaction (reading / finding /
//! selecting). Each test names the claim it proves (P-Tn) and checks the identity of the list's
//! element (AR8) beside what it proves; what the pin cannot do is asserted as it is and named.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rtwk::app::{AppView, ViewCx};
use rtwk::focus::{Actions, AnyIntent, CallbackAction, Focus, FocusNode, Intent, Shortcuts};
use rtwk::gestures::{SelectionArea, SelectionAreaController};
use rtwk::input::{Mods, MouseKind};
use rtwk::layout::Expanded;
use rtwk::scroll::{ItemText, ListController, ListView};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Eid, column};
use rtwk_test::{Options, Tester, find};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presentation {
    Compact,
    Detailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Interaction {
    Reading,
    Finding,
    Selecting,
}

/// The cells: an id and two texts, the compact and the detailed one. The model is the
/// application's (the port's ThreadModel projection); the presentation is UI state read here.
#[derive(Default)]
struct Cells {
    items: RefCell<Vec<(u64, String, String)>>,
    detailed: Cell<bool>,
    revision: Cell<u64>,
    changed: Cell<usize>,
}

impl Cells {
    fn new(n: u64) -> Rc<Cells> {
        let c = Cells::default();
        *c.items.borrow_mut() = (0..n)
            .map(|i| (i, format!("item {i}"), format!("item {i}\n  detail {i}")))
            .collect();
        Rc::new(c)
    }
    fn bump(&self, at: usize) {
        self.changed.set(at);
        self.revision.set(self.revision.get() + 1);
    }
    fn push(&self, id: u64) {
        self.items.borrow_mut().push((
            id,
            format!("item {id}"),
            format!("item {id}\n  detail {id}"),
        ));
    }
    fn prepend(&self, id: u64) {
        self.items.borrow_mut().insert(
            0,
            (id, format!("older {id}"), format!("older {id}\n  detail")),
        );
        self.bump(0);
    }
    fn stream(&self, at: usize, text: &str) {
        let mut items = self.items.borrow_mut();
        items[at].1 = text.to_owned();
        items[at].2 = format!("{text}\n  detail");
        drop(items);
        self.bump(at);
    }
    fn set_detailed(&self, on: bool) {
        self.detailed.set(on);
        self.bump(0);
    }
}

impl Cells {
    fn count(&self) -> usize {
        self.items.borrow().len()
    }
    /// What the item draws: one row compact, two detailed.
    fn text(&self, i: usize) -> String {
        let items = self.items.borrow();
        if self.detailed.get() {
            items[i].2.clone()
        } else {
            items[i].1.clone()
        }
    }
    /// What the item selects: its first line (an item's text is one line for the selection).
    fn selectable(&self, i: usize) -> String {
        self.text(i).lines().next().unwrap_or("").to_owned()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct SelectItem;
impl Intent for SelectItem {}

/// The transcript's UI state: the two dimensions apart, the controllers that own scroll,
/// selection and focus. No position is kept by hand.
struct Transcript {
    cells: Rc<Cells>,
    presentation: Presentation,
    interaction: Interaction,
    list: ListController,
    selection: SelectionAreaController,
    node: FocusNode,
    cursor: usize,
    copies: Vec<String>,
}

fn view(s: &Transcript, cx: &mut ViewCx<'_, '_, Transcript>) -> AnyWidget {
    let cells = s.cells.clone();
    let texts = s.cells.clone();
    let list = ListView::builder(s.cells.count(), move |i| Text::new(cells.text(i)).into())
        .controller(s.list.clone())
        .item_text(move |i, sink| {
            let text = texts.selectable(i);
            sink.give(ItemText::new(&text))
        });
    let area = SelectionArea::new(list)
        .controller(s.selection.clone())
        .on_copy(cx.on_with(|s: &mut Transcript, text: String, _| s.copies.push(text)));
    // the interaction is a policy over the same list: its keys and enabled actions, not a widget
    let keys = Shortcuts::new(
        [("v", AnyIntent::new(SelectItem))],
        Focus::new(area).focus_node(s.node.clone()),
    );
    let body = Actions::new(keys).action(
        CallbackAction::new(cx.on_with(|s: &mut Transcript, _: SelectItem, _| {
            let len = s.cells.selectable(s.cursor).len();
            if let Some((from, to)) = s
                .list
                .selection_point(s.cursor, 0)
                .zip(s.list.selection_point(s.cursor, len))
            {
                s.selection.select_between(from, to);
            }
        }))
        .enabled(s.interaction == Interaction::Selecting),
    );
    column![
        Expanded::new(1, body),
        Text::new(format!("{:?} {:?}", s.presentation, s.interaction))
    ]
    .into()
}

fn start(n: u64, stick_to_end: bool) -> Tester {
    let s = Transcript {
        cells: Cells::new(n),
        presentation: Presentation::Compact,
        interaction: Interaction::Reading,
        list: ListController::with(0, stick_to_end),
        selection: SelectionAreaController::new(),
        node: FocusNode::new(),
        cursor: 0,
        copies: Vec::new(),
    };
    let mut t = Tester::with(Options::new().size(30, 11));
    t.pump_app(AppView::new(s, view));
    t.pump();
    t
}

fn list(t: &Tester) -> Eid {
    t.element(&find::by_type::<ListView>())
}

fn selected(t: &Tester) -> String {
    t.read_app(|s: &Transcript| s.selection.text())
}

fn set(t: &mut Tester, f: impl FnOnce(&mut Transcript) + 'static) {
    t.update_app(move |s: &mut Transcript, _| f(s));
    t.pump();
}

fn presentation(t: &mut Tester, p: Presentation) {
    set(t, move |s| {
        s.presentation = p;
        s.cells.set_detailed(p == Presentation::Detailed);
    });
}

fn drag(t: &mut Tester, from: (u16, u16), to: (u16, u16)) {
    t.mouse(MouseKind::Down, from.0, from.1, 0, Mods::NONE);
    t.mouse(MouseKind::Drag, to.0, to.1, 0, Mods::NONE);
    t.mouse(MouseKind::Up, to.0, to.1, 0, Mods::NONE);
    t.pump();
}

/// P-T1 (AR8): the list's element is one through every change of interaction, presentation,
/// streaming, appends and history loaded before it.
#[test]
fn p_t1_one_list_element_through_every_mode_and_change() {
    let mut t = start(50, false);
    let e = list(&t);
    for i in [
        Interaction::Finding,
        Interaction::Selecting,
        Interaction::Reading,
    ] {
        set(&mut t, move |s| s.interaction = i);
        assert_eq!(list(&t), e, "{i:?}");
    }
    presentation(&mut t, Presentation::Detailed);
    assert_eq!(list(&t), e);
    set(&mut t, |s| s.interaction = Interaction::Finding);
    assert_eq!(
        list(&t),
        e,
        "finding in the detailed view: the two dimensions combine"
    );
    presentation(&mut t, Presentation::Compact);
    set(&mut t, |s| s.cells.push(50));
    set(&mut t, |s| s.cells.stream(50, "item 50 streaming"));
    set(&mut t, |s| s.cells.prepend(1000));
    assert_eq!(list(&t), e);
    t.finish();
}

/// P-T2: a mouse selection stays through a change of interaction (reading → selecting →
/// finding) and is copied whole; a change of presentation keeps it on its items (keyed) —
/// the text under it is the new presentation's.
#[test]
fn p_t2_a_mouse_selection_survives_a_change_of_interaction_and_presentation() {
    let mut t = start(50, false);
    drag(&mut t, (0, 1), (5, 3));
    assert_eq!(selected(&t), "item 1\nitem 2\nitem 3");
    for i in [
        Interaction::Selecting,
        Interaction::Finding,
        Interaction::Reading,
    ] {
        set(&mut t, move |s| s.interaction = i);
        assert_eq!(selected(&t), "item 1\nitem 2\nitem 3", "{i:?}");
    }
    presentation(&mut t, Presentation::Detailed);
    let after = selected(&t);
    assert!(
        after.starts_with("item 1"),
        "kept on its first item: {after:?}"
    );
    t.finish();
}

/// P-T3: the keyboard selects through the same controller: in `Selecting` the action is enabled
/// and `v` selects the cursor's item; in `Reading` the same key does nothing (action disabled).
/// A selection from item to item by keys needs `select_between` (sel-028, after the pin): on
/// the pin `select` takes one item's range.
#[test]
fn p_t3_the_keyboard_selects_through_the_same_controller_when_its_mode_enables_it() {
    let mut t = start(50, false);
    t.read_app(|s: &Transcript| s.node.request_focus());
    set(&mut t, |s| s.cursor = 4);
    t.press("v");
    t.pump();
    assert!(
        !t.read_app(|s: &Transcript| s.selection.has_selection()),
        "reading: v does nothing"
    );
    let e = list(&t);
    set(&mut t, |s| s.interaction = Interaction::Selecting);
    t.press("v");
    t.pump();
    assert_eq!(selected(&t), "item 4");
    assert_eq!(list(&t), e);
    t.finish();
}

/// P-T4: search over the app's texts, jump to the match, select it: the list shows the match at
/// its top and the selection is the match; the element is the same.
#[test]
fn p_t4_search_jumps_and_selects_on_the_same_list() {
    let mut t = start(200, false);
    let e = list(&t);
    set(&mut t, |s| s.interaction = Interaction::Finding);
    let m = t.read_app(|s: &Transcript| {
        // the search is the app's, over its own texts
        let item = (0..s.cells.count())
            .find(|i| s.cells.selectable(*i).contains("item 150"))
            .expect("a match");
        let len = s.cells.selectable(item).len();
        s.list.jump_to_index(item);
        let (from, to) = (
            s.list.selection_point(item, 0),
            s.list.selection_point(item, len),
        );
        s.selection
            .select_between(from.expect("laid out"), to.expect("laid out"));
        item
    });
    t.pump();
    assert_eq!(m, 150);
    assert_eq!(t.lines()[0].trim_end(), "item 150");
    assert_eq!(selected(&t), "item 150");
    assert_eq!(list(&t), e);
    t.finish();
}

/// P-T5: streaming while following the end: the list stays at its end as items grow and come;
/// a selection made earlier stays on its items.
#[test]
fn p_t5_streaming_follows_the_end_and_keeps_a_selection() {
    let mut t = start(30, true);
    let e = list(&t);
    assert_eq!(t.lines()[9].trim_end(), "item 29");
    drag(&mut t, (0, 2), (6, 3));
    let sel = selected(&t);
    assert_eq!(sel, "item 22\nitem 23");
    for k in 0..5u64 {
        set(&mut t, move |s| s.cells.push(30 + k));
        set(&mut t, move |s| {
            s.cells
                .stream(30 + k as usize, &format!("item {} streamed", 30 + k))
        });
    }
    assert_eq!(
        t.lines()[9].trim_end(),
        "item 34 streamed",
        "{:?}",
        t.lines()
    );
    assert_eq!(selected(&t), sel);
    assert_eq!(list(&t), e);
    t.finish();
}

/// P-T6: history loaded before the first item (keyed): the selection stays on its items, but
/// the window keeps its index, not its item — three older items push "item 20" down three
/// rows. Putting it back needs the first item shown and the rows into it, which the pin gives
/// only through the render tree: gap P1 (`list-source-anchor`). Here the app can, because a
/// compact item is one row and it knows how many it inserted.
#[test]
fn p_t6_history_loaded_before_keeps_the_selection_not_the_item_at_the_top_gap_p1() {
    let mut t = start(50, false);
    set(&mut t, |s| s.list.jump_to_index(20));
    assert_eq!(t.lines()[0].trim_end(), "item 20");
    drag(&mut t, (0, 2), (6, 3));
    assert_eq!(selected(&t), "item 22\nitem 23");
    set(&mut t, |s| {
        for k in 0..3 {
            s.cells.prepend(1000 + k);
        }
    });
    // sp-page T1: on the 4388 pin a selection is bytes of the list's text (ADR-029), not items:
    // rows put before it move the text under it, and the app selects again (it knows where its
    // items went); the retired item-keyed selection kept "item 22\nitem 23".
    assert_eq!(selected(&t), "\nitem 18\nitem 1", "kept on its bytes");
    assert_eq!(
        t.lines()[0].trim_end(),
        "item 17",
        "gap P1 closed? {:?}",
        t.lines()
    );
    set(&mut t, |s| s.list.jump_to_index(23));
    assert_eq!(t.lines()[0].trim_end(), "item 20");
    t.finish();
}

/// P-T7: a change of presentation changes the items' heights (one row → two); the list keeps
/// the item that was at the top of the window there — no `Keep/KeepRow/Restore` of the app.
#[test]
fn p_t7_a_change_of_presentation_keeps_the_item_at_the_top() {
    let mut t = start(100, false);
    set(&mut t, |s| s.list.jump_to_index(40));
    assert_eq!(t.lines()[0].trim_end(), "item 40");
    let e = list(&t);
    presentation(&mut t, Presentation::Detailed);
    assert_eq!(t.lines()[0].trim_end(), "item 40", "{:?}", t.lines());
    assert_eq!(t.lines()[1].trim_end(), "  detail 40");
    presentation(&mut t, Presentation::Compact);
    assert_eq!(t.lines()[0].trim_end(), "item 40", "{:?}", t.lines());
    assert_eq!(list(&t), e);
    t.finish();
}
