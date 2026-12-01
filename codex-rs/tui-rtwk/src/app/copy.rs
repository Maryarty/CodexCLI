//! What the reader copied out of the transcript and what came of it (oracle
//! `transcript_view/selection.rs` `copy_selected_text_with`, `composer_gap.rs`
//! `show_copy_feedback`): the UI asks the host's clipboard with `Intent::Effect` (the app's one
//! door for asks outside the thread RPCs), core keeps the host's answer under the request
//! number (`CodexApp::effect`), and what the gap above the composer says of it is drawn state,
//! kept here in the UI (ADR-013: `Done::Copy` is the fact, the line is the view's).
//!
//! The log is the UI's follower of core's answers: after each event it reads the newest answer,
//! and when that is one of its own copies it becomes the feedback ([`Shown`], given to the tree
//! by a `Provider`). The oracle's rule that a second copy refused as busy leaves the copy under
//! way showing is kept here (`show_copy_feedback`). What the reader's page does once a copy is
//! confirmed (let go of the selection that was copied, go back to the last row) is the
//! job's [`Completion`], carried by the feedback to the page that shows it.

use std::collections::BTreeMap;
use std::sync::Arc;

use codex_tui_core::app::effects::{
    Ask, CopyDestination, CopyFormat, CopyStatus, Done, PrimaryOwner,
};
use codex_tui_core::app::facts::TuiSettings;

/// The bit of the request numbers of the copies the transcript asks (the other bits are listed
/// in `core/src/app/effects.rs`: `1 << 58` is the features', `1 << 59` to `1 << 62` the screens').
pub const REQUEST_BIT: u64 = 1 << 57;

/// How many sent copies are remembered: the host answers them in order and the app keeps as
/// many answers.
const KEPT: usize = 32;

/// What the page does once the host confirmed the copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completion {
    /// The selected text that was copied: the selection is let go of if it is still that text.
    pub clear: Option<Arc<str>>,
    /// Back to the last row.
    pub follow: bool,
    /// The reading surface the copy was asked on (`TranscriptModes::epoch`): once the reader
    /// has moved on from it (a new press, a scroll, the page covered) the copy has no effect
    /// on the page, only its feedback shows.
    pub epoch: u64,
}

/// What the reader asks to be copied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyJob {
    pub text: String,
    pub format: CopyFormat,
    pub destination: CopyDestination,
    completion: Completion,
}

impl CopyJob {
    /// A copy of the selected `text`. An explicit copy (a key or the right button) lets the
    /// selection go after confirmation, as does the setting; `held`: there is a selection.
    pub fn selected(text: String, explicit: bool, settings: &TuiSettings, held: bool) -> CopyJob {
        let clear =
            (held && (explicit || settings.deselect_after_copy)).then(|| Arc::from(text.as_str()));
        CopyJob {
            completion: Completion {
                clear,
                ..Completion::default()
            },
            text,
            format: CopyFormat::PlainText,
            destination: CopyDestination::Clipboard,
        }
    }

    /// The selection also offered as balanced Markdown (the host puts its HTML on the clipboard).
    #[must_use]
    pub fn markdown(mut self, source: String) -> CopyJob {
        self.format = CopyFormat::MarkdownSelection(Arc::from(source.as_str()));
        self
    }

    /// The text is Markdown source (a whole response): the host puts its HTML on the clipboard.
    #[must_use]
    pub fn markdown_source(mut self) -> CopyJob {
        self.format = CopyFormat::Markdown;
        self
    }

    /// A completed mouse selection on X11 also publishes its exact plain text to PRIMARY.
    pub fn primary(
        text: String,
        settings: &TuiSettings,
        owner: PrimaryOwner,
        held: bool,
    ) -> CopyJob {
        if !settings.copy_on_select {
            return CopyJob {
                destination: CopyDestination::Primary(owner),
                ..Self::plain(text)
            };
        }
        CopyJob {
            destination: CopyDestination::ClipboardAndPrimary(Arc::from(text.as_str()), owner),
            ..Self::selected(text, false, settings, held)
        }
    }

    /// Text that is not a selection (a warning's details): copied as it is, nothing to let go.
    pub fn plain(text: String) -> CopyJob {
        CopyJob {
            text,
            format: CopyFormat::PlainText,
            destination: CopyDestination::Clipboard,
            completion: Completion::default(),
        }
    }

    /// Back to the last row once the copy is confirmed.
    #[must_use]
    pub fn following(mut self) -> CopyJob {
        self.completion.follow = true;
        self
    }

    /// Asked on the reading surface `epoch` names.
    #[must_use]
    pub fn at(mut self, epoch: u64) -> CopyJob {
        self.completion.epoch = epoch;
        self
    }

    /// The ask the host runs.
    pub fn ask(&self) -> Ask {
        Ask::Copy {
            text: self.text.clone(),
            format: self.format.clone(),
            destination: self.destination.clone(),
        }
    }
}

/// What the last copy came to, until the next answer: the gap above the composer words it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feedback {
    /// How many answers have been taken in: a view tells a new answer from the one it has
    /// shown (a pending copy that ends is a new answer, with its own five seconds).
    pub version: u64,
    /// The copy this is the answer of.
    pub request: u64,
    /// How the copy was delivered; the host's failure text is the view's to word, so only
    /// that it failed is kept (oracle `Result<CopyStatus, ()>`).
    pub result: Result<CopyStatus, ()>,
    /// How many characters the copy carried (the oracle counts what was copied, not what is
    /// selected).
    pub characters: usize,
    /// What the page does when the delivery is confirmed.
    pub completion: Completion,
}

/// What the view provides to the transcript and the composer gap: the feedback to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown(pub Option<Feedback>);

#[derive(Clone)]
struct Sent {
    characters: usize,
    completion: Completion,
}

/// The UI's record of the copies it asked and the feedback they came to.
#[derive(Default)]
pub struct CopyLog {
    asks: u64,
    sent: BTreeMap<u64, Sent>,
    /// The newest answer already taken in.
    seen: Option<(u64, Result<CopyStatus, String>)>,
    answers: u64,
    feedback: Option<Feedback>,
}

impl CopyLog {
    /// A copy is asked: the number it goes under and what the host is asked.
    pub fn ask(&mut self, job: &CopyJob) -> (u64, Ask) {
        self.asks += 1;
        let request = REQUEST_BIT | self.asks;
        if matches!(job.destination, CopyDestination::Primary(_)) {
            return (request, job.ask());
        }
        self.sent.insert(
            request,
            Sent {
                characters: job.ask().characters(),
                completion: job.completion.clone(),
            },
        );
        while self.sent.len() > KEPT {
            self.sent.pop_first();
        }
        (request, job.ask())
    }

    /// Takes in the newest answer of the app (`CodexApp::latest_effect`), once, if it is one of
    /// the copies asked.
    pub fn take_in(&mut self, latest: Option<(u64, &Done)>) {
        let Some((request, Done::Copy(result))) = latest else {
            return;
        };
        if request & REQUEST_BIT == 0 || self.seen.as_ref() == Some(&(request, result.clone())) {
            return;
        }
        self.seen = Some((request, result.clone()));
        let sent = if matches!(result, Ok(CopyStatus::Pending(_))) {
            self.sent.get(&request).cloned()
        } else {
            self.sent.remove(&request)
        };
        let Some(sent) = sent else {
            return;
        };
        let result = result.clone().map_err(|_| ());
        // A second copy while one is under way is refused by the host as busy; the feedback
        // of the one under way stays (oracle `show_copy_feedback`).
        if result == Ok(CopyStatus::Busy)
            && self
                .feedback
                .as_ref()
                .is_some_and(|shown| matches!(shown.result, Ok(CopyStatus::Pending(_))))
        {
            return;
        }
        self.answers += 1;
        self.feedback = Some(Feedback {
            version: self.answers,
            request,
            result,
            characters: sent.characters,
            completion: sent.completion,
        });
    }

    pub fn shown(&self) -> Shown {
        Shown(self.feedback.clone())
    }
}
