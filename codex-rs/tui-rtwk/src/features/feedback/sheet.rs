//! The `/feedback` flow as one sheet (ADR-013; oracle `bottom_pane/feedback_view.rs` and
//! `feedback_note_view.rs`): the category list, the consent list and the note, each the next
//! step of the same dialog. Which step it is, what was picked and the note typed so far are the
//! sheet's drawn state; only the submit crosses into the domain, as the verb `Intent::Submit`.
//! In Flutter it is one `showModalBottomSheet` whose content is swapped by a `PageView`.

use std::cell::RefCell;
use std::rc::Rc;

use rtwk::editing::TextEditingController;
use rtwk::focus::FocusNode;
use rtwk::overlay::close_dialog;
use rtwk::provider::{Provider, read, select};
use rtwk::scroll::ScrollController;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::features::FeatureStates;
use codex_tui_core::features::feedback::{Audience, Destination, Intent, SafetySubject};
use codex_tui_core::kit::paste_burst::PasteBurst;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::dialogs::Attachments;

use super::note::{self, NoteView};
use super::steps::{self, Step};
use crate::features::verb;
use crate::sheets::dialogs::strings;
use crate::widgets::options::Options;

/// The sheet: the step it opens at, a note it starts with (a debug entry's) and the thread's
/// last turn the report is tagged with.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedbackSheet {
    pub start: Step,
    pub text: &'static str,
    pub turn_id: Option<String>,
}

pub struct SheetState {
    step: Step,
    options: Options,
    text: TextEditingController,
    node: FocusNode,
    /// Scroll position of the note step's disclosure.
    scroll: ScrollController,
    /// The note's burst detector (oracle `FeedbackNoteView.paste_burst`): Enter inside a
    /// paste is a line of the note, not the send.
    burst: Rc<RefCell<PasteBurst>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Close,
    /// Move the category cursor by `delta` rows, wrapping at the ends.
    Move(i64),
    /// Accept the highlighted category row.
    AcceptCategory,
    /// A category was picked (its row).
    Category(usize),
    /// The consent was answered.
    Consent(bool),
    /// Enter, or `Ctrl+S`: the report goes out.
    Submit(Destination),
    /// A page of the disclosure up or down.
    Scroll(i32),
}

impl StatefulWidget for FeedbackSheet {
    type State = SheetState;

    fn create_state(&self) -> SheetState {
        SheetState {
            step: self.start,
            options: Options::new(),
            text: TextEditingController::new(""),
            node: FocusNode::new(),
            scroll: ScrollController::new(),
            burst: Rc::new(RefCell::new(PasteBurst::default())),
        }
    }
}

impl_widget!(stateful eq FeedbackSheet);

impl SheetState {
    fn submit(&mut self, destination: Destination, w: &FeedbackSheet, cx: &mut Cx<'_, Self>) {
        let Step::Note {
            category,
            include_logs,
        } = self.step
        else {
            return;
        };
        let rollout = read::<ScreenStates, _>(cx)
            .dialogs
            .attachments
            .rollout
            .clone();
        let note = self.text.value().text().to_string();
        let intent = match Provider::<SafetySubject>::maybe_of(cx, false) {
            Some(subject) => Intent::SubmitForSafety {
                subject: subject.as_ref().clone(),
                note,
                rollout,
                include_logs,
                destination,
            },
            None => Intent::Submit {
                category,
                note,
                turn_id: w.turn_id.clone(),
                rollout,
                include_logs,
                destination,
            },
        };
        verb(cx, intent);
        close_dialog::<_, ()>(cx, None);
    }
}

impl State for SheetState {
    type Widget = FeedbackSheet;
    type Msg = Msg;

    fn init_state(&mut self, w: &FeedbackSheet, _cx: &mut Cx<'_, Self>) {
        self.text.reset(w.text);
    }

    fn dispose(&mut self) {
        self.options.dispose();
        self.text.dispose();
        self.node.dispose();
        self.scroll.dispose();
    }

    fn update(&mut self, msg: Msg, w: &FeedbackSheet, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Close => {
                close_dialog::<_, ()>(cx, None);
                Rebuild::No
            }
            Msg::Move(delta) => {
                if self.step == Step::Category {
                    self.options.step(delta, steps::CATEGORY_COUNT);
                }
                Rebuild::No
            }
            Msg::AcceptCategory => {
                if let (Step::Category, Some(category)) =
                    (self.step, steps::category(self.options.cursor()))
                {
                    self.step = Step::Consent(category);
                    return Rebuild::Yes;
                }
                Rebuild::No
            }
            Msg::Category(index) => {
                if let (Step::Category, Some(category)) = (self.step, steps::category(index)) {
                    self.step = Step::Consent(category);
                }
                Rebuild::Yes
            }
            Msg::Consent(include_logs) => {
                if let Step::Consent(category) = self.step {
                    self.step = Step::Note {
                        category,
                        include_logs,
                    };
                }
                Rebuild::Yes
            }
            Msg::Submit(destination) => {
                self.submit(destination, w, cx);
                Rebuild::No
            }
            Msg::Scroll(pages) => {
                if let Ok(position) = self.scroll.try_position()
                    && position.has_extents()
                {
                    let step = position.viewport_dimension().max(1);
                    let next = (position.pixels() + i64::from(pages) * step)
                        .clamp(0, position.max_scroll_extent());
                    position.jump_to(next);
                }
                Rebuild::No
            }
        }
    }

    fn build(&self, _w: &FeedbackSheet, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (audience, can_save) = select::<FeatureStates, (Option<Audience>, bool), _>(cx, |f| {
            let state = &f.feedback;
            (
                state.can_upload().then_some(state.environment.audience),
                state.can_save(),
            )
        });
        match self.step {
            Step::Note {
                category,
                include_logs: _,
            } => note::build(
                NoteView {
                    category,
                    audience,
                    can_save,
                    text: self.text.clone(),
                    node: self.node.clone(),
                    scroll: self.scroll.clone(),
                    burst: self.burst.clone(),
                },
                cx,
            ),
            step => {
                let attachments = select::<ScreenStates, Attachments, _>(cx, |states| {
                    states.dialogs.attachments.clone()
                });
                steps::build(step, &self.options, &attachments, strings::of(cx), cx)
            }
        }
    }
}
