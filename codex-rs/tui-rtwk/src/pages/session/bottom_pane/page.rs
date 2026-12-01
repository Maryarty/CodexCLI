//! The page around the bottom pane: the transcript above it, the guide of a held chord, the
//! blank sheet over all and the pet under the lot.

use std::rc::Rc;

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::gestures::IgnorePointer;
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, Expanded, Flexible, MainAxisSize, SizedBox, Stack,
    StackFit,
};
use rtwk::style::Style;
use rtwk::{AnyWidget, Cx, LayoutBuilder, StatelessWidget, impl_widget};

use crate::pages::session::composer::chord_guide::ChordReveal;
use crate::pages::session::composer::images::page_room;
use crate::pages::session::thread_ui::ThreadUi;
use crate::sheets::pets::ambient;

use super::{AmbientPet, Presentation};

/// The window height under which the chat draws nothing.
const HIDDEN_BELOW_ROWS: i32 = 4;

/// The transcript above the bottom pane, the guide of a held chord at the bottom right, the blank
/// sheet over all (not for the reader), and the pet under the lot. The live inline region fits its rows after settled
/// output leaves it.
pub(in crate::pages::session) fn page(
    transcript: Stack,
    body: AnyWidget,
    inline_draft: bool,
    ui: &Rc<ThreadUi>,
    presentation: Presentation,
) -> Stack {
    let column = ChatColumn {
        transcript: ambient::reserve(transcript),
        body: Bottom { child: body },
        inline_draft,
    };
    // the composer under it shows what the page's rows allow (image rows, thumbnails)
    let mut sheet = Stack::new()
        .fit(StackFit::Expand)
        .child(page_room(column.into()))
        .child(ChordReveal);
    // the reader is the transcript view alone: it draws its rows at any height
    if presentation != Presentation::Reader {
        sheet = sheet.child(LayoutBuilder::new(|_, constraints| {
            if constraints.max_height < HIDDEN_BELOW_ROWS {
                BoxWidget::new().style(Style::new()).into()
            } else {
                SizedBox::shrink().into()
            }
        }));
    }
    Stack::new().fit(StackFit::Expand).child(AmbientPet {
        ui: ui.clone(),
        presentation,
        child: sheet.into(),
    })
}

#[derive(Clone, PartialEq)]
struct ChatColumn {
    transcript: AnyWidget,
    body: Bottom,
    inline_draft: bool,
}

impl_widget!(stateless eq ChatColumn);

impl StatelessWidget for ChatColumn {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let inline =
            AppBinding::maybe_of(cx).is_some_and(|binding| binding.mode() == ScreenMode::Inline);
        let transcript = match (self.inline_draft, inline) {
            (true, _) => self.transcript.clone(),
            (false, true) => Flexible::new(1, self.transcript.clone()).into(),
            (false, false) => Expanded::new(1, self.transcript.clone()).into(),
        };
        let main_axis = if inline {
            MainAxisSize::Min
        } else {
            MainAxisSize::Max
        };
        Column::new()
            .main_axis_size(main_axis)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .overflow_intended(true)
            .child(transcript)
            .child(self.body.clone())
            .into()
    }
}

/// Patch and plan prompts leave the transcript's pointer input available. The composer
/// beneath the prompt keeps its widgets and draft while its pointer input is off.
#[derive(Clone, PartialEq)]
struct Bottom {
    child: AnyWidget,
}

impl_widget!(stateless eq Bottom);

impl StatelessWidget for Bottom {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let covered = crate::sheets::approvals::patch_route_active(cx)
            || crate::sheets::select::plan_route_thread(cx).is_some();
        IgnorePointer::new()
            .ignoring(covered)
            .child(self.child.clone())
            .into()
    }
}
