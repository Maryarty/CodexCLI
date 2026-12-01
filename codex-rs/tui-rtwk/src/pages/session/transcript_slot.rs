//! The transcript's place in the page: one `PlanScope` over everything that reads the plan, and the
//! transcript with the layers that stand around it (the welcome blossom over an empty draft, the
//! walk of the folds).

use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::foundation::ListenableBuilder;
use rtwk::layout::{Alignment, Stack, StackFit};

use crate::pages::session::thread_ui::{Overlay, OverlayController, ThreadUi, merged};
use crate::pages::session::transcript::plan::PlanScope;
use crate::pages::session::transcript::{Transcript, TranscriptModes};

/// The one plan the transcript, the composer's mode layers and the reader's verbs share: it
/// follows the presentation (Ctrl+T, browsing the prompts).
pub(super) fn plan_scope(ui: &Rc<ThreadUi>, child: AnyWidget) -> AnyWidget {
    let ui = ui.clone();
    ListenableBuilder::new(ui.modes.listenable(), move |_, _| {
        PlanScope {
            detailed: ui.modes.detailed(),
            child: child.clone(),
        }
        .into()
    })
    .into()
}

/// The transcript with its startup header; the welcome blossom shows over an empty draft, so the
/// transcript listens to the draft and the overlay itself, and to the presentation. The walk of
/// the folds (F4) is the layer around it.
pub(super) fn transcript(
    ui: &Rc<ThreadUi>,
    modes: &TranscriptModes,
    overlay: &OverlayController,
    inline_draft: bool,
) -> Stack {
    let listen = merged([
        overlay.listenable(),
        ui.draft_flags(),
        ui.modes.listenable(),
    ]);
    let (ui, overlay, activity) = (ui.clone(), overlay.clone(), modes.activity.clone());
    let live = ListenableBuilder::new(listen, move |_, _| {
        let blossom = ui.composer.text.text().is_empty()
            && !ui.composer.draft.shell()
            && !ui.composer.draft.is_confirmed()
            && overlay.value() == Overlay::None
            && !ui.composer.history.searching();
        activity.layer(
            ui.follow.list(),
            Transcript {
                ui: ui.clone(),
                inline_draft,
                blossom,
                detailed: ui.modes.detailed(),
            },
        )
    });
    Stack::new()
        .fit(StackFit::Passthrough)
        .alignment(Alignment::CENTER)
        .child(live)
}
