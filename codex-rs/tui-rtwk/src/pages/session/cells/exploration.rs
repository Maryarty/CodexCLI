//! The lines of an exploration cell (oracle `exec_cell/render.rs` `exploring_display_lines`, cut by
//! `compact_hyperlink_lines`): one line per read, list or search the calls made, neighbouring reads
//! of calls that did not fail merged into one, the title in the accent colour, the exit code of a
//! failed call behind its last line.
//!
//! Each step renders as a `Text::rich(..).wrap(TextWrap::Word).continuation_indent(..)` under its
//! branch gutter, capped to `PREVIEW_ROWS`.

use rtwk::AnyWidget;
use rtwk::layout::{Column, CrossAxisAlignment, MainAxisSize};
use rtwk::style::{Span, Style};
use rtwk::text::{TextOverflow, TextWrap};
use rtwk::widgets::Text;

use codex_tui_core::threads::{ExplorationAction, ToolActivity, ToolKind, ToolStatus};

use crate::widgets::measure;

use super::strings::{BLANK, Strings};
use super::text::{Part, Room};
use super::tool_call::text_room;
use super::tool_rows::{BRANCH, branch_row};

/// The rows the compact cell keeps under its header (oracle `DETAIL_PREVIEW_LINES`).
pub const PREVIEW_ROWS: usize = 3;

/// How a piece of a line is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Paint {
    Plain,
    Dim,
    Red,
}

/// One line of the cell: a title and the pieces behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    title: &'static str,
    pieces: Vec<(String, Paint)>,
}

impl Step {
    fn plain(&self) -> String {
        let mut out = String::from(self.title);
        out.push_str(BLANK);
        for (piece, _) in &self.pieces {
            out.push_str(piece);
        }
        out
    }

    fn spans(&self, accent: &Style, paint: impl Fn(Paint) -> Style) -> Vec<Span> {
        let mut spans = Vec::with_capacity(self.pieces.len() + 1);
        spans.push(Span::styled(self.title.to_owned() + BLANK, accent.clone()));
        for (piece, style) in &self.pieces {
            spans.push(Span::styled(piece.clone(), paint(*style)));
        }
        spans
    }
}

/// What a call of the cell contributes.
struct Call<'a> {
    actions: &'a [ExplorationAction],
    compound: bool,
    failed: Option<i32>,
}

impl Call<'_> {
    fn reads_only(&self) -> bool {
        self.actions
            .iter()
            .all(|action| matches!(action, ExplorationAction::Read(_)))
    }
}

/// The exit code of a call that ended without success (oracle `CommandOutput::from_execution`: a
/// status other than completed is exit code 1 unless the server said another); `None` while it runs.
pub fn failure(tool: &ToolActivity) -> Option<i32> {
    let ToolKind::Shell { exit_code, .. } = &tool.kind else {
        return None;
    };
    match tool.status {
        ToolStatus::Running => None,
        ToolStatus::Completed => exit_code.filter(|code| *code != 0),
        ToolStatus::Failed | ToolStatus::Declined => {
            Some(exit_code.filter(|code| *code != 0).unwrap_or(1))
        }
    }
}

/// The calls that failed (the header says how many).
pub fn failures(calls: &[&ToolActivity]) -> usize {
    calls.iter().filter(|call| failure(call).is_some()).count()
}

/// The lines of `calls` (oracle `exploring_display_lines`).
pub fn steps(calls: &[&ToolActivity], strings: &Strings) -> Vec<Step> {
    let calls: Vec<Call<'_>> = calls
        .iter()
        .filter_map(|tool| match &tool.kind {
            ToolKind::Shell {
                actions, compound, ..
            } => Some(Call {
                actions,
                compound: *compound,
                failed: failure(tool),
            }),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < calls.len() {
        let call = &calls[at];
        // Reads of calls that did not fail are one line; a failed call stands on its own.
        let group = if call.reads_only() && call.failed.is_none() {
            1 + calls[at + 1..]
                .iter()
                .take_while(|next| next.failed.is_none() && next.reads_only())
                .count()
        } else {
            1
        };
        let members = &calls[at..at + group];
        at += group;
        let mut lines: Vec<Step> = if call.reads_only() {
            let mut names: Vec<&str> = Vec::new();
            for action in members.iter().flat_map(|member| member.actions) {
                if let ExplorationAction::Read(read) = action {
                    for name in read {
                        if !names.contains(&name.as_str()) {
                            names.push(name);
                        }
                    }
                }
            }
            vec![read_step(&names, strings)]
        } else {
            call.actions
                .iter()
                .map(|action| step_of(action, strings))
                .collect()
        };
        if let Some(code) = call.failed
            && let Some(last) = lines.last_mut()
        {
            // A compound command has one exit code, not an outcome for each action; a search that
            // exits 1 may have found nothing: its code is told without calling it a failure.
            let template = if call.compound {
                strings.explore_command_exit
            } else {
                strings.explore_exit
            };
            let search = call
                .actions
                .iter()
                .any(|action| matches!(action, ExplorationAction::Search { .. }));
            let paint = if code == 1 && search {
                Paint::Dim
            } else {
                Paint::Red
            };
            last.pieces
                .push((strings.label(template, &code.to_string()), paint));
        }
        out.extend(lines);
    }
    out
}

fn read_step(names: &[&str], strings: &Strings) -> Step {
    let mut pieces = Vec::new();
    for (index, name) in names.iter().enumerate() {
        if index != 0 {
            pieces.push((strings.explore_names_separator.to_owned(), Paint::Dim));
        }
        pieces.push(((*name).to_owned(), Paint::Plain));
    }
    Step {
        title: strings.explore_read,
        pieces,
    }
}

fn step_of(action: &ExplorationAction, strings: &Strings) -> Step {
    match action {
        ExplorationAction::Read(names) => read_step(
            &names.iter().map(String::as_str).collect::<Vec<_>>(),
            strings,
        ),
        ExplorationAction::List(path) => Step {
            title: strings.explore_list,
            pieces: vec![(path.clone(), Paint::Plain)],
        },
        ExplorationAction::Search { query, path } => {
            let mut pieces = vec![(query.clone(), Paint::Plain)];
            if let Some(path) = path {
                pieces.push((strings.explore_in.to_owned(), Paint::Dim));
                pieces.push((path.clone(), Paint::Plain));
            }
            Step {
                title: strings.explore_search,
                pieces,
            }
        }
    }
}

/// How many visual rows `step` takes in `text_width` columns when wrapped by word with a
/// continuation indent under `step.title`.
fn visual_rows(step: &Step, room: Room, text_width: usize) -> usize {
    let indent = room.segmenter.width(step.title).saturating_add(1);
    let pieces: String = step
        .pieces
        .iter()
        .map(|(piece, _)| piece.as_str())
        .collect();
    if pieces.trim().is_empty() {
        return measure::rows(room.segmenter, step.title, text_width)
            .len()
            .max(1);
    }
    let plain_rows = measure::rows(room.segmenter, &step.plain(), text_width);
    if text_width <= indent {
        // When `indent` reaches the right edge, `Text` clamps continuation indent to
        // `text_width - 1`, leaving 1 column per continuation row.
        return if plain_rows.len() <= 1 {
            1
        } else {
            let rest = step
                .plain()
                .len()
                .saturating_sub(plain_rows[0].len());
            1 + rest.max(1)
        };
    }
    let cont_width = text_width - indent;
    let piece_rows = measure::rows(room.segmenter, &pieces, cont_width)
        .len()
        .max(1);
    if plain_rows
        .first()
        .is_some_and(|first| first.trim_end() == step.title)
    {
        1 + piece_rows
    } else {
        piece_rows
    }
}

/// The steps that fit within `PREVIEW_ROWS`, each paired with its remaining `max_lines` budget.
fn budgeted_steps(steps: &[Step], room: Room) -> Vec<(&Step, usize)> {
    let text_width = usize::try_from(text_room(room).after(BRANCH).width)
        .unwrap_or(0)
        .max(1);
    let mut remaining = PREVIEW_ROWS;
    let mut out = Vec::new();
    for step in steps {
        if remaining == 0 {
            break;
        }
        let used = visual_rows(step, room, text_width).min(remaining);
        out.push((step, remaining));
        remaining -= used;
    }
    out
}

/// The body of the compact cell: the steps that fit in `PREVIEW_ROWS` behind their branch gutter,
/// each wrapped by `Text::rich(..).wrap(TextWrap::Word)` with a hanging indent under its title.
pub fn body(steps: Vec<Step>, room: Room, accent: Style, dim: Style, red: Style) -> AnyWidget {
    let paint = |paint: Paint| match paint {
        Paint::Plain => Style::default(),
        Paint::Dim => dim.clone(),
        Paint::Red => red.clone(),
    };
    let mut column = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch);
    for (index, (step, max_lines)) in budgeted_steps(&steps, room).into_iter().enumerate() {
        let indent =
            u16::try_from(room.segmenter.width(step.title).saturating_add(1)).unwrap_or(u16::MAX);
        let row: AnyWidget = Text::rich(step.spans(&accent, paint))
            .wrap(TextWrap::Word)
            .continuation_indent(indent)
            .max_lines(Some(max_lines))
            .overflow(TextOverflow::Ellipsis)
            .into();
        column = column.child(branch_row(index, row, dim.clone()));
    }
    column.into()
}

pub(super) fn texts(calls: &[&ToolActivity], strings: &Strings, room: Room) -> Vec<Part> {
    let steps = steps(calls, strings);
    let mut parts = Vec::new();
    for (index, (step, _)) in budgeted_steps(&steps, room).into_iter().enumerate() {
        let marker = if index == 0 { BRANCH } else { "  " };
        parts.push(Part::gutter(marker));
        parts.push(Part::text(step.plain()));
    }
    parts
}

#[cfg(test)]
mod tests {
    use rtwk::layout::{CrossAxisAlignment, Expanded, Row};
    use rtwk::style::Style;
    use rtwk::widgets::Text;
    use rtwk_test::{Options, Tester};

    use codex_tui_core::threads::{ExplorationAction, ToolActivity, ToolKind, ToolStatus};

    use super::super::strings::EN;
    use super::super::text::Room;
    use super::super::tool_rows::BULLET;
    use super::{PREVIEW_ROWS, body, steps, texts};

    fn shell_call(actions: Vec<ExplorationAction>) -> ToolActivity {
        ToolActivity::new(
            ToolKind::Shell {
                command: "cat".into(),
                actions,
                compound: false,
                exit_code: Some(0),
                duration_ms: None,
                user_shell: false,
                process_id: None,
                unified_exec: false,
            },
            ToolStatus::Completed,
            None,
        )
    }

    #[test]
    fn wrapped_preview_never_exceeds_preview_rows() {
        let calls = [
            shell_call(vec![ExplorationAction::Read(vec![
                "alpha.rs".into(),
                "beta.rs".into(),
                "gamma.rs".into(),
                "delta.rs".into(),
            ])]),
            shell_call(vec![ExplorationAction::List("src/widgets".into())]),
            shell_call(vec![ExplorationAction::Search {
                query: "needle".into(),
                path: Some("src".into()),
            }]),
        ];
        let refs: Vec<&ToolActivity> = calls.iter().collect();
        let all_steps = steps(&refs, &EN);
        assert_eq!(all_steps.len(), 3);

        for width in [28u16, 20, 14] {
            let room = Room {
                width: i32::from(width),
                ..Room::default()
            };
            let widget = Row::new()
                .spacing(1)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(Text::line(BULLET))
                .child(Expanded::new(
                    1,
                    body(
                        all_steps.clone(),
                        room,
                        Style::new(),
                        Style::new(),
                        Style::new(),
                    ),
                ));
            let mut tester = Tester::with(Options::new().size(width, 10));
            tester.pump_widget(widget);
            let non_empty = tester
                .lines()
                .into_iter()
                .filter(|line| !line.trim().is_empty())
                .count();
            assert!(
                non_empty <= PREVIEW_ROWS,
                "width={width} rendered {non_empty} rows > {PREVIEW_ROWS}:\n{}",
                tester.screen()
            );
            let text_parts: Vec<_> = texts(&refs, &EN, room)
                .into_iter()
                .filter(|part| !part.gutter)
                .collect();
            assert!(
                text_parts.len() <= PREVIEW_ROWS,
                "width={width}: {text_parts:?}"
            );
            if width == 20 {
                // Step 0 wraps to >= 2 rows at width 20, so step 2 cannot fit.
                assert!(
                    !tester.screen().contains("Search"),
                    "width={width} mounted overflow step:\n{}",
                    tester.screen()
                );
                assert!(
                    !text_parts.iter().any(|part| part.text.contains("Search")),
                    "width={width} text projection kept unmounted step: {text_parts:?}"
                );
            }
        }
    }
}
