//! The options views of the popups, as Flutter's `RawAutocomplete` hands one to
//! `optionsViewBuilder`: widgets composed in the page's own layout above the composer (the
//! column gives an open one the rows the field leaves), not a floating overlay, because the
//! oracle's popup takes its rows from the transcript. Each view is a `ValueListenableBuilder` on
//! its controller's `shown` or `session` (closed: nothing); the highlight is the controller's
//! `SelectionController`, which every row listens to, so a key moves the highlight without
//! building the view again. A tap on a row or a tab calls the controller (`accept`) as a key does.

mod dollar;
mod slash;
mod unified;

use std::rc::Rc;

use rtwk::controls::SelectionController;
use rtwk::focus::AnyIntent;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::hooks::{HookBuilder, Hooks, use_context, use_value_listenable};
use rtwk::layout::{
    BoxConstraints, BoxWidget, ConstrainedBox, EdgeInsets, FlexFit, Flexible, Row, SizedBox,
    UNBOUNDED,
};
use rtwk::scroll::{ListController, ListView};
use rtwk::style::{Attrs, Span, Style, TerminalBrightness};
use rtwk::text::{Text, TextOverflow, segmenter_of};
use rtwk::{AnyWidget, BuildCx, Handler, LayoutBuilder};

use codex_tui_core::data::mention::MentionKind;
use codex_tui_core::data::mention::Row as Candidate;
use codex_tui_core::kit::mentions::files::Empty;
use codex_tui_core::kit::mentions::search_mode::SearchMode;
use codex_tui_core::kit::mentions::session::Active;

use super::{Highlight, MentionController, SlashController, closed};
use crate::app::theme;
use crate::pages::session::intents::PickIntent;
use crate::pages::session::popovers::strings::{self, Strings};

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

/// A tap handler per row: `pick(at)` as a key's accept does.
fn taps(
    h: &mut Hooks<'_>,
    len: usize,
    pick: impl Fn(usize) + Clone + 'static,
) -> Rc<Vec<Handler<PointerEvent>>> {
    Rc::new(
        (0..len)
            .map(|at| {
                let pick = pick.clone();
                h.callback(move |_: PointerEvent, _| pick(at))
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

fn part(h: &mut Hooks<'_>, highlight: &Highlight, taps: Rc<Vec<Handler<PointerEvent>>>) -> Part {
    let mut cx = use_context(h);
    Part {
        cursor: highlight.cursor.clone(),
        list: highlight.list.clone(),
        taps,
        look: look_of(&mut cx),
        table: strings::of(&mut cx),
    }
}

// ---- the `/` popup ---------------------------------------------------------------------

/// The slash popup above the field: the commands the typed name leaves, one row each. A tap on
/// a row runs the command as Enter does: `tell` is told the page's `PickIntent`.
pub struct SlashOptions {
    pub slash: SlashController,
    pub tell: Rc<dyn Fn(AnyIntent)>,
}

impl SlashOptions {
    pub fn widget(self) -> AnyWidget {
        let (slash, tell) = (self.slash, self.tell);
        HookBuilder::new(move |h| {
            let Some(shown) = use_value_listenable(h, slash.shown().clone()) else {
                return closed();
            };
            let pick = slash.clone();
            let tell = tell.clone();
            let taps = taps(h, shown.rows.len(), move |at| {
                if let super::Slash::Run(line) = pick.accept(Some(at)) {
                    tell(AnyIntent::new(PickIntent(line)));
                }
            });
            let part = part(h, slash.highlight(), taps);
            open(slash::view(&mut use_context(h), shown.rows, part))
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
            use_value_listenable(h, mentions.session().clone());
            let Some(shown) = Shown::read(&mentions) else {
                return closed();
            };
            let pick = mentions.clone();
            let taps = taps(h, shown.len(), move |at| {
                pick.accept(Some(at));
            });
            let part = part(h, mentions.highlight(), taps);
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
        .can_request_focus(false)
    }

    /// The rows `height` high, a row a line each.
    fn rows(
        &self,
        len: usize,
        height: i32,
        row: impl Fn(usize, bool) -> AnyWidget + 'static,
    ) -> AnyWidget {
        let list = self.list(len, row).item_extent(1);
        SizedBox::new(None, Some(height), Some(list.into())).into()
    }

    /// The rows as tall as they are (a row may wrap to lines), up to [`MAX_ROWS`].
    fn shrunk(&self, len: usize, row: impl Fn(usize, bool) -> AnyWidget + 'static) -> AnyWidget {
        let mut list = self.list(len, row);
        list.shrink_wrap = true;
        ConstrainedBox::new(BoxConstraints::new(0, UNBOUNDED, 0, MAX_ROWS), list).into()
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

    /// The hint line: each key bold and its word dim, `left` and `right`
    /// cells in. One `Text` per key and per word: the text layout gives a
    /// blank between two styled spans the style of the span before it, and the
    /// oracle's blank after a key is dim. The last word is cut at the end;
    /// with `dots`, a line that does not fit is cut with a `…` on its last cell
    /// (`mentions_v2/footer.rs`), measured under a `LayoutBuilder`.
    fn hint(
        &self,
        parts: &[(&'static str, &'static str)],
        left: i32,
        right: i32,
        dots: bool,
    ) -> AnyWidget {
        let (bold, dim) = (self.look.bold.clone(), self.look.dim.clone());
        let parts = parts.to_vec();
        let line: AnyWidget = if dots {
            LayoutBuilder::new(move |cx, constraints| {
                let seg = segmenter_of(cx);
                let room = usize::try_from(constraints.max_width).unwrap_or(0);
                let mut pieces: Vec<(String, Style)> = Vec::new();
                for (keys, word) in &parts {
                    pieces.push(((*keys).to_string(), bold.clone()));
                    pieces.push(((*word).to_string(), dim.clone()));
                }
                let total: usize = pieces.iter().map(|(text, _)| seg.width(text)).sum();
                if total > room {
                    pieces = cut_pieces(pieces, room, |text| seg.width(text));
                }
                let mut row = Row::new();
                for (text, style) in pieces {
                    row = row.child(Text::line(text).style(style));
                }
                row.into()
            })
            .into()
        } else {
            let mut row = Row::new();
            let last = parts.len().saturating_sub(1);
            for (at, (keys, word)) in parts.iter().enumerate() {
                row = row.child(Text::line(*keys).style(bold.clone()));
                let word = Text::line(*word).style(dim.clone());
                row = if at == last {
                    row.child(Flexible {
                        flex: 1,
                        fit: FlexFit::Loose,
                        child: word.into(),
                    })
                } else {
                    row.child(word)
                };
            }
            row.into()
        };
        SizedBox::new(
            None,
            Some(1),
            Some(
                BoxWidget::new()
                    .padding(EdgeInsets::only(left, 0, right, 0))
                    .child(line)
                    .into(),
            ),
        )
        .into()
    }
}

/// `pieces` cut to `room` cells with a `…` on the last cell, in the style of the piece it cuts.
fn cut_pieces(
    pieces: Vec<(String, Style)>,
    room: usize,
    width: impl Fn(&str) -> usize,
) -> Vec<(String, Style)> {
    let mut left = room.saturating_sub(1);
    let mut out = Vec::new();
    let mut style = Style::default();
    for (text, piece_style) in pieces {
        style = piece_style.clone();
        let mut kept = String::new();
        let mut cut = false;
        for ch in text.chars() {
            let cells = width(&ch.to_string());
            if cells > left {
                cut = true;
                break;
            }
            left -= cells;
            kept.push(ch);
        }
        if !kept.is_empty() {
            out.push((kept, piece_style));
        }
        if cut {
            break;
        }
    }
    if room > 0 {
        out.push(("\u{2026}".to_string(), style));
    }
    out
}

/// The first `take` characters of `text` in `style`, the ones at `indices`
/// bold, as the runs between them.
fn matched(text: &str, indices: Option<&[usize]>, take: usize, style: &Style) -> Vec<Span> {
    let bold = style.clone().attrs(Attrs::BOLD);
    let Some(indices) = indices else {
        let shown: String = text.chars().take(take).collect();
        return vec![Span::styled(shown, style.clone())];
    };
    let mut spans: Vec<Span> = Vec::new();
    let mut run = String::new();
    let mut run_bold = false;
    for (at, ch) in text.chars().enumerate().take(take) {
        let is_bold = indices.contains(&at);
        if is_bold != run_bold && !run.is_empty() {
            let own = if run_bold { &bold } else { style };
            spans.push(Span::styled(std::mem::take(&mut run), own.clone()));
        }
        run_bold = is_bold;
        run.push(ch);
    }
    if !run.is_empty() {
        let own = if run_bold { &bold } else { style };
        spans.push(Span::styled(run, own.clone()));
    }
    spans
}
