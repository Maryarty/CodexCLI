//! The composer's controllers, one per concern (mod.rs). Clones share them.

use std::ops::Range;
use std::rc::Rc;

use rtwk::GlobalKey;
use rtwk::editing::TextEditingController;
use rtwk::focus::FocusNode;
use rtwk::foundation::ValueNotifier;
use rtwk::scroll::ScrollController;
use rtwk::style::Style;

use codex_tui_core::kit::paste_burst::FlushResult;

use crate::l10n::Lang;

use super::draft::DraftController;
use super::history::HistoryController;
use super::images::RemoteImages;
use super::paste::ClipboardImage;
use super::paste::PasteBurst;
use super::popups::MentionController;
use super::popups::SlashController;
use super::vim::VimController;

/// Active byte-range highlights painted over each line of the draft.
pub type HighlightRanges = Vec<(Range<usize>, Style)>;

/// What a thread's composer holds across rebuilds and thread switches (kept in `ThreadUi`).
#[derive(Clone)]
pub struct ComposerControllers {
    pub text: TextEditingController,
    pub node: FocusNode,
    pub scroll: ScrollController,
    /// Active range highlights painted over the draft (byte ranges relative to each line).
    pub highlights: Rc<ValueNotifier<HighlightRanges>>,
    pub draft: DraftController,
    pub history: HistoryController,
    pub vim: VimController,
    pub slash: SlashController,
    pub mentions: MentionController,
    pub remote: RemoteImages,
    pub burst: PasteBurst,
    pub clipboard: ClipboardImage,
    /// The field's key: it keeps its state while the layers around it come and go (a layer that
    /// is mounted only while its controller says so would otherwise remount the field).
    pub field: GlobalKey,
}

/// Equal when it is the same set: the controllers are made together.
impl PartialEq for ComposerControllers {
    fn eq(&self, other: &ComposerControllers) -> bool {
        self.text == other.text && self.node == other.node && self.field == other.field
    }
}

impl ComposerControllers {
    /// The controllers of an empty draft, the placeholders worded in `lang`.
    pub fn new(lang: Lang) -> ComposerControllers {
        Self::make(lang, false)
    }

    /// The controllers of a plain-text draft (an answer inside a question sheet): no shell mode,
    /// no image paths. What it does not use (popups, history) exists and is never mounted.
    pub fn plain(lang: Lang) -> ComposerControllers {
        Self::make(lang, true)
    }

    fn make(lang: Lang, plain: bool) -> ComposerControllers {
        let text = TextEditingController::default();
        let node = FocusNode::new();
        let remote = RemoteImages::default();
        let draft = if plain {
            DraftController::plain(text.clone(), remote.clone(), lang)
        } else {
            DraftController::new(text.clone(), remote.clone(), lang)
        };
        let history = HistoryController::new(text.clone(), node.clone(), draft.clone());
        let vim = VimController::new(text.clone(), Rc::new(draft.clone()));
        let pick_vim = vim.clone();
        let mentions = MentionController::with_transaction(
            text.clone(),
            Rc::new(draft.clone()),
            Rc::new(move |edit| {
                if pick_vim.enabled() {
                    pick_vim.transaction(edit);
                } else {
                    edit();
                }
            }),
        );
        let replaced = vim.clone();
        mentions.on_pick(Rc::new(move || replaced.forget_recovery()));
        let slash = SlashController::new(text.clone(), mentions.clone());
        let burst = PasteBurst::default();
        let clipboard = ClipboardImage::default();
        // Flush buffered typing before a clipboard image paste so undo removes only the image
        // and preserves the typed characters (while leaving a lone leading `!` held for after
        // the image on an empty draft).
        {
            let (clip_ref, burst_ref, draft_ref, text_ref) = (
                clipboard.clone(),
                burst.clone(),
                draft.clone(),
                text.clone(),
            );
            clipboard.listenable().add_listener(Rc::new(move || {
                if clip_ref.pending().is_none() {
                    return;
                }
                let held_bang = text_ref.text().is_empty()
                    && !draft_ref.shell()
                    && matches!(burst_ref.held(), FlushResult::Typed('!'));
                if !held_bang {
                    burst_ref.flush(&draft_ref, &text_ref);
                }
            }));
        }
        // a read waits for the draft as it was: an accepted match is another; Vim Normal rests on
        // the last character of the accepted match
        let (read, accepted_vim) = (clipboard.clone(), vim.clone());
        history.on_accept(Rc::new(move || {
            read.finish();
            accepted_vim.rest_at_end();
        }));
        ComposerControllers {
            text,
            node,
            scroll: ScrollController::new(),
            highlights: Rc::new(ValueNotifier::new(Vec::new())),
            draft,
            history,
            vim,
            slash,
            mentions,
            remote,
            burst,
            clipboard,
            field: GlobalKey::with_label("composer field"),
        }
    }
}
