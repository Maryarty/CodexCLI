//! What lies over the page: a window of three rows or fewer shows nothing, the running state
//! included (`ui_snapshots_small_heights_idle`). The page keeps its layout and clips, and a
//! blank sheet laid over it covers it independently of the page's layout.

use std::rc::Rc;

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::gestures::IgnorePointer;
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, Expanded, Flexible, MainAxisSize, SizedBox, Stack,
    StackFit,
};
use rtwk::provider::select;
use rtwk::style::Style;
use rtwk::{AnyWidget, Cx, LayoutBuilder, StatelessWidget, impl_widget};

use codex_tui_core::screens::ScreenStates;

use codex_tui_core::screens::pets::Motion;

use crate::pages::session::composer::images;
use crate::pages::session::footer::Effort;
use crate::sheets::pets::ambient;
use crate::widgets::directives::Listener;

use super::chord_guide::ChordGuide;
use super::field_keys::{BannerBlocked, FieldKeys, Keys};
use super::frame::Frame;
use super::{
    Chat, ChatMsg, ChatState, Presentation, bindings, bottom, chord_guide, reader, slot, title,
};

/// The window height under which the chat draws nothing.
const HIDDEN_BELOW_ROWS: i32 = 4;

pub(super) fn view(state: &ChatState, w: &Chat, cx: &mut Cx<'_, ChatState>) -> AnyWidget {
    let frame = Frame::read(state, w, cx);
    let inline_draft = super::super::transcript_header::startup_draft(&frame.session)
        && AppBinding::maybe_of(cx).is_some_and(|binding| binding.mode() == ScreenMode::Inline);
    let transcript = reader::pane(state, w, &frame, inline_draft);
    let slot = slot::slot(state, w, cx, &frame);
    let editing = slot.editing;
    let body = bottom::body(state, w, cx, &frame, slot);
    let titles = if w.presentation.focused() {
        title::titles(cx, &frame)
    } else {
        Vec::new()
    };
    // the one owner of the effort ignition: the status line, the composer's aura and its prompt
    // are played by its clock
    let body = Effort::over(cx, bottom::with_titles(&frame, body, titles).into());
    let guide = chord_guide::guide(w.ui.draft.clone(), frame.keymap.clone());
    let page = page(
        transcript,
        body.into(),
        inline_draft,
        guide,
        pet(state, w, &frame),
    );
    let voice = select::<ScreenStates, bool, _>(cx, |screens| screens.voice.has_control_owner());
    let focus = bindings::focus(state, cx, &frame, &w.ui, w.presentation, voice, page);
    let mut shown = Stack::new().fit(StackFit::Expand).child(focus);
    if let Some(send) = &state.send {
        shown = shown.child(FieldKeys {
            keys: field_keys(state, w, &frame, send, voice, editing),
        });
    }
    if let Some(on_edge) = &state.edges {
        shown = shown.child(Listener {
            on_edge: on_edge.clone(),
        });
    }
    bindings::hints(cx, &frame, AnyWidget::from(shown))
}

/// What the keys before the composer's field read of this build.
fn field_keys(
    state: &ChatState,
    w: &Chat,
    frame: &Frame,
    send: &Rc<dyn Fn(ChatMsg)>,
    voice: bool,
    editing: bool,
) -> Keys {
    let thread = &frame.thread;
    let menu = state.banner.quick_menu.get();
    Keys {
        node: state.node.clone(),
        ui: w.ui.clone(),
        keymap: frame.keymap.clone(),
        send: send.clone(),
        banner: state.banner.clone(),
        blocked: BannerBlocked {
            running: thread.task_running(),
            overlay: state.shortcuts,
            edit: !editing
                && !menu
                && !state.shortcuts
                && (frame.run.asking > 0
                    || !thread.queue().is_empty()
                    || !thread.rejected_steers().is_empty()),
        },
        control: frame
            .session
            .cycle_label(thread, frame.drawn.offer)
            .is_some()
            && !w.ui.draft.searching(),
        voice,
        workspace: w.presentation != Presentation::Solo,
    }
}

/// The transcript above the bottom pane, the guide of a held chord at the bottom right, and the
/// blank sheet over all. The live inline region fits its rows after settled output leaves it.
pub(super) fn page(
    transcript: Stack,
    body: AnyWidget,
    inline_draft: bool,
    guide: ChordGuide,
    pet: ambient::Pet,
) -> Stack {
    let page = ChatColumn {
        transcript: ambient::reserve(transcript),
        body: Bottom { child: body },
        inline_draft,
    };
    let blank = LayoutBuilder::new(|_, constraints| {
        if constraints.max_height < HIDDEN_BELOW_ROWS {
            BoxWidget::new().style(Style::new()).into()
        } else {
            SizedBox::shrink().into()
        }
    });
    Stack::new().fit(StackFit::Expand).child(ambient::cover(
        pet,
        Stack::new()
            .fit(StackFit::Expand)
            .child(images::page_room(page.into()))
            .child(guide)
            .child(blank)
            .into(),
    ))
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
        let transcript = self.transcript.clone();
        let transcript = if self.inline_draft {
            transcript
        } else if inline {
            Flexible::new(1, transcript).into()
        } else {
            Expanded::new(1, transcript).into()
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

pub(super) fn pet(state: &ChatState, w: &Chat, frame: &Frame) -> ambient::Pet {
    let motion = match () {
        () if frame.run.asking > 0 => Motion::Waiting,
        () if frame.run.running() => Motion::Running,
        () if frame.run.failure(&frame.session).is_some() => Motion::Failed,
        () => Motion::Idle,
    };
    ambient::Pet {
        thread: frame.thread.id().clone(),
        motion,
        hidden: state.shortcuts
            || !w.presentation.focused()
            || state.banner.quick_menu.get()
            || frame.searching.is_some()
            || state.editing(frame.run.asking),
        ui: w.ui.clone(),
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
        IgnorePointer::new()
            .ignoring(
                crate::sheets::approvals::patch_route_active(cx)
                    || crate::sheets::select::plan_route_thread(cx).is_some(),
            )
            .child(self.child.clone())
            .into()
    }
}
