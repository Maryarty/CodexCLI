//! The page around the bottom pane: the transcript above it, the guide of a held chord, the
//! blank sheet over all and the pet under the lot.

use std::rc::Rc;

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::gestures::{IgnorePointer, Listener, MouseRegion, PointerEvent};
use rtwk::layout::{
    BoxWidget, CellPainter, Column, CrossAxisAlignment, CustomPaint, Expanded, Flexible,
    MainAxisSize, Positioned, SizedBox, Stack, StackFit,
};
use rtwk::prelude::Mods;
use rtwk::provider::{Provider, select};
use rtwk::render::Canvas;
use rtwk::style::{Attrs, Color, Style};
use rtwk::{
    AnyWidget, Cx, LayoutBuilder, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget,
    map_static,
};

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::threads::ThreadModel;

use crate::app::theme::Tokens;
use crate::pages::session::composer::chord_guide::ChordReveal;
use crate::pages::session::composer::images::{PageRows, page_room};
use crate::pages::session::composer::popups::options::{MentionOptions, SlashOptions};
use crate::pages::session::composer_slot::{Stand, asking};
use crate::pages::session::thread_ui::{Overlay, OverlayController, ThreadUi};
use crate::pages::session::transcript::TranscriptModes;
use crate::pages::session::transcript::find::Phase;
use crate::sheets::pets::ambient;

use super::{AmbientPet, Presentation};

/// Whether composer popups (`SlashOptions` / `MentionOptions`) are overlaid over the transcript
/// stack by [`ChatColumn`] instead of mounted inside `ComposerBox`'s `Column`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::pages::session) struct OverlayPopups(pub bool);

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
        ui: ui.clone(),
        presentation,
    };
    let column: AnyWidget = if presentation != Presentation::Reader {
        HoverLinkForeground {
            child: column.into(),
        }
        .into()
    } else {
        column.into()
    };
    // the composer under it shows what the page's rows allow (image rows, thumbnails)
    let mut sheet = Stack::new()
        .fit(StackFit::Expand)
        .child(page_room(column))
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

#[derive(Clone)]
struct ChatColumn {
    transcript: AnyWidget,
    body: Bottom,
    inline_draft: bool,
    ui: Rc<ThreadUi>,
    presentation: Presentation,
}

impl PartialEq for ChatColumn {
    fn eq(&self, other: &Self) -> bool {
        self.transcript == other.transcript
            && self.body == other.body
            && self.inline_draft == other.inline_draft
            && Rc::ptr_eq(&self.ui, &other.ui)
            && self.presentation == other.presentation
    }
}

impl_widget!(stateless eq ChatColumn);

impl StatelessWidget for ChatColumn {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let inline = Provider::<PageRows>::maybe_of(cx, true).map_or_else(
            || AppBinding::maybe_of(cx).is_some_and(|binding| binding.mode() == ScreenMode::Inline),
            |page| page.inline,
        );
        let overlay = !inline
            && !self.inline_draft
            && self.presentation.focused()
            && select::<TuiSettings, bool, _>(cx, |s| s.transcript_owned)
            && !select::<ThreadModel, bool, _>(cx, |t| t.task_running() || t.read_only())
            && {
                let id = select::<ThreadModel, _, _>(cx, |t| t.id().clone());
                asking(cx, &id) == 0
            };
        let transcript_area: AnyWidget = if inline || self.inline_draft {
            self.transcript.clone()
        } else {
            Stack::new()
                .fit(StackFit::Expand)
                .child(self.transcript.clone())
                .child(
                    Positioned::new(PopupOverlay {
                        ui: self.ui.clone(),
                        enabled: overlay,
                    })
                    .left(0)
                    .right(0)
                    .bottom(0),
                )
                .into()
        };
        let transcript = match (self.inline_draft, inline) {
            (true, _) => transcript_area,
            (false, true) => Flexible::new(1, transcript_area).into(),
            (false, false) => Expanded::new(1, transcript_area).into(),
        };
        let main_axis = if inline {
            MainAxisSize::Min
        } else {
            MainAxisSize::Max
        };
        let body = Provider::value(OverlayPopups(overlay))
            .update_should_notify(|old, new| old != new)
            .child(self.body.clone());
        Column::new()
            .main_axis_size(main_axis)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .overflow_intended(true)
            .child(transcript)
            .child(body)
            .into()
    }
}

/// Overlays open slash/mention popups at the bottom of the transcript stack without shifting the
/// transcript scroll position, composer cursor, or footer rows.
#[derive(Clone)]
struct PopupOverlay {
    ui: Rc<ThreadUi>,
    enabled: bool,
}

impl PartialEq for PopupOverlay {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.enabled == other.enabled
    }
}

impl_widget!(stateless eq PopupOverlay);

impl StatelessWidget for PopupOverlay {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if !self.enabled {
            return SizedBox::shrink().into();
        }
        let ui = self.ui.clone();
        let slash = ui.composer.slash.clone();
        let mentions = ui.composer.mentions.clone();
        let find_phase =
            Provider::<TranscriptModes>::maybe_of(cx, false).map(|modes| modes.find.phase.clone());
        let listen = Rc::new(<dyn Listenable>::merge([
            Some(slash.shown().clone() as Rc<dyn Listenable>),
            Some(mentions.session().clone() as Rc<dyn Listenable>),
            Some(OverlayController::listen(cx)),
            Some(ui.questions.listenable()),
            find_phase.clone().map(|p| p as Rc<dyn Listenable>),
        ]));
        ListenableBuilder::new(listen, move |cx, _| {
            let find_open = find_phase
                .as_ref()
                .is_some_and(|phase| phase.value() != Phase::Closed);
            let overlay_open = OverlayController::of(cx).value() != Overlay::None;
            if find_open
                || overlay_open
                || !(slash.is_open() || mentions.is_open())
                || Stand::of(cx, &ui, true) != Stand::Composer
            {
                return SizedBox::shrink().into();
            }
            BoxWidget::new()
                .style(Style::new())
                .child(
                    Column::new()
                        .main_axis_size(MainAxisSize::Min)
                        .cross_axis_alignment(CrossAxisAlignment::Start)
                        .overflow_intended(true)
                        .child(
                            MentionOptions {
                                mentions: mentions.clone(),
                            }
                            .widget(),
                        )
                        .child(
                            SlashOptions {
                                slash: slash.clone(),
                            }
                            .widget(),
                        ),
                )
                .into()
        })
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

/// Follows mouse motion over the owned screen and updates the foreground color of any OSC 8
/// hyperlink run under the pointer (oracle `link_hover::paint_hover_foreground`), restoring the
/// resting foreground when the pointer moves away.
#[derive(Clone, PartialEq)]
struct HoverLinkForeground {
    child: AnyWidget,
}

#[derive(Default)]
struct HoverLinkState {
    hover: Option<(i32, i32)>,
}

enum HoverLinkMsg {
    Hover(PointerEvent),
    Exit,
}

impl StatefulWidget for HoverLinkForeground {
    type State = HoverLinkState;

    fn create_state(&self) -> HoverLinkState {
        HoverLinkState::default()
    }
}

impl_widget!(stateful eq HoverLinkForeground);

impl State for HoverLinkState {
    type Widget = HoverLinkForeground;
    type Msg = HoverLinkMsg;

    fn update(&mut self, msg: HoverLinkMsg, _: &HoverLinkForeground, _: &mut Cx<'_, Self>) -> Rebuild {
        let next = match msg {
            HoverLinkMsg::Hover(event)
                if event.modifiers.is_empty()
                    || event.modifiers.contains(Mods::CTRL)
                    || event.modifiers.contains(Mods::SUPER) =>
            {
                Some((event.x, event.y))
            }
            HoverLinkMsg::Hover(_) | HoverLinkMsg::Exit => None,
        };
        if self.hover == next {
            Rebuild::No
        } else {
            self.hover = next;
            Rebuild::Yes
        }
    }

    fn build(&self, w: &HoverLinkForeground, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let accent = Tokens::of(cx).accent().fg;
        let painted = CustomPaint::new()
            .foreground_painter(LinkHoverPainter {
                hover: self.hover,
                accent,
            })
            .child(w.child.clone());
        let listener = Listener::new()
            .on_pointer_hover(map_static!(cx, PointerEvent => HoverLinkMsg, HoverLinkMsg::Hover))
            .child(painted);
        MouseRegion::new()
            .on_exit(map_static!(cx, PointerEvent => HoverLinkMsg, |_| HoverLinkMsg::Exit))
            .child(listener)
            .into()
    }
}

#[derive(Debug, PartialEq)]
struct LinkHoverPainter {
    hover: Option<(i32, i32)>,
    accent: Option<Color>,
}

impl CellPainter for LinkHoverPainter {
    fn paint(&self, canvas: &mut Canvas<'_>, width: i32, height: i32) {
        let (Some((lx, ly)), Some(accent)) = (self.hover, self.accent) else {
            return;
        };
        if lx < 0 || ly < 0 || lx >= width || ly >= height {
            return;
        }
        let sx = canvas.origin_x().saturating_add(lx);
        let sy = canvas.origin_y().saturating_add(ly);
        if sx < 0 || sy < 0 {
            return;
        }
        let (x, y) = (sx as usize, sy as usize);
        let (sw, sh) = (canvas.surface().width(), canvas.surface().height());
        if x >= sw || y >= sh {
            return;
        }
        let sid = canvas.surface().style(x, y);
        let link_id = canvas.styles().link_id_of(sid);
        if link_id == 0 {
            return;
        }
        let mut start = x;
        while start > 0 && canvas.styles().link_id_of(canvas.surface().style(start - 1, y)) == link_id
        {
            start -= 1;
        }
        let mut end = x + 1;
        while end < sw && canvas.styles().link_id_of(canvas.surface().style(end, y)) == link_id {
            end += 1;
        }
        let uri = canvas.styles().link_uri(link_id).to_owned();
        let row_base = y * sw;
        for col in start..end {
            let sid = canvas.surface().style(col, y);
            let attrs = canvas.styles().attrs_of(sid);
            if attrs.intersects(Attrs::REVERSE) {
                continue;
            }
            let fg = canvas.styles().fg_of(sid);
            let new_fg = if fg == accent {
                Default::default()
            } else {
                accent
            };
            let bg = canvas.styles().bg_of(sid);
            let ul = canvas.styles().underline_color_of(sid);
            let new_sid = canvas
                .styles_mut()
                .style(new_fg, bg, attrs, ul, Some(&uri));
            let (_, styles) = canvas.surface_mut().cells_styles_mut();
            styles[row_base + col] = new_sid.0;
        }
        canvas.surface_mut().mark_dirty(y, start, end);
    }

    fn should_repaint(&self, old: &dyn CellPainter) -> bool {
        (old as &dyn std::any::Any)
            .downcast_ref::<Self>()
            .is_none_or(|o| o != self)
    }
}
