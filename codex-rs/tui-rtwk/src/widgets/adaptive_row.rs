//! A child in several forms (`Adaptive`), and a row (`AdaptiveRow`) that collapses and drops
//! children by priority: what `Row`/`Flexible`/`Wrap` cannot do and what Flutter writes as a
//! `MultiChildRenderObjectWidget` querying children's intrinsic sizes (`OverflowBar`,
//! `NavigationToolbar`). Written on public `rtwk::render` (`arch-gap-proof-layout`).

use rtwk::render::{
    BoxConstraints, Change, ChildModel, IntrinsicCx, LayoutCx, PaintCx, RenderError, RenderId,
    RenderObject, Size,
};
use rtwk::{AnyWidget, Children, Cx, RenderObjectWidget, impl_widget};

const GAP: i32 = 1;

/// How an [`Adaptive`] gives way inside an [`AdaptiveRow`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Give {
    pub end: bool,
    pub keep: i32,
    pub steps: &'static [i32],
    pub line: u8,
    pub essential: bool,
    pub cut: bool,
    pub inset: i32,
}

/// One child in several forms, widest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Adaptive {
    forms: Vec<AnyWidget>,
    give: Give,
}

impl Adaptive {
    pub fn new(forms: impl IntoIterator<Item = AnyWidget>, give: Give) -> Adaptive {
        Adaptive {
            forms: forms.into_iter().collect(),
            give,
        }
    }
}

impl RenderObjectWidget for Adaptive {
    type Object = RenderAdaptive;
    fn create_render_object(&self, _: &mut Cx<'_>) -> RenderAdaptive {
        RenderAdaptive {
            give: self.give,
            ..RenderAdaptive::default()
        }
    }
    fn update_render_object(&self, _: &mut Cx<'_>, o: &mut RenderAdaptive) -> Change {
        if o.give == self.give {
            return Change::None;
        }
        o.give = self.give;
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
    widths: Vec<i32>,
    shown: Option<RenderId>,
}

fn kids(first: Option<RenderId>, next: impl Fn(RenderId) -> Option<RenderId>) -> Vec<RenderId> {
    std::iter::successors(first, |&c| next(c)).collect()
}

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

    fn compute_min_intrinsic_height(&mut self, cx: &mut IntrinsicCx<'_>, width: i32) -> i32 {
        self.compute_max_intrinsic_height(cx, width)
    }

    fn compute_max_intrinsic_height(&mut self, cx: &mut IntrinsicCx<'_>, width: i32) -> i32 {
        let forms = kids(cx.first_child(), |k| cx.next_sibling(k));
        let widths: Vec<i32> = forms
            .iter()
            .map(|&f| cx.max_intrinsic_width(f, 1))
            .collect();
        let widest_fit = widths.iter().position(|&w| w > 0 && w <= width);
        let cut = self.give.cut.then(|| widths.len().checked_sub(1));
        let pick = widest_fit.or(cut.flatten().filter(|&i| widths[i] > 0));
        i32::from(pick.is_some())
    }
}

/// [`Adaptive`] children side by side (start and end groups) that collapse by priority;
/// non-`Adaptive` children count as absent.
#[derive(Clone, Debug, PartialEq)]
pub struct AdaptiveRow {
    children: Vec<AnyWidget>,
    items: usize,
}

impl AdaptiveRow {
    pub fn new(
        separator: impl Into<AnyWidget>,
        children: impl IntoIterator<Item = AnyWidget>,
    ) -> AdaptiveRow {
        let mut all: Vec<AnyWidget> = children.into_iter().collect();
        let items = all.len();
        let sep = separator.into();
        for _ in 1..items {
            all.push(sep.clone());
        }
        AdaptiveRow {
            children: all,
            items,
        }
    }
}

impl RenderObjectWidget for AdaptiveRow {
    type Object = RenderAdaptiveRow;
    fn create_render_object(&self, _: &mut Cx<'_>) -> RenderAdaptiveRow {
        RenderAdaptiveRow {
            items: self.items,
            shown: Vec::new(),
        }
    }
    fn update_render_object(&self, _: &mut Cx<'_>, o: &mut RenderAdaptiveRow) -> Change {
        if o.items == self.items {
            return Change::None;
        }
        o.items = self.items;
        Change::Layout
    }
    fn children(&self) -> Children<'_> {
        Children::Many(&self.children)
    }
}
impl_widget!(render eq AdaptiveRow);

#[derive(Debug, Default)]
pub struct RenderAdaptiveRow {
    items: usize,
    shown: Vec<RenderId>,
}

struct Item {
    widths: Vec<i32>,
    give: Give,
}

fn line(item: &Item, two: bool) -> usize {
    usize::from(two && item.give.line > 0)
}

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

fn fit(items: &[Item], room: i32, two: bool, sep: i32) -> Vec<Option<usize>> {
    let mut sel: Vec<Option<usize>> = items.iter().map(|_| Some(0)).collect();
    let mut steps: Vec<(i32, usize, Option<usize>)> = items
        .iter()
        .enumerate()
        .flat_map(|(i, item)| {
            let n = item.widths.len();
            item.give
                .steps
                .iter()
                .enumerate()
                .map(move |(k, &rank)| (rank, i, (k + 1 < n).then_some(k + 1)))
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

/// Two lines when compact essential start + end items exceed `room` (`passive_hints.rs::desired_rows`).
fn needs_two(items: &[Item], room: i32, sep: i32) -> bool {
    let mut groups = [0i32; 2];
    for item in items.iter().filter(|i| i.give.essential) {
        let cells = *item.widths.last().unwrap_or(&0);
        let g = &mut groups[usize::from(item.give.end)];
        let next = *g + cells + if *g > 0 { sep } else { 0 };
        if next <= room {
            *g = next;
        }
    }
    groups[0] > 0 && groups[1] > 0 && groups[0] + GAP + groups[1] > room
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
        let all = kids(cx.first_child(), |k| cx.next_sibling(k));
        let (item_ids, sep_ids) = all.split_at(self.items.min(all.len()));
        let sep = sep_ids.first().map_or(0, |&s| cx.max_intrinsic_width(s, 1));
        for &child in item_ids {
            cx.max_intrinsic_width(child, 1);
        }
        let room = c.max_width;
        let (ids, items): (Vec<RenderId>, Vec<Item>) = item_ids
            .iter()
            .filter_map(|&id| {
                let a = cx.tree().get::<RenderAdaptive>(id)?;
                let widths: Vec<i32> = a
                    .widths
                    .iter()
                    .map(|&w| if a.give.cut { w.min(room) } else { w })
                    .collect();
                widths.iter().any(|&w| w > 0).then_some((
                    id,
                    Item {
                        widths,
                        give: a.give,
                    },
                ))
            })
            .unzip();
        let two = c.max_height >= 2 && needs_two(&items, room, sep);
        let sel = fit(&items, room, two, sep);
        let widths = lines(&items, &sel, two, sep);
        let mut shown = Vec::new();
        let mut used_seps = 0;
        let mut used = 0;
        for (l, &line_width) in widths.iter().enumerate().take(if two { 2 } else { 1 }) {
            for end in [false, true] {
                let group: Vec<usize> = (0..items.len())
                    .filter(|&i| {
                        sel[i].is_some() && line(&items[i], two) == l && items[i].give.end == end
                    })
                    .collect();
                let w = |i: usize| items[i].widths[sel[i].unwrap_or(0)];
                let width: i32 = group.iter().map(|&i| w(i)).sum::<i32>()
                    + sep * (group.len() as i32 - 1).max(0);
                let inset = match group[..] {
                    [only] if end && line_width < room => items[only].give.inset,
                    _ => 0,
                };
                let mut x = if end { room - width - inset } else { 0 };
                for (n, &i) in group.iter().enumerate() {
                    if n > 0 {
                        let s = sep_ids[used_seps];
                        used_seps += 1;
                        let _ = cx.layout_child_sized(s, BoxConstraints::new(0, sep, 0, 1));
                        cx.set_child_offset(s, x, l as i32);
                        shown.push(s);
                        x += sep;
                    }
                    let id = ids[i];
                    let _ = cx.layout_child_sized(id, BoxConstraints::new(0, w(i), 0, 1));
                    cx.set_child_offset(id, x, l as i32);
                    shown.push(id);
                    x += w(i);
                    used = l as i32 + 1;
                }
            }
        }
        for &id in item_ids {
            if !shown.contains(&id) {
                hide(cx, id);
            }
        }
        for &s in &sep_ids[used_seps..] {
            hide(cx, s);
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

    fn compute_min_intrinsic_height(&mut self, cx: &mut IntrinsicCx<'_>, width: i32) -> i32 {
        self.compute_max_intrinsic_height(cx, width)
    }

    fn compute_max_intrinsic_height(&mut self, cx: &mut IntrinsicCx<'_>, width: i32) -> i32 {
        let all = kids(cx.first_child(), |k| cx.next_sibling(k));
        let (item_ids, sep_ids) = all.split_at(self.items.min(all.len()));
        let sep = sep_ids.first().map_or(0, |&s| cx.max_intrinsic_width(s, 1));
        for &child in item_ids {
            cx.max_intrinsic_width(child, 1);
        }
        let items: Vec<Item> = item_ids
            .iter()
            .filter_map(|&id| {
                let a = cx.tree().get::<RenderAdaptive>(id)?;
                let widths: Vec<i32> = a
                    .widths
                    .iter()
                    .map(|&w| if a.give.cut { w.min(width) } else { w })
                    .collect();
                widths.iter().any(|&w| w > 0).then_some(Item {
                    widths,
                    give: a.give,
                })
            })
            .collect();
        let two = needs_two(&items, width, sep);
        let sel = fit(&items, width, two, sep);
        items
            .iter()
            .zip(sel)
            .filter_map(|(item, form)| form.map(|_| line(item, two) as i32 + 1))
            .max()
            .unwrap_or(0)
    }
}
