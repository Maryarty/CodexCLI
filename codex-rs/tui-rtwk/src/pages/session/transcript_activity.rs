//! The tool row of the virtualized transcript: the shell of the tool cells
//! (`cells/exec.rs`, `tool_call.rs`, `computer_activity.rs`). Flutter's
//! `ExpansionTile` state: the row keeps `expanded`, draws the bullet and the
//! shared control, the cell file says what its header, body and control are.

use std::sync::Arc;

use rtwk::gestures::ExcludeSelection;
use rtwk::layout::{Column, CrossAxisAlignment, Expanded, MainAxisSize, Row};
use rtwk::provider::Provider;
use rtwk::style::{Attrs, Style};
use rtwk::text::{DefaultTextStyle, segmenter_of};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};
use rtwk_rich::highlight::SyntaxTheme;

use codex_tui_core::threads::{ItemKey, McpCall, ToolActivity, ToolKind, Transcript};

use crate::app::theme::Tokens;

use super::cells::disclosure::{self, disclosing};
use super::cells::strings::Strings;
use super::cells::text::Room;
use super::cells::tool_rows::{BULLET, Env, Parts};
use super::cells::{computer_activity, exec, tool_call};

#[derive(Clone, PartialEq)]
pub(super) struct ToolRow {
    pub first: Arc<ToolActivity>,
    pub rest: Vec<Arc<ToolActivity>>,
    pub output_lines: Option<usize>,
    pub detailed: bool,
    pub inline_room: Option<Room>,
}

/// Whether the tool row draws a closed control, which makes it an F4 stop.
pub(in crate::pages::session) fn has_control(
    first: &ToolActivity,
    strings: &Strings,
    room: Room,
    inline: bool,
) -> bool {
    match first.kind {
        ToolKind::Shell { .. } => exec::has_control(first, strings, room, inline),
        ToolKind::Mcp(_) => !inline,
        ToolKind::Dynamic(_) => true,
    }
}

/// Inputs that can change F4 stops. For streams whose command can gain or lose an
/// output-only control this records eligibility, independently of output revisions.
#[derive(Clone, PartialEq)]
pub(in crate::pages::session) struct ActivityStamp {
    metadata: u64,
    room: Room,
    inline: bool,
    output_stops: Vec<(ItemKey, bool)>,
}

impl ActivityStamp {
    pub(in crate::pages::session) fn of(
        transcript: &Transcript,
        strings: &Strings,
        room: Room,
        inline: bool,
    ) -> Self {
        let mut output_stops: Vec<_> = transcript
            .streamed_shell_output_lines()
            .filter_map(|(key, tool, initial, current)| {
                if !exec::tracks_output_control(tool, initial) {
                    return None;
                }
                let has = exec::has_output_control(tool, Some(current), strings, room);
                (initial != 0 || has).then(|| (key.clone(), has))
            })
            .collect();
        output_stops.sort_unstable();
        Self {
            metadata: transcript.activity_revision(),
            room,
            inline,
            output_stops,
        }
    }
}

impl ToolRow {
    /// A compact shell reads the actual layout width before building its disclosure. The inline
    /// viewport already knows it (`inline_room`): there the row needs no `LayoutBuilder`, whose
    /// height the terminal history cannot measure before its first layout (a committed
    /// command lost its last rows).
    pub(super) fn measured(self) -> AnyWidget {
        if self.detailed || !matches!(self.first.kind, ToolKind::Shell { .. }) {
            return self.into();
        }
        if let Some(room) = self.inline_room {
            return Provider::value(room).child(AnyWidget::from(self)).into();
        }
        let tool: AnyWidget = self.into();
        LayoutBuilder::new(move |cx, bounds| {
            Provider::value(Room {
                width: bounds.max_width,
                segmenter: segmenter_of(cx),
            })
            .child(tool.clone())
            .into()
        })
        .into()
    }

    fn calls(&self) -> impl Iterator<Item = &ToolActivity> {
        std::iter::once(self.first.as_ref()).chain(self.rest.iter().map(Arc::as_ref))
    }
}

#[derive(Default)]
pub(super) struct ToolRowState {
    expanded: bool,
}

impl StatefulWidget for ToolRow {
    type State = ToolRowState;

    fn create_state(&self) -> ToolRowState {
        ToolRowState::default()
    }
}

impl State for ToolRowState {
    type Widget = ToolRow;
    type Msg = bool;

    fn update(&mut self, expanded: bool, _: &ToolRow, _: &mut Cx<'_, Self>) -> Rebuild {
        self.expanded = expanded;
        Rebuild::Yes
    }

    fn build(&self, widget: &ToolRow, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let strings = super::cells::strings::of(cx);
        let syntax = SyntaxTheme::of(cx);
        let expanded = widget.detailed || disclosure::expanded(cx, self.expanded);
        let env = Env {
            strings,
            tokens: &tokens,
            syntax: &syntax,
            detailed: widget.detailed,
            expanded,
            inline: widget.inline_room.is_some(),
        };
        let calls: Vec<&ToolActivity> = widget.calls().collect();
        let parts = match &calls[0].kind {
            ToolKind::Shell { .. } => {
                let room =
                    Provider::<Room>::maybe_of(cx, true).map_or_else(Room::default, |room| *room);
                exec::parts(&calls, &env, widget.output_lines, room)
            }
            ToolKind::Mcp(_) if calls[0].is_computer_activity() => {
                let group: Vec<&McpCall> = calls
                    .iter()
                    .filter_map(|call| match &call.kind {
                        ToolKind::Mcp(call) if call.is_computer_activity() => Some(call),
                        _ => None,
                    })
                    .collect();
                computer_activity::parts(&group, &env)
            }
            ToolKind::Mcp(call) => tool_call::mcp(call, &env, widget.inline_room),
            ToolKind::Dynamic(call) => tool_call::dynamic(call, &env),
        };
        let control = tokens.dim().attrs(Attrs::DIM);
        match parts {
            Parts::Plain(content, label) => match label.filter(|_| !widget.detailed) {
                Some(label) => disclosing(cx, content, label, control, expanded),
                None => content,
            },
            Parts::Rows(rows) => {
                // the cell the reader has the focus on (F4) has its first row underlined (oracle
                // `render_disclosure`)
                let header = if disclosure::focused(cx) && !widget.detailed {
                    DefaultTextStyle::new(Style::new().attrs(Attrs::UNDERLINE), rows.header).into()
                } else {
                    rows.header
                };
                let mut content = Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .child(header);
                for row in rows.body {
                    content = content.child(row);
                }
                // The control hangs off the cell's left edge, the bullet's column included.
                let cell: AnyWidget = Row::new()
                    .spacing(1)
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .child(ExcludeSelection::new(Text::line(BULLET).style(rows.mark)))
                    .child(Expanded::new(1, content))
                    .into();
                match rows.disclosure.filter(|_| !widget.detailed) {
                    Some(label) => disclosing(cx, cell, label, control, expanded),
                    // A narrower window can reveal the control while a range is selected.
                    // Keep the cell first in the same column so its selectable rows stay mounted.
                    None => Column::new()
                        .main_axis_size(MainAxisSize::Min)
                        .cross_axis_alignment(CrossAxisAlignment::Stretch)
                        .child(cell)
                        .into(),
                }
            }
        }
    }
}

impl_widget!(stateful eq ToolRow);
