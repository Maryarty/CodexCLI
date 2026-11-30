//! The `$` popup's view (`skill_popup.rs`): the rows, the category tag after the name column, the
//! hint.

use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::LayoutBuilder;
use rtwk::layout::Column;
use rtwk::layout::CrossAxisAlignment;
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

use codex_tui_core::data::mention::MentionKind;

use super::DollarRow;
use super::Look;
use super::MAX_ROWS;
use super::Part;
use super::Strings;
use super::matched;
use super::name_column;

/// The cells the `$` popup keeps for descriptions, else it hides them
/// (`SelectionDescriptionLayout::should_hide_column`).
const MIN_DESCRIPTION: usize = 24;

/// Where the `$` popup's tag column starts for rows whose gutter and name
/// are `names` cells wide, at `width` (`compute_desc_col`: all rows; 0 hides
/// the descriptions when they would have too little room).
fn description_column(names: &[usize], width: usize) -> usize {
    let column = name_column(names, width);
    if width.saturating_sub(column) < MIN_DESCRIPTION {
        0
    } else {
        column
    }
}

pub(super) fn dollar(rows: Rc<[DollarRow]>, part: Part) -> AnyWidget {
    LayoutBuilder::new(move |cx, constraints| {
        let seg = segmenter_of(cx);
        let width = usize::try_from(constraints.max_width).unwrap_or(0);
        let wanted = i32::try_from(rows.len())
            .unwrap_or(i32::MAX)
            .clamp(1, MAX_ROWS)
            + 3;
        let height = constraints.max_height.min(wanted);
        if width == 0 || height <= 0 {
            return AnyWidget::default();
        }
        let table = part.table;
        let view = Rc::new(DollarRows::new(
            &rows,
            &part,
            &|text| seg.width(text),
            width,
        ));
        let body = |height: i32| -> AnyWidget {
            if rows.is_empty() {
                let spans = vec![Span::styled(
                    table.no_matches,
                    part.look.dim.clone().attrs(Attrs::ITALIC),
                )];
                return part.none(spans, height);
            }
            let view = view.clone();
            part.rows(rows.len(), height, move |index, selected| {
                view.cells(index, selected)
            })
        };
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start);
        // the hint takes the last row; a list of three rows or more holds its
        // `↑` and `↓` rows (`picker_rows::render_rows_single_line`)
        if height > 1 {
            if height > 3 {
                column = column.child(part.arrow(true));
                column = column.child(body(height - 3));
                column = column.child(part.arrow(false));
            } else {
                column = column.child(body(height - 1));
            }
            let keys = [
                (table.skill_hint_insert_key, table.hint_insert),
                (table.hint_close_key, table.skill_hint_close),
            ];
            column = column.child(part.hint(&keys, 2, 0, false));
        } else {
            column = column.child(body(height));
        }
        column.into()
    })
    .into()
}

/// What the rows of the `$` popup are drawn from, measured once at one
/// width.
struct DollarRows {
    rows: Rc<[DollarRow]>,
    look: Look,
    table: &'static Strings,
    /// Per row: where its tag starts.
    starts: Vec<usize>,
    /// Whether the description column is shown (it hides when narrow).
    described: bool,
}

impl DollarRows {
    fn new(
        rows: &Rc<[DollarRow]>,
        part: &Part,
        measure: &dyn Fn(&str) -> usize,
        width: usize,
    ) -> DollarRows {
        let table = part.table;
        let tag_of = |kind: MentionKind| match kind {
            MentionKind::App => table.tag_app,
            MentionKind::Skill | MentionKind::Plugin => table.tag_skill,
        };
        let mark = measure(table.mark_off);
        let names: Vec<usize> = rows.iter().map(|row| mark + measure(&row.name)).collect();
        let column = description_column(&names, width);
        let starts = names
            .iter()
            .zip(rows.iter())
            .map(|(name, row)| {
                // the description column, or just after the name, but
                // always inside the row
                let wanted = if column > 0 { column } else { name + 2 };
                wanted.min(width.saturating_sub(measure(tag_of(row.kind))))
            })
            .collect();
        DollarRows {
            rows: rows.clone(),
            look: part.look.clone(),
            table,
            starts,
            described: column > 0,
        }
    }

    fn cells(&self, index: usize, selected: bool) -> AnyWidget {
        let (Some(row), Some(start)) = (self.rows.get(index), self.starts.get(index)) else {
            return AnyWidget::default();
        };
        let look = &self.look;
        // the cells between the mark and the tag, less a gap of two
        let name_cells = i32::try_from(start.saturating_sub(2 + 2)).unwrap_or(0);
        let (name_style, side_style) = if selected {
            (
                look.selected.clone(),
                // a dim span loses its bold on the cursor row
                look.selected.clone().attrs_off(Attrs::BOLD),
            )
        } else {
            (Style::new(), look.dim.clone())
        };
        let mark = Text::line(if selected {
            self.table.mark_on
        } else {
            self.table.mark_off
        })
        .style(if selected {
            look.selected.clone()
        } else {
            Style::new()
        });
        let name = Text::rich_line(matched(
            &row.name,
            row.indices.as_deref(),
            usize::MAX,
            &name_style,
        ))
        .overflow(TextOverflow::Ellipsis);
        let tag = Text::line(match row.kind {
            MentionKind::App => self.table.tag_app,
            MentionKind::Skill | MentionKind::Plugin => self.table.tag_skill,
        })
        .style(side_style.clone());
        let mut line = Row::new()
            .child(SizedBox::new(Some(2), Some(1), Some(mark.into())))
            .child(SizedBox::new(Some(name_cells), Some(1), Some(name.into())))
            .child(SizedBox::new(Some(2), None, None))
            .child(tag);
        if self.described
            && let Some(description) = &row.description
        {
            line = line
                .child(Text::line(" ").style(side_style.clone()))
                .child(Expanded::new(
                    1,
                    Text::line(description.clone())
                        .style(side_style)
                        .overflow(TextOverflow::Ellipsis),
                ));
        }
        line.into()
    }
}
