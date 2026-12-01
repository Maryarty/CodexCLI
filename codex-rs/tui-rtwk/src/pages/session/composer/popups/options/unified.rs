//! The unified `@` popup's view (`mentions_v2/render.rs`): a header, the tab strip, the query,
//! the rows between the `↑` and `↓` rows, and the key hint. Widths are measured with the tree's
//! segmenter under a `LayoutBuilder` (the app picks the spelling, rtwk lays out and cuts).

use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::Handler;
use rtwk::LayoutBuilder;
use rtwk::gestures::PointerEvent;
use rtwk::layout::BoxWidget;
use rtwk::layout::Column;
use rtwk::layout::CrossAxisAlignment;
use rtwk::layout::EdgeInsets;
use rtwk::layout::Expanded;
use rtwk::layout::MainAxisSize;
use rtwk::layout::Row;
use rtwk::layout::SizedBox;
use rtwk::style::Attrs;
use rtwk::style::Span;
use rtwk::style::Style;
use rtwk::text::Text;
use rtwk::text::TextOverflow;
use rtwk::text::segmenter_of;

use codex_tui_core::data::mention::MentionType;
use codex_tui_core::data::mention::Row as Candidate;
use codex_tui_core::kit::mentions::files::Empty;
use codex_tui_core::kit::mentions::row::file_name_start;
use codex_tui_core::kit::mentions::row::primary;

use super::At;
use super::Look;
use super::MAX_ROWS;
use super::POPUP_HEIGHT;
use super::MatchUnit;
use super::Part;
use super::Strings;
use super::TAG_CELLS;
use super::matched;
use super::matched_by;
use crate::widgets::dots::dots_end;
use crate::widgets::tab_strip::Tabs;

/// The heights of the unified popup's parts in `content` rows (the popup
/// without its hint line): headers and tabs yield last, a row stays as long
/// as the chrome fits (`picker_areas` with the sizes of `render_popup`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sections {
    header: i32,
    header_gap: i32,
    tabs: i32,
    tab_gap: i32,
    search: i32,
    /// The height of the `↑` row and of the `↓` row.
    indicators: i32,
    rows: i32,
}

fn sections(content: i32) -> Sections {
    let (header_want, header_gap_want, tabs_want, search_want, rows_want) = (2, 1, 1, 1, MAX_ROWS);
    let tabs = tabs_want.min(content);
    let search = search_want.min(content - tabs).max(0);
    let minimum_rows = rows_want.min(1);
    let minimum_header = i32::from(content - tabs - search > i32::from(rows_want > 0));
    let header = header_want
        .min(content - tabs - search - minimum_rows)
        .max(minimum_header);
    let mut remaining = content - header - tabs - search;
    let indicators = i32::from(remaining >= minimum_rows + 2);
    remaining -= indicators * 2;
    let minimum_rows = rows_want.min(3).min(remaining);
    let header_gap = if header > 0 {
        header_gap_want.min(remaining - minimum_rows).max(0)
    } else {
        0
    };
    remaining -= header_gap;
    let tab_gap = i32::from(tabs > 0 && search > 0 && remaining > minimum_rows);
    remaining -= tab_gap;
    let rows = rows_want.min(remaining).max(0);
    Sections {
        header,
        header_gap,
        tabs,
        tab_gap,
        search,
        indicators,
        rows,
    }
}

pub(super) fn unified(at: Rc<At>, part: Part, tab_taps: Vec<Handler<PointerEvent>>) -> AnyWidget {
    LayoutBuilder::new(move |cx, constraints| {
        let seg = segmenter_of(cx);
        let width = usize::try_from(constraints.max_width).unwrap_or(0);
        let height = constraints.max_height.min(POPUP_HEIGHT);
        if width == 0 || height <= 0 {
            return AnyWidget::default();
        }
        let table = part.table;
        let view = Rc::new(UnifiedRows::new(&at, &part, &|text| seg.width(text), width));
        let list = |rows: i32| -> AnyWidget {
            if at.rows.is_empty() {
                let message = match at.empty {
                    Empty::Loading => table.loading,
                    Empty::NoMatches => table.no_matches,
                };
                let spans = vec![
                    Span::new(table.mark_off),
                    Span::styled(message, Style::new().attrs(Attrs::ITALIC)),
                ];
                return part.none(spans, rows);
            }
            let view = view.clone();
            part.rows(at.rows.len(), rows, move |index, selected| {
                view.cells(index, selected)
            })
        };
        // at very short heights the selected result comes before any control
        if height < 4 {
            return list(height);
        }
        let s = sections(height - 1);
        let inset = |child: AnyWidget| -> AnyWidget {
            BoxWidget::new()
                .padding(EdgeInsets::only(2, 0, 2, 0))
                .child(child)
                .into()
        };
        let line = |text: &'static str, style: &Style| -> AnyWidget {
            SizedBox::new(
                None,
                Some(1),
                Some(inset(
                    Text::line(text)
                        .style(style.clone())
                        .overflow(TextOverflow::Clip)
                        .into(),
                )),
            )
            .into()
        };
        let gap = |rows: i32| -> AnyWidget { SizedBox::new(None, Some(rows), None).into() };
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start);
        if s.header > 0 {
            column = column.child(line(table.mentions_title, &part.look.bold));
        }
        if s.header > 1 {
            column = column.child(line(table.mentions_subtitle, &part.look.dim));
        }
        column = column.child(gap(s.header_gap));
        if s.tabs > 0 {
            let labels: Rc<[String]> = [table.tab_results, table.tab_filesystem, table.tab_plugins]
                .iter()
                .map(ToString::to_string)
                .collect();
            let strip = Tabs {
                labels,
                active: at.mode.index(),
                marks: (table.tab_left, table.tab_right),
                // the oracle's unknown-palette fallback (`active_tab_style`)
                styles: (
                    Style::new().attrs(Attrs::BOLD | Attrs::UNDERLINE),
                    part.look.dim.clone(),
                ),
                taps: tab_taps.clone(),
            }
            .widget();
            column = column.child(SizedBox::new(None, Some(1), Some(inset(strip))));
        }
        column = column.child(gap(s.tab_gap));
        if s.search > 0 {
            let query = if at.query.is_empty() {
                table.mentions_placeholder.to_string()
            } else {
                at.query.clone()
            };
            column = column.child(SizedBox::new(
                None,
                Some(1),
                Some(inset(dots_end(query, part.look.dim.clone()))),
            ));
        }
        if s.indicators > 0 {
            column = column.child(part.arrow(true));
        }
        column = column.child(list(s.rows));
        if s.indicators > 0 {
            column = column.child(part.arrow(false));
        }
        // the hint takes the last row of the popup
        let used =
            s.header + s.header_gap + s.tabs + s.tab_gap + s.search + s.indicators * 2 + s.rows;
        column = column.child(gap((height - 1 - used).max(0)));
        let keys = [
            (table.hint_insert_keys, table.hint_insert),
            (table.hint_close_key, table.hint_close_more),
            (table.hint_select_keys, table.hint_select),
            (table.hint_filter_keys, table.hint_filter),
        ];
        column.child(part.hint(&keys, 2, 2, true)).into()
    })
    .into()
}

/// What the rows of the unified popup are drawn from, measured once at one
/// width.
struct UnifiedRows {
    rows: Vec<Candidate>,
    look: Look,
    table: &'static Strings,
    /// The cells of the name column, the widest name bounded so a long one
    /// cannot crowd out the description.
    primary: i32,
}

/// Cloud-backend thread prefix in the unified mention popup (oracle `ThreadLabelStyle::Cloud`).
const CLOUD_PREFIX: &str = "☁\u{fe0e} ";

impl UnifiedRows {
    fn new(at: &At, part: &Part, measure: &dyn Fn(&str) -> usize, width: usize) -> UnifiedRows {
        let table = part.table;
        // the mark, the gap before the type tag and the tag
        let chrome = measure(table.mark_off) + 2 + usize::try_from(TAG_CELLS).unwrap_or(0);
        let content = width.saturating_sub(chrome);
        let cloud_width = measure(CLOUD_PREFIX);
        let widest = at
            .rows
            .iter()
            .map(|row| measure(primary(row)) + if row.cloud { cloud_width } else { 0 })
            .max()
            .unwrap_or(0);
        UnifiedRows {
            rows: at.rows.clone(),
            look: part.look.clone(),
            table,
            primary: i32::try_from(widest.min(content.saturating_sub(2) / 2)).unwrap_or(0),
        }
    }

    fn tag_text(&self, kind: MentionType) -> &'static str {
        self.table.type_tags[match kind {
            MentionType::Plugin => 0,
            MentionType::Skill => 1,
            MentionType::Task => 2,
            MentionType::File => 3,
            MentionType::Directory => 4,
        }]
    }

    /// The style of a part of the row: the cursor row has one style for all
    /// (`selection_style`).
    fn style(&self, selected: bool, own: &Style) -> Style {
        if selected {
            self.look.selected.clone()
        } else {
            own.clone()
        }
    }

    fn cells(&self, index: usize, selected: bool) -> AnyWidget {
        let Some(row) = self.rows.get(index) else {
            return AnyWidget::default();
        };
        let look = &self.look;
        let mark = Text::line(if selected {
            self.table.mark_on
        } else {
            self.table.mark_off
        })
        .style(self.style(selected, &Style::new()));
        let tag_style = match row.mention_type {
            MentionType::Plugin => look.accent.clone(),
            MentionType::Skill => look.dim.clone(),
            MentionType::Task | MentionType::File => look.info.clone(),
            MentionType::Directory => Style::new(),
        };
        let tag =
            Text::line(self.tag_text(row.mention_type)).style(self.style(selected, &tag_style));
        let primary =
            Text::rich_line(self.primary_spans(row, selected)).overflow(TextOverflow::Ellipsis);
        let content: AnyWidget = match self.secondary(row, selected) {
            Some(secondary) if self.primary > 0 => Row::new()
                .child(SizedBox::new(
                    Some(self.primary),
                    Some(1),
                    Some(primary.into()),
                ))
                .child(SizedBox::new(Some(2), None, None))
                .child(Expanded::new(
                    1,
                    Text::rich_line(secondary).overflow(TextOverflow::Ellipsis),
                ))
                .into(),
            _ => primary.into(),
        };
        Row::new()
            .child(SizedBox::new(Some(2), Some(1), Some(mark.into())))
            .child(Expanded::new(1, content))
            .child(SizedBox::new(Some(2), None, None))
            .child(SizedBox::new(Some(TAG_CELLS), Some(1), Some(tag.into())))
            .into()
    }

    /// The name column: a file's name, else the display name with the
    /// matched letters bold.
    fn primary_spans(&self, row: &Candidate, selected: bool) -> Vec<Span> {
        let look = &self.look;
        if file_name_start(row).is_some() {
            let own = if row.mention_type == MentionType::File {
                look.info.clone()
            } else {
                Style::new()
            };
            return vec![Span::styled(
                primary(row).to_string(),
                self.style(selected, &own),
            )];
        }
        let own = match row.mention_type {
            MentionType::Plugin => look.accent.clone(),
            MentionType::Skill => look.dim.clone(),
            MentionType::Task => look.info.clone(),
            MentionType::File | MentionType::Directory => Style::new(),
        };
        let mut spans = matched(
            &row.display_name,
            row.match_indices.as_deref(),
            usize::MAX,
            &self.style(selected, &own),
        );
        if row.cloud {
            spans.insert(0, Span::styled(CLOUD_PREFIX, self.style(selected, &look.dim)));
        }
        spans
    }

    /// The description column: a file's directory (its matched letters bold)
    /// and description, else the description (a plugin without one says what
    /// it carries).
    fn secondary(&self, row: &Candidate, selected: bool) -> Option<Vec<Span>> {
        let dim = self.style(selected, &self.look.dim);
        let description = row
            .description
            .clone()
            .filter(|description| !description.is_empty())
            .or_else(|| {
                (row.mention_type == MentionType::Plugin)
                    .then(|| self.table.plugin_description(&row.capabilities))
                    .filter(|description| !description.is_empty())
            });
        let Some(start) = file_name_start(row) else {
            return description.map(|text| vec![Span::styled(text, dim)]);
        };
        let mut spans = if start == 0 {
            vec![Span::styled(self.table.current_dir, dim.clone())]
        } else {
            matched_by(
                &row.display_name,
                row.match_indices.as_deref(),
                start,
                &dim,
                MatchUnit::Grapheme,
            )
        };
        if let Some(text) = description {
            spans.push(Span::styled(self.table.description_gap, dim.clone()));
            spans.push(Span::styled(text, dim));
        }
        Some(spans)
    }
}
