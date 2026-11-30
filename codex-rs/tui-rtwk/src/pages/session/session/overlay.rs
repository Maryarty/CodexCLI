//! What lies over the page: a window of three rows or fewer shows nothing, the running state
//! included (`ui_snapshots_small_heights_idle`). The page keeps its layout and clips, and a
//! blank sheet laid over it covers it independently of the page's layout.

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::gestures::IgnorePointer;
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, Expanded, Flexible, MainAxisSize, SizedBox, Stack,
    StackFit,
};
use rtwk::style::Style;
use rtwk::{AnyWidget, Cx, LayoutBuilder, StatelessWidget, impl_widget};

use codex_tui_core::screens::pets::Motion;

use crate::pages::session::composer::chord_guide::ChordReveal;
use crate::pages::session::composer::chords::{self, LeaderGates, LeaderTarget};
use crate::pages::session::composer::images;
use crate::pages::session::footer::Effort;
use crate::pages::session::key_actions::KeyAction;
use crate::pages::session::key_actions::voice_mute::VoiceMute;
use crate::pages::session::keys;
use crate::pages::session::live::browse::Browse;
use crate::sheets::pets::ambient;
use crate::sheets::select::hud::Step as PresetStep;
use crate::widgets::directives::Listener;

use super::frame::Frame;
use super::{Chat, ChatMsg, ChatState, Presentation, bottom, input, reader, send, slot, title};

/// The window height under which the chat draws nothing.
const HIDDEN_BELOW_ROWS: i32 = 4;

pub(super) fn view(state: &ChatState, w: &Chat, cx: &mut Cx<'_, ChatState>) -> AnyWidget {
    let frame = Frame::read(state, w, cx);
    let inline_draft = super::super::transcript_header::startup_draft(&frame.session)
        && AppBinding::maybe_of(cx).is_some_and(|binding| binding.mode() == ScreenMode::Inline);
    let transcript = reader::pane(state, w, &frame, inline_draft);
    let slot = slot::slot(state, w, cx, &frame);
    let composer_active =
        !frame.forking && frame.provider.is_none() && !frame.thread.read_only() && !slot.editing;
    let body = bottom::body(state, w, cx, &frame, slot);
    let titles = if w.presentation.focused() {
        title::titles(cx, &frame)
    } else {
        Vec::new()
    };
    // the one owner of the effort ignition: the status line, the composer's aura and its prompt
    // are played by its clock
    let body = Effort::over(cx, bottom::with_titles(&frame, body, titles).into());
    let page = crate::pages::session::composer::slash_options::dismiss_scope(
        w.ui.clone(),
        page(transcript, body.into(), inline_draft, pet(state, w, &frame)).into(),
    );
    let control = frame
        .session
        .cycle_label(&frame.thread, frame.drawn.offer)
        .is_some()
        && !w.ui.draft.searching();
    let leader = chords::leader_layer(
        LeaderGates {
            ui: w.ui.clone(),
            keymap: frame.keymap.clone(),
            control,
            voice_controls: VoiceMute::enabled(cx),
            workspace: w.presentation != Presentation::Solo,
            focused: w.presentation.focused(),
            provisional: send::provisional(cx),
            composer_active,
        },
        cx.map(|target| match target {
            LeaderTarget::ChangeHost => ChatMsg::Cycle,
            LeaderTarget::SelectTranscript => ChatMsg::Action(keys::Action::Select),
            LeaderTarget::OpenPresets => ChatMsg::Presets(PresetStep::Open),
            LeaderTarget::VoiceMute => ChatMsg::Action(keys::Action::VoiceMute),
            LeaderTarget::CloseTranscript => ChatMsg::Action(keys::Action::CloseTranscript),
            LeaderTarget::OpenTranscript => ChatMsg::Browse(Browse::Details),
            LeaderTarget::Workspace(msg) => ChatMsg::Workspace(msg),
        }),
        page,
    );
    let focus = input::focus(state, cx, &frame, w.presentation, leader);
    // A directive can replace the keyed focus in the same flush as its input.
    let mut shown = Stack::new().fit(StackFit::Expand).child(focus);
    if let Some(on_edge) = &state.edges {
        shown = shown.child(Listener {
            on_edge: on_edge.clone(),
        });
    }
    input::hints(cx, &frame, AnyWidget::from(shown))
}

/// The transcript above the bottom pane, the guide of a held chord at the bottom right, and the
/// blank sheet over all. The live inline region fits its rows after settled output leaves it.
pub(super) fn page(
    transcript: Stack,
    body: AnyWidget,
    inline_draft: bool,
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
            .child(ChordReveal)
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
