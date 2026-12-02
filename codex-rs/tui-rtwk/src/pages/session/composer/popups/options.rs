//! The options views of the popups, as Flutter's `RawAutocomplete` hands one to
//! `optionsViewBuilder`: widgets composed in the page's own layout above the composer (the
//! column gives an open one the rows the field leaves), not a floating overlay, because the
//! oracle's popup takes its rows from the transcript. Each view is a `ValueListenableBuilder` on
//! its controller's `shown` or `session` (closed: nothing); the highlight is the controller's
//! `SelectionController`, which every row listens to, so a key moves the highlight without
//! building the view again. A tap on a row or a tab calls the controller (`accept`) as a key does;
//! the wheel over the rows steps the highlight as the arrows do (the window follows it, so the list
//! has no scrolling of its own).

mod dollar;
mod slash;
mod unified;

use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::BuildCx;
use rtwk::Handler;
use rtwk::controls::SelectionController;
use rtwk::focus::Actions;
use rtwk::focus::AnyIntent;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::GestureDetector;
use rtwk::gestures::Listener;
use rtwk::gestures::PointerEvent;
use rtwk::hooks::HookBuilder;
use rtwk::hooks::Hooks;
use rtwk::hooks::use_context;
use rtwk::hooks::use_listenable;
use rtwk::hooks::use_value_listenable;
use rtwk::layout::BoxConstraints;
use rtwk::layout::BoxWidget;
use rtwk::layout::ConstrainedBox;
use rtwk::layout::EdgeInsets;
use rtwk::layout::FlexFit;
use rtwk::layout::Flexible;
use rtwk::layout::SizedBox;
use rtwk::layout::UNBOUNDED;
use rtwk::scroll::ListController;
use rtwk::scroll::ListView;
use rtwk::scroll::NeverScrollableScrollPhysics;
use rtwk::style::Attrs;
use rtwk::style::Span;
use rtwk::style::Style;
use rtwk::style::TerminalBrightness;
use rtwk::text::Text;
use rtwk::text::TextOverflow;

use codex_tui_core::data::mention::MentionKind;
use codex_tui_core::data::mention::Row as Candidate;
use codex_tui_core::kit::mentions::files::Empty;
use codex_tui_core::kit::mentions::search_mode::SearchMode;
use codex_tui_core::kit::mentions::session::Active;

use super::Highlight;
use super::MentionController;
use super::SlashController;
use super::closed;
use crate::app::theme;
use crate::pages::session::intents::PickIntent;
use crate::pages::session::popovers::strings::Strings;
use crate::pages::session::popovers::strings::{self};

/// The most rows either popup lists at once (`MAX_POPUP_ROWS`).
const MAX_ROWS: i32 = 8;
/// The rows the unified popup reserves: two header lines, the gaps, the tabs, the query, two
/// overflow rows and the hint around eight rows (`mentions_v2::render::POPUP_HEIGHT`).
const POPUP_HEIGHT: i32 = MAX_ROWS + 9;
/// The cells of the type tag (`TAG_WIDTH`: `"Plugin".len()`).
const TAG_CELLS: i32 = 6;
/// The flex factor of an open popup in the column it stands in: it takes the rows the cells
/// before it leave, ahead of any other flexible child (the draft first, then the popup, then the
/// rest: `Layout::vertical([Min(3), Max(above_input), ..])`).
const OPEN_FLEX: i32 = 1000;

/// An open popup in its place in the column: the rows left over, up to its own height.
fn open(popup: AnyWidget) -> AnyWidget {
    Flexible {
        flex: OPEN_FLEX,
        fit: FlexFit::Loose,
        child: popup,
    }
    .into()
}

/// The cells of the popup's first column and the room it leaves: the widest of `names`, a gap of
/// two, at most 70% of `width` (`compute_desc_col`). All rows count, scrolled out of view or not.
fn name_column(names: &[usize], width: usize) -> usize {
    if width <= 1 {
        return 0;
    }
    let most = (width - 1).min((width * 70 / 100).max(1));
    (names.iter().copied().max().unwrap_or(0) + 2).min(most)
}

/// A tap handler per row: `pick(at, cx)` as a key's accept does.
fn taps(
    h: &mut Hooks<'_>,
    len: usize,
    pick: impl Fn(usize, &mut BuildCx<'_>) + Clone + 'static,
) -> Rc<Vec<Handler<PointerEvent>>> {
    Rc::new(
        (0..len)
            .map(|at| {
                let pick = pick.clone();
                h.callback(move |_: PointerEvent, cx| pick(at, cx))
            })
            .collect(),
    )
}

/// The looks of the popups: where the terminal told nothing of its background the oracle's rows
/// fall back to the terminal's own attributes (`selection_style`, `accent_color_on`): the cursor
/// row reversed, the `↑`/`↓` in the ink.
fn look_of(cx: &mut BuildCx<'_>) -> Look {
    let tokens = theme::Tokens::of(cx);
    let known = TerminalBrightness::background_of(cx).is_some();
    Look {
        // the oracle's `.dim()`: the terminal's dim attribute
        dim: Style::new().attrs(Attrs::DIM),
        bold: tokens.bold(),
        accent: tokens.accent(),
        selected: if known {
            tokens.selected()
        } else {
            Style::new().attrs(Attrs::BOLD | Attrs::REVERSE)
        },
        info: tokens.info(),
        arrow: if known {
            tokens.accent_on(&Style::new())
        } else {
            Style::new()
        },
    }
}

fn part(
    h: &mut Hooks<'_>,
    highlight: &Highlight,
    rows: usize,
    taps: Rc<Vec<Handler<PointerEvent>>>,
) -> Part {
    let steps = highlight.clone();
    let wheel = h.callback(move |wheel: PointerEvent, _| steps.step(rows, wheel.scroll_y() > 0));
    let mut cx = use_context(h);
    Part {
        cursor: highlight.cursor.clone(),
        list: highlight.list.clone(),
        wheel,
        taps,
        look: look_of(&mut cx),
        table: strings::of(&mut cx),
    }
}

// ---- the `/` popup ---------------------------------------------------------------------

/// The slash popup above the field: the commands the typed name leaves, one row each. A tap on
/// a row runs the command as Enter does, invoking the page's `PickIntent` directly.
pub struct SlashOptions {
    pub slash: SlashController,
}

impl SlashOptions {
    pub fn widget(self) -> AnyWidget {
        let slash = self.slash;
        HookBuilder::new(move |h| {
            let Some(shown) = use_value_listenable(h, slash.shown().clone()) else {
                return closed();
            };
            match shown {
                super::Shown::Commands { rows, .. } => {
                    let pick = slash.clone();
                    let taps = taps(h, rows.len(), move |at, cx| {
                        if let super::Slash::Run(line) = pick.accept(Some(at)) {
                            Actions::maybe_invoke(cx, &AnyIntent::new(PickIntent(line)));
                        }
                    });
                    let part = part(h, slash.highlight(), rows.len(), taps);
                    open(slash::view(&mut use_context(h), rows, part))
                }
                super::Shown::Arguments(target) => {
                    let pick = slash.clone();
                    let len = target.matches.len();
                    let taps = taps(h, len, move |at, _| {
                        pick.accept_argument(Some(at));
                    });
                    let part = part(h, slash.highlight(), len, taps);
                    open(slash::arguments(target, part))
                }
            }
        })
        .into()
    }
}

// ---- the `@` and `$` popups ------------------------------------------------------------

/// The mention popups above the field: the unified `@` popup or the `$` skills list, as the
/// session says. A tap on a row picks it, a tap on a tab switches the search.
pub struct MentionOptions {
    pub mentions: MentionController,
}

impl MentionOptions {
    pub fn widget(self) -> AnyWidget {
        let mentions = self.mentions;
        HookBuilder::new(move |h| {
            use_listenable(h, mentions.session().clone());
            let Some(shown) = Shown::read(&mentions) else {
                return closed();
            };
            let pick = mentions.clone();
            let taps = taps(h, shown.len(), move |at, _| {
                pick.accept(Some(at));
            });
            let part = part(h, mentions.highlight(), shown.len(), taps);
            open(match shown {
                Shown::At(at) => {
                    let tabs = (0..SearchMode::ALL.len())
                        .map(|tab| {
                            let mentions = mentions.clone();
                            h.callback(move |_: PointerEvent, _| {
                                if let Some(mode) = SearchMode::ALL.get(tab) {
                                    mentions.set_search_mode(*mode);
                                }
                            })
                        })
                        .collect();
                    unified::unified(at, part, tabs)
                }
                Shown::Dollar(rows) => dollar::dollar(rows, part),
            })
        })
        .into()
    }
}

/// The popup that is up, copied out of the session so a rebuild holds no borrow.
enum Shown {
    At(Rc<At>),
    Dollar(Rc<[DollarRow]>),
}

struct At {
    rows: Vec<Candidate>,
    query: String,
    mode: SearchMode,
    empty: Empty,
}

/// One row of the `$` popup.
struct DollarRow {
    name: String,
    indices: Option<Vec<usize>>,
    description: Option<String>,
    kind: MentionKind,
}

impl Shown {
    fn read(mentions: &MentionController) -> Option<Shown> {
        mentions.session().with(|session| match session.active() {
            Active::None => None,
            Active::At(popup) => Some(Shown::At(Rc::new(At {
                rows: popup.rows().to_vec(),
                query: popup.query().to_string(),
                mode: popup.search_mode(),
                empty: popup.empty(),
            }))),
            Active::Dollar(popup) => Some(Shown::Dollar(
                popup
                    .rows()
                    .into_iter()
                    .filter_map(|m| {
                        let item = popup.items().get(m.index)?;
                        Some(DollarRow {
                            name: item.shown_name(),
                            indices: m.indices,
                            description: item.description.clone().filter(|d| !d.is_empty()),
                            kind: item.kind,
                        })
                    })
                    .collect(),
            )),
        })
    }

    fn len(&self) -> usize {
        match self {
            Shown::At(at) => at.rows.len(),
            Shown::Dollar(rows) => rows.len(),
        }
    }
}

// ---- what the views share --------------------------------------------------------------

#[derive(Clone)]
struct Look {
    dim: Style,
    bold: Style,
    accent: Style,
    /// The cursor row (`selection_style`).
    selected: Style,
    info: Style,
    /// The `↑` and `↓` rows (`accent_color_on` the painted fill).
    arrow: Style,
}

/// What both popups share: the controllers, the row taps, the looks.
#[derive(Clone)]
struct Part {
    cursor: SelectionController<usize>,
    list: ListController,
    wheel: Handler<PointerEvent>,
    taps: Rc<Vec<Handler<PointerEvent>>>,
    look: Look,
    table: &'static Strings,
}

impl Part {
    /// The rows as a `ListView` `height` high; `row` draws row `at`, told
    /// whether the cursor is on it. A tap on a row picks it; the cursor row
    /// is filled across the whole width (`line.style(selection_style())`).
    fn list(&self, len: usize, row: impl Fn(usize, bool) -> AnyWidget + 'static) -> ListView {
        let (cursor, taps, selected) = (
            self.cursor.clone(),
            self.taps.clone(),
            self.look.selected.clone(),
        );
        let row = Rc::new(row);
        ListView::builder(len, move |at| {
            let (row, cursor, selected) = (row.clone(), cursor.clone(), selected.clone());
            let built = ListenableBuilder::new(cursor.listenable(), move |_, _| {
                let on = cursor.cursor() == Some(at);
                let cells = row(at, on);
                if on {
                    BoxWidget::new().style(selected.clone()).child(cells).into()
                } else {
                    cells
                }
            });
            match taps.get(at) {
                Some(tap) => GestureDetector::new()
                    .on_tap(tap.clone())
                    .child(built)
                    .into(),
                None => built.into(),
            }
        })
        .controller(self.list.clone())
        .physics(Rc::new(NeverScrollableScrollPhysics))
        .can_request_focus(false)
    }

    /// `list`, the wheel over it stepping the highlight.
    fn wheeled(&self, list: impl Into<AnyWidget>) -> AnyWidget {
        Listener::new()
            .on_scroll(self.wheel.clone())
            .child(list)
            .into()
    }

    /// The rows `height` high, a row a line each.
    fn rows(
        &self,
        len: usize,
        height: i32,
        row: impl Fn(usize, bool) -> AnyWidget + 'static,
    ) -> AnyWidget {
        if height <= 0 {
            return SizedBox::shrink().into();
        }
        let list = self.list(len, row).item_extent(1);
        SizedBox::new(None, Some(height), Some(self.wheeled(list))).into()
    }

    /// The rows as tall as they are (a row may wrap to lines), up to [`MAX_ROWS`].
    fn shrunk(&self, len: usize, row: impl Fn(usize, bool) -> AnyWidget + 'static) -> AnyWidget {
        let mut list = self.list(len, row);
        list.shrink_wrap = true;
        ConstrainedBox::new(
            BoxConstraints::new(0, UNBOUNDED, 0, MAX_ROWS),
            self.wheeled(list),
        )
        .into()
    }

    /// The message of an empty list, `height` rows high.
    fn none(&self, spans: Vec<Span>, height: i32) -> AnyWidget {
        SizedBox::new(
            None,
            Some(height),
            Some(
                Text::rich_line(spans)
                    .overflow(TextOverflow::Ellipsis)
                    .into(),
            ),
        )
        .into()
    }

    /// A row high, the glyph while rows are scrolled out of view above (or
    /// below): the oracle's `↑` and `↓` (`render_scroll_indicators`), read
    /// from the list's position, so they follow its scroll.
    fn arrow(&self, above: bool) -> AnyWidget {
        let list = self.list.clone();
        let watched = Rc::new((*self.list).clone());
        let glyph = if above {
            self.table.scroll_up
        } else {
            self.table.scroll_down
        };
        let style = self.look.arrow.clone();
        SizedBox::new(
            None,
            Some(1),
            Some(
                ListenableBuilder::new(watched, move |_, _| {
                    let shown = list.try_position().is_ok_and(|at| {
                        if above {
                            at.pixels() > 0
                        } else {
                            at.pixels() < at.max_scroll_extent()
                        }
                    });
                    Text::line(if shown { glyph } else { "" })
                        .style(style.clone())
                        .into()
                })
                .into(),
            ),
        )
        .into()
    }

    /// The hint line: each key bold and its word dim, `left` and `right` cells in, one line of
    /// spans. Cut at the end: with `dots` the last cell is a `…` (`mentions_v2/footer.rs`), else
    /// the line is clipped.
    fn hint(
        &self,
        parts: &[(&'static str, &'static str)],
        left: i32,
        right: i32,
        dots: bool,
    ) -> AnyWidget {
        let (bold, dim) = (self.look.bold.clone(), self.look.dim.clone());
        let spans: Vec<Span> = parts
            .iter()
            .flat_map(|(keys, word)| {
                [
                    Span::styled(*keys, bold.clone()),
                    Span::styled(*word, dim.clone()),
                ]
            })
            .collect();
        let content: AnyWidget = if dots {
            crate::widgets::dots::dots_spans(spans)
        } else {
            Text::rich_line(spans).overflow(TextOverflow::Clip).into()
        };
        SizedBox::new(
            None,
            Some(1),
            Some(
                BoxWidget::new()
                    .padding(EdgeInsets::only(left, 0, right, 0))
                    .child(content)
                    .into(),
            ),
        )
        .into()
    }
}

/// What each entry of `match_indices` indexes into `text` (`mentions_v2/render.rs`).
#[derive(Clone, Copy)]
enum MatchUnit {
    Scalar,
    Grapheme,
}

/// The first `take` Unicode scalar values of `text` in `style`, bolding every extended grapheme
/// cluster whose scalar range hits `indices` so truncation never splits a grapheme cluster.
fn matched(text: &str, indices: Option<&[usize]>, take: usize, style: &Style) -> Vec<Span> {
    matched_by(text, indices, take, style, MatchUnit::Scalar)
}

fn matched_by(
    text: &str,
    indices: Option<&[usize]>,
    take: usize,
    style: &Style,
    unit: MatchUnit,
) -> Vec<Span> {
    let slice = if take == usize::MAX {
        text
    } else {
        let end = text
            .char_indices()
            .nth(take)
            .map_or(text.len(), |(at, _)| at);
        &text[..end]
    };
    let bold = style.clone().attrs(Attrs::BOLD);
    let Some(indices) = indices else {
        return vec![Span::styled(slice.to_owned(), style.clone())];
    };
    let mut spans: Vec<Span> = Vec::new();
    let mut run = String::new();
    let mut run_bold = false;
    let mut chars = slice.char_indices().enumerate().peekable();
    let mut grapheme_idx = 0usize;
    for (start, end) in rtwk::render::grapheme_boundaries(slice) {
        let grapheme = &slice[start..end];
        let (index_start, index_end) = match unit {
            MatchUnit::Scalar => {
                let first = chars.peek().map_or(0, |(i, _)| *i);
                let mut last = first;
                while let Some((i, _)) = chars.next_if(|(_, (byte, _))| *byte < end) {
                    last = i + 1;
                }
                (first, last)
            }
            MatchUnit::Grapheme => {
                let first = grapheme_idx;
                grapheme_idx += 1;
                (first, grapheme_idx)
            }
        };
        let is_bold = indices
            .iter()
            .any(|&at| at >= index_start && at < index_end);
        if is_bold != run_bold && !run.is_empty() {
            let own = if run_bold { &bold } else { style };
            spans.push(Span::styled(std::mem::take(&mut run), own.clone()));
        }
        run_bold = is_bold;
        run.push_str(grapheme);
    }
    if !run.is_empty() {
        let own = if run_bold { &bold } else { style };
        spans.push(Span::styled(run, own.clone()));
    }
    spans
}
