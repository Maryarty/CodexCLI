//! The slash popup's rows (`command_popup.rs`): a cursor mark, the command's name (the letters
//! the filter matched bold) and its description in a column of its own, as far right as the
//! widest name needs and no further than 70% of the width. A long description wraps under its
//! column; a command the conversation cannot run is dim and says why.

use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::BuildCx;
use rtwk::LayoutBuilder;
use rtwk::layout::CrossAxisAlignment;
use rtwk::layout::Expanded;
use rtwk::layout::Row;
use rtwk::layout::SizedBox;
use rtwk::style::Attrs;
use rtwk::style::Style;
use rtwk::text::Text;
use rtwk::text::TextOverflow;
use rtwk::text::segmenter_of;

use codex_tui_core::commands::CommandItem;
use codex_tui_core::commands::PopupRow;
use codex_tui_core::commands::args::ArgumentTarget;

use super::Part;
use super::matched;
use super::name_column;
use crate::l10n::lang;
use crate::pages::session::strings as session;

/// One row, as the table spells it.
struct Line {
    name: String,
    indices: Option<Vec<usize>>,
    description: String,
    unavailable: bool,
}

pub(super) fn view(cx: &mut BuildCx<'_>, rows: Vec<PopupRow>, part: Part) -> AnyWidget {
    let lang = lang(cx);
    let table = session::of(cx);
    let lines: Rc<[Line]> = rows
        .into_iter()
        .map(|row| {
            let command = row.item.command();
            let described = match (&row.description, &row.item) {
                (Some(own), _) => own.clone(),
                (None, CommandItem::Builtin(cmd)) => session::description(lang, *cmd).to_string(),
                (None, CommandItem::ServiceTier(_)) => String::new(),
            };
            let [before, after] = table.command_reason;
            Line {
                name: if row.unavailable {
                    format!("/{command}{}", table.command_disabled)
                } else {
                    format!("/{command}")
                },
                indices: row.match_indices,
                description: if row.unavailable {
                    format!("{described}{before}{}{after}", table.command_unavailable)
                } else {
                    described
                },
                unavailable: row.unavailable,
            }
        })
        .collect();
    LayoutBuilder::new(move |cx, constraints| {
        let seg = segmenter_of(cx);
        let width = usize::try_from(constraints.max_width).unwrap_or(0);
        if width == 0 || constraints.max_height <= 0 || lines.is_empty() {
            return AnyWidget::default();
        }
        let mark = seg.width(part.table.mark_off);
        let names: Vec<usize> = lines.iter().map(|l| mark + seg.width(&l.name)).collect();
        let gutter = i32::try_from(mark).unwrap_or(0);
        let column = i32::try_from(name_column(&names, width)).unwrap_or(0);
        let (lines, view) = (lines.clone(), part.clone());
        part.shrunk(lines.len(), move |at, selected| {
            lines.get(at).map_or_else(AnyWidget::default, |line| {
                cells(line, &view, gutter, column, selected)
            })
        })
    })
    .into()
}

fn cells(line: &Line, part: &Part, gutter: i32, column: i32, selected: bool) -> AnyWidget {
    let look = &part.look;
    let (name, side) = if selected {
        // a dim span loses its bold on the cursor row
        (
            look.selected.clone(),
            look.selected.clone().attrs_off(Attrs::BOLD),
        )
    } else if line.unavailable {
        (look.dim.clone(), look.dim.clone())
    } else {
        (Style::new(), look.dim.clone())
    };
    let mark = Text::line(if selected {
        part.table.mark_on
    } else {
        part.table.mark_off
    })
    .style(if selected || line.unavailable {
        name.clone()
    } else {
        Style::new()
    });
    let spans = matched(&line.name, line.indices.as_deref(), usize::MAX, &name);
    Row::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(SizedBox::new(Some(gutter), Some(1), Some(mark.into())))
        .child(SizedBox::new(
            Some((column - gutter).max(0)),
            Some(1),
            Some(
                Text::rich_line(spans)
                    .overflow(TextOverflow::Ellipsis)
                    .into(),
            ),
        ))
        .child(Expanded::new(
            1,
            Text::new(line.description.clone()).style(side),
        ))
        .into()
}

/// The finite first-argument completion popup (`slash_argument.rs`): cursor mark and choice name
/// with matched prefix bold.
pub(super) fn arguments(target: ArgumentTarget, part: Part) -> AnyWidget {
    let indices: Rc<[usize]> = target.match_indices().into();
    let choices: Rc<[&'static str]> = target.matches.into();
    LayoutBuilder::new(move |cx, constraints| {
        let seg = segmenter_of(cx);
        let width = usize::try_from(constraints.max_width).unwrap_or(0);
        if width == 0 || constraints.max_height <= 0 || choices.is_empty() {
            return AnyWidget::default();
        }
        let gutter = i32::try_from(seg.width(part.table.mark_off)).unwrap_or(0);
        let (choices, indices, view) = (choices.clone(), indices.clone(), part.clone());
        part.shrunk(choices.len(), move |at, selected| {
            let Some(&choice) = choices.get(at) else {
                return AnyWidget::default();
            };
            let name = if selected {
                view.look.selected.clone()
            } else {
                Style::new()
            };
            let mark = Text::line(if selected {
                view.table.mark_on
            } else {
                view.table.mark_off
            })
            .style(name.clone());
            let spans = matched(choice, Some(&indices), usize::MAX, &name);
            Row::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(SizedBox::new(Some(gutter), Some(1), Some(mark.into())))
                .child(Expanded::new(
                    1,
                    Text::rich_line(spans).overflow(TextOverflow::Ellipsis),
                ))
                .into()
        })
    })
    .into()
}
