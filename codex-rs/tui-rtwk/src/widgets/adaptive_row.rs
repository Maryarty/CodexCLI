//! A child that comes in several forms, and a row that gives way by priority:
//! what a `Row` of `Flexible`s cannot do (neither it nor `Wrap` leaves a child out), and what
//! Flutter writes as a `MultiChildRenderObjectWidget` that asks its children's intrinsic sizes
//! (`OverflowBar`, `NavigationToolbar`). Written on the public `rtwk::render` facade; the
//! probe is `arch-gap-proof-layout` (1e07df46c).
//!
//! - [`Adaptive`]: one child in several forms, widest first. Given `w` cells it shows the
//!   widest form no wider than `w`, and nothing when none fits (SwiftUI's `ViewThatFits`).
//! - [`AdaptiveRow`]: [`Adaptive`] children side by side in a start group and an end group,
//!   a separator between two shown children of a group, one free cell at least between the
//!   groups; on one line, or on two when the host allows two and one would leave out an
//!   `essential` child. When the children do not fit the row first takes the steps the
//!   children name (`steps`: at rank `r` this child goes to its next form, or leaves after its
//!   last), lowest rank first, each only while its line overflows; a line that still overflows
//!   is filled again by `keep` (highest first), each child at its narrowest form.
//!
//! The app says what each child is (its forms, ranks, keep, line); the row counts no width of its
//! own, it asks the children. The fit runs in layout, so a child that changes is rebuilt alone
//! and the row is laid out again. A child (or separator) not shown is laid out zero cells
//! wide, so the default hit test passes it by.

use rtwk::render::{
    BoxConstraints, Change, ChildModel, IntrinsicCx, LayoutCx, PaintCx, RenderError, RenderId,
    RenderObject, Size,
};
use rtwk::{AnyWidget, Children, Cx, RenderObjectWidget, impl_widget};

/// How an [`Adaptive`] gives way in an [`AdaptiveRow`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Give {
    /// In the end group (right), else the start group (left).
    pub end: bool,
    /// Who stays when a line is filled again: the highest first.
    pub keep: i32,
    /// `steps[i]`: the rank at which form `i` gives way to form `i + 1`, or the child leaves
    /// when `i` is its last form. Fewer steps than forms: the later forms are reached only by
    /// the refill.
    pub steps: Vec<i32>,
    /// The line it takes when the row uses two (0 upper, 1 lower).
    pub line: u8,
    /// A second line opens to keep it.
    pub essential: bool,
    /// Wider than the room, its last form is cut to the room instead of leaving.
    pub cut: bool,
    /// Alone in the end group, with room to spare, it stands this many cells off the edge.
    pub inset: i32,
}

/// One child in several forms, widest first (see the module).
#[derive(Clone, Debug, PartialEq)]
pub struct Adaptive {
    forms: Vec<AnyWidget>,
    give: Give,
}

impl Adaptive {
    pub fn new(forms: impl IntoIterator<Item = AnyWidget>) -> Adaptive {
        Adaptive {
            forms: forms.into_iter().collect(),
            give: Give::default(),
        }
    }
    pub fn end(mut self) -> Self {
        self.give.end = true;
        self
    }
    pub fn keep(mut self, keep: i32) -> Self {
        self.give.keep = keep;
        self
    }
    pub fn steps(mut self, ranks: impl IntoIterator<Item = i32>) -> Self {
        self.give.steps = ranks.into_iter().collect();
        self
    }
    pub fn lower(mut self) -> Self {
        self.give.line = 1;
        self
    }
    pub fn essential(mut self) -> Self {
        self.give.essential = true;
        self
    }
    pub fn cut(mut self) -> Self {
        self.give.cut = true;
        self
    }
    pub fn inset(mut self, cells: i32) -> Self {
        self.give.inset = cells;
        self
    }
}

impl RenderObjectWidget for Adaptive {
    type Object = RenderAdaptive;
    fn create_render_object(&self, _: &mut Cx<'_>) -> RenderAdaptive {
        RenderAdaptive {
            give: self.give.clone(),
            ..RenderAdaptive::default()
        }
    }
    fn update_render_object(&self, _: &mut Cx<'_>, o: &mut RenderAdaptive) -> Change {
        if o.give == self.give {
            return Change::None;
        }
        o.give = self.give.clone();
        // the row reads it; a child it left out is no relayout boundary, so the mark climbs
        Change::Layout
    }
    fn children(&self) -> Children<'_> {
        Children::Many(&self.forms)
    }
}
impl_widget!(render eq Adaptive);

#[derive(Debug, Default)]
pub struct RenderAdaptive {
    give: Give,
    /// The forms' widths, as the last intrinsic question or layout found them.
    widths: Vec<i32>,
    shown: Option<RenderId>,
}

fn kids(first: Option<RenderId>, next: impl Fn(RenderId) -> Option<RenderId>) -> Vec<RenderId> {
    std::iter::successors(first, |&c| next(c)).collect()
}

/// Laid out in no room, so neither painted nor hit; loose, so it is no relayout boundary and a
/// change in it climbs to the parent.
fn hide(cx: &mut LayoutCx<'_>, child: RenderId) {
    let _ = cx.layout_child_sized(child, BoxConstraints::new(0, 0, 0, 1));
}

impl RenderObject for RenderAdaptive {
    fn child_model(&self) -> ChildModel {
        ChildModel::Many
    }

    fn perform_layout(
        &mut self,
        cx: &mut LayoutCx<'_>,
        c: BoxConstraints,
    ) -> Result<Size, RenderError> {
        let forms = kids(cx.first_child(), |k| cx.next_sibling(k));
        self.widths = forms
            .iter()
            .map(|&f| cx.max_intrinsic_width(f, 1))
            .collect();
        let widest_fit = self.widths.iter().position(|&w| w > 0 && w <= c.max_width);
        let cut = self.give.cut.then(|| self.widths.len().checked_sub(1));
        let pick = widest_fit.or(cut.flatten().filter(|&i| self.widths[i] > 0));
        self.shown = pick.map(|i| forms[i]);
        let mut size = Size::new(c.constrain_width(0), c.constrain_height(0));
        for (i, &form) in forms.iter().enumerate() {
            if Some(i) == pick {
                let wide = self.widths[i].min(c.max_width);
                let room = BoxConstraints::new(0, wide, 0, c.max_height.max(1));
                size = c.constrain(cx.layout_child_sized(form, room));
            } else {
                hide(cx, form);
            }
        }
        Ok(size)
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_>) -> Result<(), RenderError> {
        if let Some(shown) = self.shown {
            cx.paint_child(shown);
        }
        Ok(())
    }

    fn compute_max_intrinsic_width(&mut self, cx: &mut IntrinsicCx<'_>, height: i32) -> i32 {
        let forms = kids(cx.first_child(), |k| cx.next_sibling(k));
        self.widths = forms
            .iter()
            .map(|&f| cx.max_intrinsic_width(f, height))
            .collect();
        self.widths.iter().copied().max().unwrap_or(0)
    }

    fn compute_min_intrinsic_width(&mut self, cx: &mut IntrinsicCx<'_>, height: i32) -> i32 {
        // as narrow as its narrowest form: nothing of it is cut below that
        let forms = kids(cx.first_child(), |k| cx.next_sibling(k));
        forms
            .iter()
            .map(|&f| cx.max_intrinsic_width(f, height))
            .filter(|&w| w > 0)
            .min()
            .unwrap_or(0)
    }

    fn compute_min_intrinsic_height(&mut self, cx: &mut IntrinsicCx<'_>, width: i32) -> i32 {
        let forms = kids(cx.first_child(), |k| cx.next_sibling(k));
        forms
            .iter()
            .map(|&f| cx.min_intrinsic_height(f, width))
            .max()
            .unwrap_or(0)
    }

    fn compute_max_intrinsic_height(&mut self, cx: &mut IntrinsicCx<'_>, width: i32) -> i32 {
        self.compute_min_intrinsic_height(cx, width)
    }
}

/// Children side by side that give way by priority (see the module). Each child is an
/// [`Adaptive`] (any other widget, an empty box, counts as absent); the separator goes between
/// two shown children of a group.
#[derive(Clone, Debug, PartialEq)]
pub struct AdaptiveRow {
    /// `[child, separator, child, separator, ...]`.
    children: Vec<AnyWidget>,
}

impl AdaptiveRow {
    pub fn new(
        separator: impl Into<AnyWidget>,
        children: impl IntoIterator<Item = AnyWidget>,
    ) -> AdaptiveRow {
        let separator = separator.into();
        AdaptiveRow {
            children: children
                .into_iter()
                .flat_map(|c| [c, separator.clone()])
                .collect(),
        }
    }
}

impl RenderObjectWidget for AdaptiveRow {
    type Object = RenderAdaptiveRow;
    fn create_render_object(&self, _: &mut Cx<'_>) -> RenderAdaptiveRow {
        RenderAdaptiveRow::default()
    }
    fn children(&self) -> Children<'_> {
        Children::Many(&self.children)
    }
}
impl_widget!(render eq AdaptiveRow);

#[derive(Debug, Default)]
pub struct RenderAdaptiveRow {
    shown: Vec<RenderId>,
}

/// What the fit knows of a child: its forms' widths and how it gives way.
struct Item {
    widths: Vec<i32>,
    give: Give,
}

/// One free cell at least between the groups.
const GAP: i32 = 1;

fn line(item: &Item, two: bool) -> usize {
    usize::from(two && item.give.line > 0)
}

/// The widths of the lines with these forms.
fn lines(items: &[Item], sel: &[Option<usize>], two: bool, sep: i32) -> [i32; 2] {
    let mut groups = [[0; 2]; 2];
    for (item, form) in items.iter().zip(sel) {
        if let Some(f) = form {
            let g = &mut groups[line(item, two)][usize::from(item.give.end)];
            *g += item.widths[*f] + if *g > 0 { sep } else { 0 };
        }
    }
    groups.map(|[s, e]| s + e + if s > 0 && e > 0 { GAP } else { 0 })
}

/// The form each child shows in `room` cells (none: left out).
fn fit(items: &[Item], room: i32, two: bool, sep: i32) -> Vec<Option<usize>> {
    let mut sel: Vec<Option<usize>> = items.iter().map(|_| Some(0)).collect();
    // 1. the children's own steps, lowest rank first, while their line overflows
    let mut steps: Vec<(i32, usize, Option<usize>)> = items
        .iter()
        .enumerate()
        .flat_map(|(i, item)| {
            let n = item.widths.len();
            let step = move |(k, &rank): (usize, &i32)| (rank, i, (k + 1 < n).then_some(k + 1));
            item.give.steps.iter().enumerate().map(step)
        })
        .collect();
    steps.sort_by_key(|&(rank, ..)| rank);
    for (_, i, to) in steps {
        let item = &items[i];
        if lines(items, &sel, two, sep)[line(item, two)] <= room {
            continue;
        }
        let now = sel[i].map_or(0, |f| item.widths[f]);
        if to.is_some_and(|t| item.widths[t] >= now) {
            continue;
        }
        sel[i] = to;
    }
    // 2. a line that still overflows: filled again by keep, each at its narrowest form
    let over = lines(items, &sel, two, sep).map(|w| w > room);
    let mut order: Vec<usize> = (0..items.len())
        .filter(|&i| over[line(&items[i], two)])
        .collect();
    for &i in &order {
        sel[i] = None;
    }
    order.sort_by_key(|&i| std::cmp::Reverse(items[i].give.keep));
    for i in order {
        sel[i] = Some(items[i].widths.len() - 1);
        if lines(items, &sel, two, sep)[line(&items[i], two)] > room {
            sel[i] = None;
        }
    }
    sel
}

/// Two lines when one would leave out an essential child that two keep.
fn needs_two(items: &[Item], room: i32, sep: i32) -> bool {
    let one = fit(items, room, false, sep);
    let two = fit(items, room, true, sep);
    items
        .iter()
        .enumerate()
        .any(|(i, item)| item.give.essential && one[i].is_none() && two[i].is_some())
}

/// The children that are an [`Adaptive`] with a form, each with its separator: what the row asks
/// them. A child that is cut is no wider than the room.
fn items_of(
    pairs: &[(RenderId, RenderId)],
    room: i32,
    tree: &rtwk::render::RenderTree,
) -> (Vec<(RenderId, RenderId)>, Vec<Item>) {
    pairs
        .iter()
        .filter_map(|&(child, s)| {
            let a = tree.get::<RenderAdaptive>(child)?;
            let widths: Vec<i32> = a
                .widths
                .iter()
                .map(|&w| if a.give.cut { w.min(room) } else { w })
                .collect();
            (widths.iter().any(|&w| w > 0)).then(|| {
                (
                    (child, s),
                    Item {
                        widths,
                        give: a.give.clone(),
                    },
                )
            })
        })
        .unzip()
}

fn pairs_of(all: Vec<RenderId>) -> Vec<(RenderId, RenderId)> {
    all.chunks(2).map(|p| (p[0], p[1])).collect()
}

impl RenderObject for RenderAdaptiveRow {
    fn child_model(&self) -> ChildModel {
        ChildModel::Many
    }

    fn perform_layout(
        &mut self,
        cx: &mut LayoutCx<'_>,
        c: BoxConstraints,
    ) -> Result<Size, RenderError> {
        let pairs = pairs_of(kids(cx.first_child(), |k| cx.next_sibling(k)));
        let sep = pairs
            .first()
            .map_or(0, |&(_, s)| cx.max_intrinsic_width(s, 1));
        // ask every child first, so the widths each keeps are fresh
        for &(child, _) in &pairs {
            cx.max_intrinsic_width(child, 1);
        }
        let room = c.max_width;
        let (ids, items) = items_of(&pairs, room, cx.tree());
        let two = c.max_height >= 2 && needs_two(&items, room, sep);
        let sel = fit(&items, room, two, sep);
        // where each shown child and separator goes: (x, line, width); the start group from the
        // left, the end group against the right
        let mut child_at = vec![None; ids.len()];
        let mut sep_at = vec![None; ids.len()];
        let mut used = 0;
        let lines_in_use = if two { 2 } else { 1 };
        let widths = lines(&items, &sel, two, sep);
        for (l, &line_width) in widths.iter().enumerate().take(lines_in_use) {
            for end in [false, true] {
                let group: Vec<usize> = (0..items.len())
                    .filter(|&i| {
                        sel[i].is_some() && line(&items[i], two) == l && items[i].give.end == end
                    })
                    .collect();
                let w = |i: usize| items[i].widths[sel[i].unwrap_or(0)];
                let width: i32 = group.iter().map(|&i| w(i)).sum::<i32>()
                    + sep * (group.len() as i32 - 1).max(0);
                // a lone child that asks for it stands off the edge while the line has room
                let inset = match group[..] {
                    [only] if end && line_width < room => items[only].give.inset,
                    _ => 0,
                };
                let mut x = if end { room - width - inset } else { 0 };
                for (n, &i) in group.iter().enumerate() {
                    if n > 0 {
                        sep_at[group[n - 1]] = Some((x, l as i32, sep));
                        x += sep;
                    }
                    child_at[i] = Some((x, l as i32, w(i)));
                    x += w(i);
                    used = l as i32 + 1;
                }
            }
        }
        self.shown.clear();
        let mut shown: Vec<RenderId> = Vec::new();
        for &(child, s) in &pairs {
            let at = ids.iter().position(|&(id, _)| id == child);
            for (id, spot) in [
                (child, at.and_then(|i| child_at[i])),
                (s, at.and_then(|i| sep_at[i])),
            ] {
                match spot {
                    Some((x, l, w)) => {
                        let _ = cx.layout_child_sized(id, BoxConstraints::new(0, w, 0, 1));
                        cx.set_child_offset(id, x, l);
                        shown.push(id);
                    }
                    None => hide(cx, id),
                }
            }
        }
        self.shown = shown;
        Ok(Size::new(c.constrain_width(room), c.constrain_height(used)))
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_>) -> Result<(), RenderError> {
        for &child in &self.shown {
            cx.paint_child(child);
        }
        Ok(())
    }

    fn compute_max_intrinsic_width(&mut self, cx: &mut IntrinsicCx<'_>, height: i32) -> i32 {
        // every shown child at its widest form, as the row lays out when it all fits
        let pairs = pairs_of(kids(cx.first_child(), |k| cx.next_sibling(k)));
        let sep = pairs
            .first()
            .map_or(0, |&(_, s)| cx.max_intrinsic_width(s, height));
        let mut group = [0; 2];
        for &(child, _) in &pairs {
            cx.max_intrinsic_width(child, height);
        }
        let (_, items) = items_of(&pairs, i32::MAX, cx.tree());
        for item in &items {
            let g = &mut group[usize::from(item.give.end)];
            *g += item.widths[0] + if *g > 0 { sep } else { 0 };
        }
        group[0] + group[1] + if group[0] > 0 && group[1] > 0 { GAP } else { 0 }
    }

    fn compute_min_intrinsic_height(&mut self, _: &mut IntrinsicCx<'_>, _: i32) -> i32 {
        1
    }

    fn compute_max_intrinsic_height(&mut self, cx: &mut IntrinsicCx<'_>, width: i32) -> i32 {
        // the second line only where this width calls for it
        let pairs = pairs_of(kids(cx.first_child(), |k| cx.next_sibling(k)));
        let sep = pairs
            .first()
            .map_or(0, |&(_, s)| cx.max_intrinsic_width(s, 1));
        for &(child, _) in &pairs {
            cx.max_intrinsic_width(child, 1);
        }
        let (_, items) = items_of(&pairs, width, cx.tree());
        1 + i32::from(needs_two(&items, width, sep))
    }
}
