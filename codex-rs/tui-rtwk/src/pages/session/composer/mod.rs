//! The chat composer of SessionPage (S10): the prompt and the `TextArea` the
//! user writes in, with Codex's editing on top of rtwk's (paste placeholders
//! as atomic elements, the kill ring, prompt history at the draft's ends),
//! the slash/mention suggestions under it, and the key footer below. The text
//! lives in the thread's `TextEditingController` (`ThreadUi::composer`), the
//! placeholders and the kill ring next to it (`ThreadUi::draft`); the page
//! places the composer and runs what it submits. Oracle:
//! `bottom_pane/chat_composer.rs`, `bottom_pane/textarea.rs`.

use std::cell::Cell;
use std::rc::Rc;

use rtwk::binding::AppBinding;
use rtwk::editing::{EditingKeys, TextArea};
use rtwk::focus::{Actions, AnyIntent, FocusNode};
use rtwk::foundation::{Listenable, VoidCallback};
use rtwk::gestures::IgnorePointer;
use rtwk::layout::{
    BoxConstraints, Column, ConstrainedBox, CrossAxisAlignment, EdgeInsets, Expanded, Flexible,
    MainAxisSize, Padding, Row, SizedBox, UNBOUNDED,
};
use rtwk::provider::{Provider, read, select, watch};
use rtwk::style::{Attrs, Style};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, GlobalKey, Handler, State, StatefulWidget, impl_widget};
use rtwk_core::presenter::CursorShape;

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::app::{ConnectionState, SessionSlice};
use codex_tui_core::data::history::Lookup;
use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::BackendId;
use codex_tui_core::kit::paste_burst::PasteBurst;
use codex_tui_core::screens::composer;
use codex_tui_core::screens::composer::restricted::Restricted;
use codex_tui_core::screens::{Kind, ScreenIntent, ScreenStates, chat, popovers};
use codex_tui_core::threads::{Note, NoteKey, ThreadModel, Toggle};

use crate::app::debug::seeded::Seeded;
use crate::app::debug::{DebugEntry, DebugOpen, EntryOpen};
use crate::app::theme;
use crate::app::view::Hs;
use crate::l10n::strings as l10n;
use crate::pages::session::actions::prompt;
use crate::pages::session::banners::BannerGate;
use crate::pages::session::footer::{Aura, Flash, Prompt, Tone};
use crate::pages::session::popup;
use crate::pages::session::strings as chat_strings;
use crate::pages::session::transcript::mode_keys;
use crate::widgets::thread_ui::ThreadUi;

pub mod alone;
pub mod box_widget;
pub mod burst;
pub mod chord_guide;
pub mod chords;
pub mod draft_keys;
pub mod edges;
pub mod editing;
pub mod footer;
pub(super) mod images;
pub mod mentions;
pub mod plain;
pub mod queue;
pub mod search;
pub mod slash_options;
pub mod strings;
pub mod suggest;
pub mod vim;

use burst::BurstEnv;
use editing::{BeforeSearch, KeyData};

/// The slot of the composer in the debug menu.
pub const NAME: &str = "composer";
pub const ID: &str = "S10";
pub const KIND: Kind = Kind::Part;

/// What the debug menu lists for the composer: the bare text area (the
/// oracle's `textarea.rs` tests draw it so) and the composer with its footer
/// (the oracle's composer harness).
pub fn debug_entries() -> Vec<DebugEntry> {
    vec![
        DebugEntry {
            name: "textarea",
            description: "the composer's text area alone, with its editing keys",
            script: include_str!("fixtures/textarea.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                Composer::bare(ui).into()
            }),
        },
        DebugEntry {
            name: "plain",
            description: "the plain-text composer of question sheets, with its footer",
            script: include_str!("fixtures/plain.jsonl"),
            open: EntryOpen::Route(|_: &Seeded| plain::Embedded { ui: plain::ui() }.into()),
        },
        DebugEntry {
            name: "alone",
            description: "the composer with its key footer and nothing else",
            script: include_str!("fixtures/alone.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).into()
            }),
        },
        DebugEntry {
            name: "alone_remote",
            description: "the composer with its key footer and two remote images above the draft",
            script: include_str!("fixtures/alone.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                // the oracle's `set_remote_image_urls` of its remote-rows snapshots
                let urls = ["https://example.com/one.png", "https://example.com/two.png"]
                    .map(String::from)
                    .to_vec();
                ui.draft
                    .set_remote_images(&ui.composer, urls, |n| strings::EN.image(n));
                alone::Alone::new(ui).into()
            }),
        },
        DebugEntry {
            name: "alone_skills",
            description: "the composer with its key footer and the skill `rustdoc` to mention (`$`)",
            script: include_str!("fixtures/alone_skills.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).into()
            }),
        },
        DebugEntry {
            name: "alone_mention",
            description: "the composer with its key footer and the skill `skill` to mention (`$`)",
            script: include_str!("fixtures/alone_mention.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).into()
            }),
        },
        DebugEntry {
            name: "alone_agents",
            description: "the composer with its key footer, the agents page reachable (`← for agents`)",
            script: include_str!("fixtures/alone.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).agents().into()
            }),
        },
        DebugEntry {
            name: "alone_agents_status",
            description: "the composer with the agents hint and a status line `model · project` over it",
            script: include_str!("fixtures/alone_status.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui)
                    .agents()
                    .status_line("model · project")
                    .into()
            }),
        },
        DebugEntry {
            name: "alone_history",
            description: "the composer with its key footer and two prompts of history (Ctrl+R)",
            script: include_str!("fixtures/alone_history.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).into()
            }),
        },
        DebugEntry {
            name: "alone_history_separators",
            description: "the composer with its key footer and history holding pasted separators",
            script: include_str!("fixtures/alone_history_separators.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).into()
            }),
        },
        DebugEntry {
            name: "alone_plan",
            description: "the composer with its key footer in Plan mode",
            script: include_str!("fixtures/alone_plan.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).into()
            }),
        },
        DebugEntry {
            name: "alone_queue",
            description: "the composer with its key footer while a turn runs, 98% of the context left",
            script: include_str!("fixtures/alone_queue.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).into()
            }),
        },
        DebugEntry {
            name: "alone_plan_queue",
            description: "the composer with its key footer in Plan mode while a turn runs",
            script: include_str!("fixtures/alone_plan_queue.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).into()
            }),
        },
        DebugEntry {
            name: "alone_esc_hint",
            description: "the composer with its key footer, the Esc backtrack primed (`esc again to edit previous message`)",
            script: include_str!("fixtures/alone.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).esc_hint().enhanced_keys().into()
            }),
        },
        DebugEntry {
            name: "alone_quit",
            description: "the composer with its key footer under the quit hint `⌃c again to quit` for a second",
            script: include_str!("fixtures/alone.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).quit_hint().into()
            }),
        },
        DebugEntry {
            name: "alone_queue_submissions",
            description: "the composer with its key footer, the send key queueing (the overlay says `Queue message`)",
            script: include_str!("fixtures/alone.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui)
                    .queue_submissions()
                    .enhanced_keys()
                    .into()
            }),
        },
        DebugEntry {
            name: "alone_esc_after_overlay",
            description: "the composer with its key footer: the Esc hint is primed right after the shortcut overlay opens",
            script: include_str!("fixtures/alone.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui)
                    .esc_hint_after_overlay()
                    .enhanced_keys()
                    .into()
            }),
        },
        DebugEntry {
            name: "alone_shell_status",
            description: "the composer with a status line `gpt-5.4 high fast · ~/code/codex-1 · Context 0% used` over its hints",
            script: include_str!("fixtures/alone_status.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui)
                    .status_line("gpt-5.4 high fast · ~/code/codex-1 · Context 0% used")
                    .into()
            }),
        },
        DebugEntry {
            name: "alone_history_file",
            description: "the composer with its key footer and a history file of two rows that are not read yet",
            script: include_str!("fixtures/alone_history_file.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).into()
            }),
        },
        DebugEntry {
            name: "alone_flash",
            description: "the composer with its key footer: the hint override `K label` under a ten-second flash `FLASH`",
            script: include_str!("fixtures/alone.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui)
                    .hint_override(vec![("K".to_owned(), "label".to_owned())])
                    .flash(Flash {
                        text: "FLASH".to_owned(),
                        tone: Tone::Plain,
                        epoch: 1,
                        lasts: std::time::Duration::from_secs(10),
                    })
                    .into()
            }),
        },
        DebugEntry {
            name: "alone_running",
            description: "the composer with its key footer while a turn runs",
            script: include_str!("fixtures/alone_running.jsonl"),
            open: EntryOpen::Route(|seeded: &Seeded| {
                let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
                alone::Alone::new(ui).into()
            }),
        },
    ]
}

/// Opens the bare text area on a blank draft (debug menu), as a page.
pub fn open_empty() -> DebugOpen {
    DebugOpen::Route(|_| Composer::bare(Rc::new(ThreadUi::default())).into())
}

/// The composer of one thread: the prompt, the text area and its
/// suggestions. A plain `Text` submit is `on_submitted`'s, with the paste
/// placeholders expanded; a pick of the suggestions is `on_picked`'s.
#[derive(Clone)]
pub struct Composer {
    ui: Rc<ThreadUi>,
    node: Option<FocusNode>,
    on_changed: Option<Handler<Rc<str>>>,
    on_submitted: Option<Handler<Rc<str>>>,
    on_picked: Option<Handler<Rc<str>>>,
    /// Told the queue key (`composer.queue`) when it is not Tab.
    on_queue: Option<Handler<()>>,
    /// A turn runs: Tab on a command typed in full queues the line (`Suggest::set_queueing`).
    queueing: bool,
    /// The text area alone: no prompt, no placeholder, no suggestions.
    bare: bool,
    /// The plain-text composer (`ChatComposerConfig::plain_text`) of the
    /// answers inside question sheets: no popups, no shell mode, no images,
    /// no queue; see `plain`.
    plain: Option<plain::Look>,
    /// An over-long submit of a plain-text composer (the text is kept).
    on_too_long: Option<Handler<usize>>,
    /// Shell mode as the page built this widget: the page resets it when
    /// the composer clears, and the prompt follows.
    shell: bool,
    /// Why the page restricts the composer (a thread that cannot take a
    /// turn, a draft handed over to a cloud switch); a lost connection is
    /// the composer's own to see.
    restricted: Option<Restricted>,
    /// What the placeholder of the empty draft says instead of the usual (`set_parent_owned_thread`).
    placeholder: Option<Placeholder>,
    /// The preview remains mounted while its sibling query field owns input.
    history_field: bool,
    /// A docked peer keeps its draft visible without accepting input or opening suggestions.
    passive: bool,
    /// Input is off (`set_input_enabled(false, ..)`): the draft stays, takes no key, shows no
    /// caret and draws this placeholder in its place.
    off: Option<Placeholder>,
    /// Whether this composer sits inside a docked workspace (so editor-chord partitioning knows
    /// workspace leader prefixes).
    workspace: bool,
}

/// A placeholder the page chose among the composer's own words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholder {
    /// `Viewing sub-agent — direct input is disabled`.
    ParentOwned,
    /// `Ask a follow-up question`: the thread is a side conversation (`set_side_conversation_active`).
    Side,
    /// `Shutting down...`.
    ShuttingDown,
    /// `Input disabled.`
    Disabled,
    /// `Input disabled until setup completes.`
    SetupRunning,
}

impl Placeholder {
    /// The words of the placeholder.
    pub fn text(self, strings: &strings::Strings) -> &'static str {
        match self {
            Placeholder::ParentOwned => strings.parent_placeholder,
            Placeholder::Side => strings.side_placeholder,
            Placeholder::ShuttingDown => strings.shutting_down,
            Placeholder::Disabled => strings.input_disabled,
            Placeholder::SetupRunning => strings.setup_running,
        }
    }
}

impl PartialEq for Composer {
    fn eq(&self, other: &Composer) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.node == other.node
            && self.on_changed == other.on_changed
            && self.on_submitted == other.on_submitted
            && self.on_picked == other.on_picked
            && self.on_queue == other.on_queue
            && self.queueing == other.queueing
            && self.bare == other.bare
            && self.plain == other.plain
            && self.on_too_long == other.on_too_long
            && self.shell == other.shell
            && self.restricted == other.restricted
            && self.placeholder == other.placeholder
            && self.history_field == other.history_field
            && self.passive == other.passive
            && self.off == other.off
            && self.workspace == other.workspace
    }
}

impl Composer {
    /// The composer of `ui`'s draft, focused through `node`.
    pub fn new(ui: Rc<ThreadUi>, node: FocusNode) -> Composer {
        Composer {
            shell: ui.draft.shell(),
            ui,
            node: Some(node),
            on_changed: None,
            on_submitted: None,
            on_picked: None,
            on_queue: None,
            queueing: false,
            bare: false,
            plain: None,
            on_too_long: None,
            restricted: None,
            placeholder: None,
            history_field: false,
            passive: false,
            off: None,
            workspace: false,
        }
    }

    /// The text area alone (the oracle's bare `TextArea`).
    pub fn bare(ui: Rc<ThreadUi>) -> Composer {
        Composer {
            shell: ui.draft.shell(),
            ui,
            node: None,
            on_changed: None,
            on_submitted: None,
            on_picked: None,
            on_queue: None,
            queueing: false,
            bare: true,
            plain: None,
            on_too_long: None,
            restricted: None,
            placeholder: None,
            history_field: false,
            passive: false,
            off: None,
            workspace: false,
        }
    }

    /// Keeps the preview from taking mouse focus while the search field is shown.
    #[must_use]
    pub fn with_history_field(mut self, shown: bool) -> Self {
        self.history_field = shown;
        self
    }

    pub(super) fn passive(mut self, passive: bool) -> Self {
        self.passive = passive;
        self
    }

    /// Told each text the draft changes to.
    #[must_use]
    pub fn on_changed(mut self, h: Handler<Rc<str>>) -> Composer {
        self.on_changed = Some(h);
        self
    }

    /// The composer only edits, and Enter runs only the commands `mode` lets
    /// pass (`handle_restricted_key`).
    #[must_use]
    pub fn restricted(mut self, mode: Restricted) -> Composer {
        self.restricted = Some(mode);
        self
    }

    /// The empty draft says `placeholder` instead of the usual words.
    #[must_use]
    pub fn worded(mut self, placeholder: Placeholder) -> Composer {
        self.placeholder = Some(placeholder);
        self
    }

    /// Input is off: the draft is kept and hidden, no key reaches it and no caret shows; the
    /// words of `placeholder` stand in its place (`set_input_enabled(false, ..)`).
    #[must_use]
    pub fn disabled(mut self, placeholder: Placeholder) -> Composer {
        self.off = Some(placeholder);
        self
    }

    /// Told the text Enter submits, placeholders expanded.
    #[must_use]
    pub fn on_submitted(mut self, h: Handler<Rc<str>>) -> Composer {
        self.on_submitted = Some(h);
        self
    }

    /// Told the text of a suggestion picked.
    #[must_use]
    pub fn on_picked(mut self, h: Handler<Rc<str>>) -> Composer {
        self.on_picked = Some(h);
        self
    }

    /// Told a press of the queue key when it is not Tab (the page binds Tab
    /// itself; `composer.queue` may be any key).
    #[must_use]
    pub fn on_queue(mut self, h: Handler<()>) -> Composer {
        self.on_queue = Some(h);
        self
    }

    /// Whether a turn runs: Tab on a command typed in full queues the line instead of completing
    /// it (`slash_input.rs`: `if self.is_task_running { handle_submission(true) }`).
    #[must_use]
    pub fn queueing(mut self, running: bool) -> Composer {
        self.queueing = running;
        self
    }

    /// Whether this composer is mounted inside a docked workspace.
    #[must_use]
    pub fn workspace(mut self, workspace: bool) -> Composer {
        self.workspace = workspace;
        self
    }
}

/// The text the composer of `ui` would submit now: its draft with every
/// paste placeholder expanded and shell mode's `!` in front.
pub fn submission(ui: &ThreadUi) -> Rc<str> {
    Rc::from(ui.draft.expanded(&ui.composer))
}

/// The composer of `ui` emptied by Ctrl+C: the draft is kept whole for Up
/// and Ctrl+R (`clear_for_ctrl_c`), the file is not written.
pub fn clear_cancelled(ui: &ThreadUi) {
    ui.draft.cancelled(&ui.composer);
    ui.composer.clear();
}

/// The composer of `ui` emptied for a line that went out or a command that
/// took it (not for a submit the thread did not accept: that clears
/// nothing): the draft's history entry, walk and shell mode end with the
/// text (`record_local_submission`).
pub fn clear_sent(ui: &ThreadUi) {
    ui.draft.cleared(&ui.composer);
    // what went out is no edit to undo: the history starts afresh (`edit_history = default`)
    ui.composer.reset("");
}

impl StatefulWidget for Composer {
    type State = ComposerState;

    fn create_state(&self) -> ComposerState {
        ComposerState {
            listener: None,
            restricted: Cell::new(false),
            edited: Cell::new(None),
            inserted: Cell::new(None),
            query: Cell::new(false),
            field: GlobalKey::with_label("composer field"),
        }
    }
}

impl_widget!(stateful eq Composer);

/// The listener that keeps the elements in step with the text and the caret
/// out of them, and what the editing keys read.
pub struct ComposerState {
    listener: Option<(Rc<ThreadUi>, [VoidCallback; 4])>,
    /// Whether the last build saw a restricted composer: a change into it
    /// restricts the draft.
    restricted: Cell<bool>,
    /// The number of the text the external editor left that this composer took last (each is
    /// applied once).
    edited: Cell<Option<u64>>,
    /// The number of the last insert a sheet handed over that this composer took.
    inserted: Cell<Option<u64>>,
    /// Whether the `/` query was open at the last redraw: its row is the page's footer, which
    /// hears of the query opening, changing and closing.
    query: Cell<bool>,
    /// The field's key: it keeps its state as the transcript's modes mount their key layers
    /// around it.
    field: GlobalKey,
}

/// What the composer's own children tell it.
#[derive(Clone, Debug)]
pub enum ComposerMsg {
    Changed(Rc<str>),
    Submitted(Rc<str>),
    Pasted,
    /// A suggestion put in by Enter or a click: a command runs.
    Picked(Rc<str>),
    /// A suggestion completed as text by Tab.
    Completed(Rc<str>),
    /// The text or the caret changed: the popup asks for its rows again.
    Refresh,
    /// The popup's highlight moved: draw it again.
    Redraw,
    /// An editor chord completed via rtwk `Shortcuts`/`Actions`.
    EditorChord(editing::Edit),
    /// A key of the draft or of a transcript mode that is the page's to do: the intent goes to the
    /// `Actions` above the composer.
    Raise(AnyIntent),
    /// A global editing shortcut also handled by the history query field.
    BeforeSearch(BeforeSearch),
    /// A key changed the Vim mode: the page's footer names it.
    VimMode,
    /// A click on row `i` of the slash popup.
    Click(usize),
    /// Ctrl+C on a draft: it is cleared and kept in history.
    ClearForCtrlC,
    /// The history needs reads the store lacks: the app gets them from the
    /// file.
    Lookups(Vec<Lookup>),
    /// The store changed while the draft waits for a read: it takes what
    /// came in.
    Polled,
    /// The draft entered or left shell mode.
    Shell,
    /// The queue key (`composer.queue`) other than Tab.
    Queue,
    /// Reverse history search opened, took a key or ended: the preview and
    /// the footer's query are drawn again.
    Searched,
    /// The timer of the paste-burst detector: what it holds goes in if its
    /// time is up.
    BurstDue,
    /// Row `i` of the `@`/`$` popup was picked (Enter, Tab or a click).
    MentionPick(usize),
    /// The view was built while a mention popup is up: the app's data may
    /// have changed under it, it asks them again.
    SyncMentions,
    /// The view was built after the image this draft asked for came in:
    /// it is attached.
    ImageArrived,
    /// A remote image row was selected, deselected or removed.
    Remote,
    /// The composer became restricted: what a burst holds goes in, the
    /// history search ends, the popups close and the pastes are expanded.
    Restrict,
    /// The external editor left `text` for this composer (`apply_external_edit`).
    Edited {
        number: u64,
        text: String,
    },
    /// A sheet handed over `text` for the caret (`popovers::Intent::InsertText`).
    Inserted {
        number: u64,
        text: String,
    },
}

/// The reads the history needs from the file go to the app, which asks the
/// host (`popovers::Intent::Lookup`).
fn ask<S>(cx: &mut Cx<'_, S>, lookups: Vec<Lookup>) {
    if lookups.is_empty() {
        return;
    }
    let hs = read::<Hs, _>(cx);
    for lookup in lookups {
        cx.emit(
            &hs.screen,
            ScreenIntent::from(popovers::Intent::Lookup(lookup)),
        );
    }
}

fn apply_before_search<S>(cx: &mut Cx<'_, S>, action: BeforeSearch) -> rtwk::Rebuild {
    let hs = read::<Hs, _>(cx);
    match action {
        BeforeSearch::VimToggled(on) => {
            let thread = super::thread_address(&read::<ThreadModel, _>(cx));
            let note = Note::from(NoteKey::Toggled(Toggle::Vim, on));
            let intent = chat::Intent::Note { thread, note };
            cx.emit(&hs.screen, ScreenIntent::from(intent));
            rtwk::Rebuild::Yes
        }
        BeforeSearch::PasteImage(read) => {
            cx.emit(
                &hs.screen,
                ScreenIntent::from(popovers::Intent::PasteImage(read)),
            );
            rtwk::Rebuild::No
        }
    }
}

impl ComposerState {
    fn listen(&mut self, ui: &Rc<ThreadUi>, tell: Rc<dyn Fn(ComposerMsg)>) {
        self.unlisten();
        // a click on a row of the mention or slash popup picks as Enter does
        let chosen = tell.clone();
        ui.draft
            .mentions()
            .on_choose(Rc::new(move |at| chosen(ComposerMsg::MentionPick(at))));
        let slash_chosen = tell.clone();
        ui.draft
            .slash()
            .on_choose(Rc::new(move |at| slash_chosen(ComposerMsg::Click(at))));
        let (c, d) = (ui.composer.clone(), ui.draft.clone());
        let snap: VoidCallback = Rc::new(move || d.snap_caret(&c));
        ui.composer.listenable().add_listener(snap.clone());
        // the popup's rows follow the text and the caret
        let moved = tell.clone();
        let again = tell.clone();
        let refresh: VoidCallback = Rc::new(move || tell(ComposerMsg::Refresh));
        ui.composer.listenable().add_listener(refresh.clone());
        // Find opening or closing: the popup is painted or not, its rows kept
        let find: VoidCallback = Rc::new(move || moved(ComposerMsg::Redraw));
        ui.find.listenable().add_listener(find.clone());
        // the draft's own flags (shell mode, the remote image rows) redraw the field
        let draft: VoidCallback = Rc::new(move || again(ComposerMsg::Redraw));
        ui.draft.listenable().add_listener(draft.clone());
        self.listener = Some((ui.clone(), [snap, refresh, find, draft]));
    }

    fn unlisten(&mut self) {
        if let Some((ui, [snap, refresh, find, draft])) = self.listener.take() {
            ui.draft.listenable().remove_listener(&draft);
            ui.composer.listenable().remove_listener(&snap);
            ui.composer.listenable().remove_listener(&refresh);
            ui.find.listenable().remove_listener(&find);
        }
    }

    /// Asks the popup's sources for the rows of the text before the caret
    /// (none in shell mode, nor where `@` or `$` calls for the mention
    /// popup: `allow_command_popup`); whether they changed.
    fn refresh(
        &self,
        w: &Composer,
        popovers: &popovers::Model,
        slash: &popup::Slash,
        table: &chat_strings::Strings,
    ) -> bool {
        let (draft, c) = (&w.ui.draft, &w.ui.composer);
        let target = draft.slash();
        if w.bare
            || w.plain.is_some()
            || draft.shell()
            || draft.mentions_claim_caret(c, &popovers.sources())
        {
            return target.refresh(c, |_| Vec::new());
        }
        target.refresh(&w.ui.composer, |before| {
            popup::suggestions(slash, table, before)
        })
    }
}

/// The slice of the app's states a composer draws (`select`ed: it wakes when this changes, not
/// on every change of any screen).
#[derive(Clone, PartialEq)]
struct Drawn {
    popovers: Rc<popovers::Model>,
    slash: popup::Slash,
}

/// What the composer draws of the app's states, selected (it wakes when this changes).
fn drawn(cx: &mut Cx<'_, ComposerState>) -> Drawn {
    // the thread's model and provider are selected, so the rows follow them when they change
    let model =
        select::<ThreadModel, Option<String>, _>(cx, |t| t.screen_slots().chat.model.clone());
    let tui = read::<TuiSettings, _>(cx);
    let daybreak =
        select::<ThreadModel, popup::Thread, _>(cx, move |t| popup::Thread::of(t, &tui));
    select::<ScreenStates, Drawn, _>(cx, move |states| Drawn {
        popovers: Rc::new(states.popovers.clone()),
        slash: popup::slash(states, model.as_deref(), &daybreak),
    })
}

impl ComposerState {
    /// Why this composer is restricted now: the page's reason, or the lost
    /// connection of the thread's backend (`reconnect.offline`: reconnecting
    /// or given up). The bare text area is never.
    fn mode(&self, w: &Composer, cx: &mut Cx<'_, Self>) -> Option<Restricted> {
        if w.bare || w.plain.is_some() {
            return None;
        }
        if w.restricted == Some(Restricted::DraftHandoff) {
            return w.restricted;
        }
        let session = watch::<SessionSlice, _>(cx);
        let thread = read::<ThreadModel, _>(cx);
        let id = thread.id().as_str().to_owned();
        let backend =
            select::<ScreenStates, BackendId, _>(cx, move |states| states.agents.owner_of(&id));
        matches!(
            session.connections.get(&backend),
            Some(ConnectionState::Reconnecting | ConnectionState::Disconnected)
        )
        .then_some(Restricted::Disconnected)
        .or(w.restricted)
    }

    fn current_mode(&self, w: &Composer, cx: &mut Cx<'_, Self>) -> Option<Restricted> {
        if w.bare || w.plain.is_some() {
            return None;
        }
        if w.restricted == Some(Restricted::DraftHandoff) {
            return w.restricted;
        }
        let session = read::<SessionSlice, _>(cx);
        let thread = read::<ThreadModel, _>(cx);
        let states = read::<ScreenStates, _>(cx);
        let backend = states.agents.owner_of(thread.id().as_str());
        matches!(
            session.connections.get(&backend),
            Some(ConnectionState::Reconnecting | ConnectionState::Disconnected)
        )
        .then_some(Restricted::Disconnected)
        .or(w.restricted)
    }
}

/// What the paste-burst detector reads of the app: its clock, a timer that
/// comes back as `BurstDue`, and the large-paste placeholder's text.
fn burst_env(
    binding: &AppBinding,
    cx: &mut Cx<'_, ComposerState>,
    table: &'static strings::Strings,
) -> BurstEnv {
    let clock = binding.clock();
    let timer = binding.clone();
    let due = cx.map(|()| ComposerMsg::BurstDue);
    BurstEnv {
        now: Rc::new(move || clock.now()),
        arm: Rc::new(move || {
            timer.start_timer(burst::FLUSH_AFTER, due.clone());
        }),
        label: Rc::new(move |chars| table.pasted(chars)),
        image: Rc::new(move |n| table.image(n)),
    }
}

impl State for ComposerState {
    type Widget = Composer;
    type Msg = ComposerMsg;

    fn init_state(&mut self, w: &Composer, cx: &mut Cx<'_, Self>) {
        w.ui.draft.slash().set_queueing(w.queueing);
        let tell = cx.local_sender();
        self.listen(&w.ui, tell);
        if !w.bare && w.plain.is_none() && !w.ui.composer.text().is_empty() {
            cx.local_sender()(ComposerMsg::Refresh);
        }
    }

    /// The slash commands' availability or tiers changed under a command being typed (a popup
    /// they emptied opens again when they return): its rows again.
    fn did_change_dependencies(&mut self, w: &Composer, cx: &mut Cx<'_, Self>) {
        if !w.ui.composer.text().is_empty() {
            let table = chat_strings::of(cx);
            let Drawn { popovers, slash } = drawn(cx);
            self.refresh(w, &popovers, &slash, table);
        }
    }

    fn did_update_widget(&mut self, old: &Composer, w: &Composer, cx: &mut Cx<'_, Self>) {
        w.ui.draft.slash().set_queueing(w.queueing);
        if !Rc::ptr_eq(&old.ui, &w.ui) {
            let tell = cx.local_sender();
            self.listen(&w.ui, tell);
        }
    }

    fn deactivate(&mut self, _: &Composer, _: &mut Cx<'_, Self>) {
        self.unlisten();
    }

    fn activate(&mut self, w: &Composer, cx: &mut Cx<'_, Self>) {
        self.listen(&w.ui, cx.local_sender());
    }

    fn dispose(&mut self) {
        self.unlisten();
    }

    fn update(&mut self, msg: ComposerMsg, w: &Composer, cx: &mut Cx<'_, Self>) -> rtwk::Rebuild {
        // A controller can already have queued a repaint when its composer leaves the tree.
        if self.listener.is_none() {
            return rtwk::Rebuild::No;
        }
        match msg {
            ComposerMsg::Changed(text) => {
                // an image gone or yanked back: the rest are numbered again
                let table = strings::of(cx);
                w.ui.draft
                    .relabel_images(&w.ui.composer, |n| table.image(n));
                w.ui.draft.sync_confirmed(&w.ui.composer);
                if let Some(h) = &w.on_changed {
                    cx.emit(h, text);
                }
            }
            ComposerMsg::Pasted => {
                // an offline draft shows what Enter would run at once (the
                // app's Null key after a paste); the other modes expand it
                // on the next key
                if self.mode(w, cx).is_some_and(Restricted::expands_on_paste) {
                    w.ui.draft.expand_pastes(&w.ui.composer);
                }
                let table = strings::of(cx);
                w.ui.draft
                    .relabel_images(&w.ui.composer, |n| table.image(n));
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                // a paste at the start may have made it shell mode
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::Queue => {
                if let Some(h) = &w.on_queue {
                    cx.emit(h, ());
                }
            }
            ComposerMsg::Submitted(_) => {
                let text = submission(&w.ui);
                // a plain-text composer refuses an over-long message whole
                // and keeps the draft (`prepare_submission_text`)
                if let Some(h) = &w.on_too_long
                    && w.plain.is_some()
                    && let Some(chars) = composer::too_large(&text)
                {
                    cx.emit(h, chars);
                    return rtwk::Rebuild::No;
                }
                // the draft clears when the thread takes it (`clear_sent`)
                if let Some(h) = &w.on_submitted {
                    cx.emit(h, text);
                }
            }
            ComposerMsg::Shell => {
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::VimMode => {
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::ClearForCtrlC => {
                clear_cancelled(&w.ui);
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::Lookups(lookups) => {
                ask(cx, lookups);
                return rtwk::Rebuild::No;
            }
            ComposerMsg::Polled => {
                let states = read::<ScreenStates, _>(cx);
                let mut asks = Vec::new();
                let changed =
                    w.ui.draft
                        .history_poll(&w.ui.composer, &states.popovers.history, &mut asks);
                ask(cx, asks);
                if !changed {
                    return rtwk::Rebuild::No;
                }
                // the page's footer and the app hear of the new draft
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::BurstDue => {
                let Some(binding) = AppBinding::maybe_of(cx) else {
                    return rtwk::Rebuild::No;
                };
                let table = strings::of(cx);
                let tell = cx.local_sender();
                let env = burst_env(&binding, cx, table);
                let skill = w.ui.draft.take_skill_space();
                let now = binding.clock().now();
                if burst::on_timer(&w.ui.draft, &*tell, &env, &w.ui.composer, now, skill) {
                    return rtwk::Rebuild::Yes;
                }
                // a first char still held keeps its completion's space
                w.ui.draft.keep_skill_space(skill);
            }
            ComposerMsg::Picked(text) => {
                w.ui.draft.completed(&w.ui.composer, &text);
                if let Some(h) = &w.on_picked {
                    cx.emit(h, text);
                }
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::Completed(text) => {
                w.ui.draft.completed(&w.ui.composer, &text);
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::Refresh => {
                let states = read::<ScreenStates, _>(cx);
                let table = chat_strings::of(cx);
                mentions::sync(w, &states, cx);
                // a click or a key of the field ended the row's selection
                let deselected = w.ui.draft.remote_deselect_on_move(&w.ui.composer);
                let thread = read::<ThreadModel, _>(cx);
                let model = thread.screen_slots().chat.model.clone();
                let daybreak = popup::Thread::of(&thread, &read::<TuiSettings, _>(cx));
                let slash = popup::slash(&states, model.as_deref(), &daybreak);
                self.refresh(w, &states.popovers, &slash, table);
                return if deselected {
                    rtwk::Rebuild::Yes
                } else {
                    rtwk::Rebuild::No
                };
            }
            ComposerMsg::EditorChord(edit) => {
                let states = read::<ScreenStates, _>(cx);
                let thread = read::<ThreadModel, _>(cx).id().clone();
                let table = strings::of(cx);
                let restricted = self.current_mode(w, cx);
                let data = KeyData {
                    thread,
                    restricted,
                    draft: w.ui.draft.clone(),
                    history: states.popovers.history.clone(),
                    tell: cx.local_sender(),
                    burst: AppBinding::maybe_of(cx).map(|binding| burst_env(&binding, cx, table)),
                    keymap: crate::keymap::keymap(cx),
                    popovers: Rc::new(states.popovers.clone()),
                    sparkle: w.ui.sparkle.clone(),
                };
                let before = w.ui.composer.text();
                let shell_before = w.ui.draft.shell();
                editing::run_editor_chord(&data, &w.ui.composer, edit);
                let after = w.ui.composer.text();
                if after != before || w.ui.draft.shell() != shell_before {
                    w.ui.draft
                        .relabel_images(&w.ui.composer, |n| table.image(n));
                    w.ui.draft.sync_confirmed(&w.ui.composer);
                    w.ui.sparkle.replaced(&after);
                    if let Some(h) = &w.on_changed {
                        cx.emit(h, after);
                    }
                    return rtwk::Rebuild::Yes;
                }
            }
            ComposerMsg::Raise(intent) => {
                Actions::maybe_invoke(cx, &intent);
            }
            ComposerMsg::Redraw => {
                // a Vim `/` query may have opened: no mention popup meanwhile
                let states = read::<ScreenStates, _>(cx);
                mentions::sync(w, &states, cx);
                let open = w.ui.draft.with_vim(|v| v.searching().is_some());
                if (open || self.query.replace(open))
                    && let Some(h) = &w.on_changed
                {
                    cx.emit(h, w.ui.composer.text());
                }
                self.query.set(open);
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::Searched => {
                // history search owns the keys: no mention popup meanwhile
                let states = read::<ScreenStates, _>(cx);
                mentions::sync(w, &states, cx);
                // the page's footer is the query: it hears of every change
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::Click(at) => {
                // a click picks as Enter does
                if let Some(text) = w.ui.draft.slash().pick(&w.ui.composer, at) {
                    w.ui.draft.completed(&w.ui.composer, &text);
                    if let Some(h) = &w.on_picked {
                        cx.emit(h, text);
                    }
                }
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::MentionPick(at) => {
                let states = read::<ScreenStates, _>(cx);
                let table = strings::of(cx);
                if !mentions::pick(w, at, |n| table.image(n), &states, cx) {
                    return rtwk::Rebuild::No;
                }
                // the page's footer and the app hear of the new draft
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::SyncMentions => {
                // the popup draws itself again: the composer stays as it is
                let states = read::<ScreenStates, _>(cx);
                mentions::sync(w, &states, cx);
            }
            ComposerMsg::BeforeSearch(action) => return apply_before_search(cx, action),
            ComposerMsg::ImageArrived => {
                let states = read::<ScreenStates, _>(cx);
                let table = strings::of(cx);
                let thread = read::<ThreadModel, _>(cx).id().clone();
                let (draft, c) = (&w.ui.draft, &w.ui.composer);
                let Some(request) = draft.pending_image_read() else {
                    return rtwk::Rebuild::No;
                };
                let Some(result) = states
                    .popovers
                    .pasted
                    .result(&request.thread, request.number)
                else {
                    return rtwk::Rebuild::No;
                };
                let prefix = draft.complete_image_read();
                let hs = read::<Hs, _>(cx);
                cx.emit(
                    &hs.screen,
                    ScreenIntent::from(popovers::Intent::ClipboardReadFinished(request)),
                );
                draft.edit_stored(c, || match result {
                    Ok(path) => {
                        draft.vim_direct(c, || {
                            draft.attach_image(c, path.clone(), |n| table.image(n));
                            if let Some(prefix) = prefix {
                                draft.insert_text(c, &prefix);
                                if let Some(binding) = AppBinding::maybe_of(cx) {
                                    draft.burst(|b| b.extend_window(binding.clock().now()));
                                }
                            }
                        });
                    }
                    Err(error) => {
                        let intent = chat::Intent::Note {
                            thread: Some(thread),
                            note: Note::from(
                                codex_tui_core::commands::Notice::ClipboardReadFailed(
                                    error.clone(),
                                ),
                            ),
                        };
                        cx.emit(&hs.screen, ScreenIntent::from(intent));
                        if let Some(prefix) = prefix {
                            let tell = cx.local_sender();
                            if !editing::typed_char(draft, &*tell, c, '!', None) {
                                draft.insert_text(c, "!");
                            }
                            if let Some(rest) =
                                prefix.strip_prefix('!').filter(|rest| !rest.is_empty())
                            {
                                draft.insert_text(c, rest);
                            }
                        }
                    }
                });
                // the page's footer and the app hear of the new draft
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::Remote => return rtwk::Rebuild::Yes,
            ComposerMsg::Edited { number, text } => {
                let table = strings::of(cx);
                let searching = w.ui.draft.searching();
                w.ui.draft.edited(&w.ui.composer, &text, |n| table.image(n));
                if searching
                    && !w.ui.find.active()
                    && let Some(node) = &w.node
                    && node
                        .enclosing_scope()
                        .is_some_and(|scope| scope.node().has_focus())
                {
                    node.request_focus();
                }
                w.ui.sparkle.replaced(&text);
                w.ui.draft.slash().hide(w.ui.composer.text());
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                // the feature forgets the edit, so it is not applied twice
                let hs = read::<Hs, _>(cx);
                crate::features::taken(number, &hs, cx);
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::Inserted { number, text } => {
                w.ui.draft.insert_text(&w.ui.composer, &text);
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                // the model forgets it, and a `$` now opens the popup
                let hs = read::<Hs, _>(cx);
                cx.emit(
                    &hs.screen,
                    ScreenIntent::from(popovers::Intent::Inserted(number)),
                );
                let states = read::<ScreenStates, _>(cx);
                mentions::sync(w, &states, cx);
                return rtwk::Rebuild::Yes;
            }
            ComposerMsg::Restrict => {
                if let Some(binding) = AppBinding::maybe_of(cx) {
                    let table = strings::of(cx);
                    let tell = cx.local_sender();
                    let env = burst_env(&binding, cx, table);
                    burst::flush_held_with(&w.ui.draft, &*tell, &env, &w.ui.composer);
                }
                w.ui.draft.restrict(&w.ui.composer);
                w.ui.draft.slash().hide(w.ui.composer.text());
                if let Some(h) = &w.on_changed {
                    cx.emit(h, w.ui.composer.text());
                }
                return rtwk::Rebuild::Yes;
            }
        }
        rtwk::Rebuild::No
    }

    fn build(&self, w: &Composer, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = theme::Tokens::of(cx);
        // the page's keys (the draft's and the transcript modes') are this composer's when the
        // chat page above provides its banner gate; what the keys ask for
        // goes up as an intent
        let paged = !w.bare
            && w.plain.is_none()
            && w.node.is_some()
            && Provider::<BannerGate>::maybe_of(cx, false).is_some();
        if let Some(off) = w.off {
            // `render_ref`: the dim `›` and the placeholder, the draft not drawn, no caret
            let table = chat_strings::of(cx);
            let words = Text::new([table.prompt, off.text(strings::of(cx))].concat())
                .style(tokens.dim())
                .into();
            return words;
        }
        let c = w.ui.composer.clone();
        let mut area = TextArea::new()
            .controller(c.clone())
            .cursor_shape(CursorShape::TerminalDefault)
            .min_lines(1)
            .autofocus(
                !w.passive
                    && !super::side_pane::tabs_focused(cx)
                    && w.plain.as_ref().is_none_or(|look| look.autofocus),
            )
            // the oracle draws the selection REVERSED (`textarea.rs`)
            .selection_style(Style::new().attrs(Attrs::REVERSE))
            .on_changed(cx.map(ComposerMsg::Changed));
        if !w.bare {
            // the bare area breaks the line on Enter, as the oracle's does
            area = area.on_submitted(cx.map(ComposerMsg::Submitted));
        }
        if let Some(node) = &w.node {
            area = area.focus_node(node.clone());
        }
        // the slice of the app's states the composer draws: what the popups list and the host
        // answered (the file, the clipboard's image), the slash popup's commands
        let Drawn { popovers, .. } = drawn(cx);
        let table = strings::of(cx);
        if w.ui.draft.history_waiting() {
            // a read the history waits for may be in the store now
            cx.local_sender()(ComposerMsg::Polled);
        }
        if w.ui.draft.mentions().is_open() {
            // the mentions or the file matches may have changed under it
            cx.local_sender()(ComposerMsg::SyncMentions);
        }
        let thread = read::<ThreadModel, _>(cx).id().clone();
        if w.ui
            .draft
            .pending_image_read()
            .is_some_and(|read| popovers.pasted.result(&read.thread, read.number).is_some())
        {
            // the clipboard's image this draft asked for is in
            cx.local_sender()(ComposerMsg::ImageArrived);
        }
        if !w.bare
            && w.plain.is_none()
            && let Some((number, text)) = crate::features::handed(&thread, cx)
            && self.edited.replace(Some(number)) != Some(number)
        {
            cx.local_sender()(ComposerMsg::Edited { number, text });
        }
        if !w.bare
            && w.plain.is_none()
            && let Some((number, text)) = popovers.handed_text()
            && self.inserted.replace(Some(number)) != Some(number)
        {
            cx.local_sender()(ComposerMsg::Inserted { number, text });
        }
        let restricted = self.mode(w, cx);
        if self.restricted.replace(restricted.is_some()) != restricted.is_some()
            && restricted.is_some()
        {
            cx.local_sender()(ComposerMsg::Restrict);
        }
        let keymap = crate::keymap::keymap(cx);
        let data = KeyData {
            thread,
            restricted,
            draft: w.ui.draft.clone(),
            history: popovers.history.clone(),
            tell: cx.local_sender(),
            burst: AppBinding::maybe_of(cx).map(|binding| burst_env(&binding, cx, table)),
            keymap: keymap.clone(),
            popovers: popovers.clone(),
            sparkle: w.ui.sparkle.clone(),
        };
        let env = data.burst.clone();
        let searching = data.clone();
        // a plain-text composer's owner reads its keys first
        let owner = w.plain.as_ref().and_then(|look| look.keys.clone());
        let on_chord = cx.map(ComposerMsg::EditorChord);
        let chord_active = !w.passive && w.off.is_none();
        let (running, edit_queued) = if paged {
            let id = data.thread.clone();
            let (running, queued) = select::<ThreadModel, (bool, bool), _>(cx, |thread| {
                (
                    thread.task_running(),
                    !thread.queue().is_empty() || !thread.rejected_steers().is_empty(),
                )
            });
            let asking = select::<FeatureStates, bool, _>(cx, move |features| {
                !features.async_questions.of(&id).is_empty()
            });
            (running, queued || asking)
        } else {
            (false, false)
        };
        let tell_draft = cx.local_sender();
        let raise: Rc<dyn Fn(AnyIntent)> =
            Rc::new(move |intent| tell_draft(ComposerMsg::Raise(intent)));
        let wrap_keys = |cx: &mut Cx<'_, Self>, child: AnyWidget| -> AnyWidget {
            // Order of `EditingKeys` is nearest-first: `DraftKeys` sits innermost so draft keys
            // run before Codex editing and the field, then Codex editing, then timed editor chords.
            let child = if paged {
                mode_keys::install(
                    cx,
                    &w.ui,
                    &keymap,
                    w.workspace,
                    raise.clone(),
                    &self.field,
                    child,
                )
            } else {
                child
            };
            let inner = match &w.node {
                Some(node) if paged => draft_keys::install(
                    cx,
                    &w.ui,
                    node,
                    &keymap,
                    draft_keys::DraftKeysConfig {
                        running,
                        edit_queued,
                    },
                    raise.clone(),
                    child,
                ),
                _ => child,
            };
            let codex_keys: AnyWidget = EditingKeys::new(
                crate::keymap::press::yielding(move |c, key, kcx| {
                    owner.as_ref().is_some_and(|take| take(c, key, kcx))
                        || editing::take_key(&data, c, key, kcx)
                }),
                inner,
            )
            .controller(c.clone())
            .into();
            chords::editor_layer(
                &keymap,
                w.ui.draft.clone(),
                chord_active,
                w.workspace,
                on_chord,
                codex_keys,
            )
        };
        if w.bare {
            return wrap_keys(cx, area.into());
        }
        let tell = cx.local_sender();
        let (draft, pasted_into) = (w.ui.draft.clone(), c.clone());
        let sparkle = w.ui.sparkle.clone();
        let area = area.on_paste(move |text| {
            // a real paste first lets what a burst holds go in, and ends the
            // burst's window (`handle_paste`, `apply_paste`)
            if let Some(env) = &env {
                burst::flush_held_with(&draft, &*tell, env, &pasted_into);
            }
            draft.burst(PasteBurst::clear_after_explicit_paste);
            // a paste while history search is open goes into its query
            if draft.searching() {
                search::paste(&searching, &pasted_into, text);
                return true;
            }
            // a paste while the `/` query is typed goes into the query
            if vim::paste_into_query(&draft, text) {
                tell(ComposerMsg::Redraw);
                return true;
            }
            // the sparkle hears of the paste before the field takes it
            // (`note_sparkle_paste`)
            let current = pasted_into.text();
            sparkle.pasted(
                text,
                &current,
                pasted_into.selection().extent_offset,
                current.is_empty() && !draft.shell(),
            );
            draft.vim_begin_edit(&pasted_into);
            let mut took = draft.paste(
                &pasted_into,
                text,
                |chars| table.pasted(chars),
                |n| table.image(n),
            );
            // a plain paste is the field's own insert, after this returns;
            // Vim's step has to close with it, so the draft inserts it here
            if !took && draft.vim_enabled() {
                vim::insert_pasted(&draft, &pasted_into, text);
                took = true;
            }
            if took {
                vim::pasted(&draft, &pasted_into, text);
                tell(ComposerMsg::Pasted);
            }
            took
        });
        let strings = l10n::of(cx);
        let composer_words = table;
        let remote = w.ui.draft.remote_count();
        // The fullscreen pane's top and bottom insets are outside this column.
        let body_rows = images::owned_composer_rows(cx)
            .filter(|_| remote > 0)
            .map(|rows| rows.saturating_sub(2).max(1));
        // Reserve the separator and at least one editable row before showing attachments.
        let visible = body_rows.map_or(remote, |rows| {
            remote.min(rows.saturating_sub(2).max(0) as usize)
        });
        let field_lines = body_rows.map_or(6, |rows| {
            (rows - visible as i32 - i32::from(visible > 0)).clamp(1, 6) as usize
        });
        let mut area = area
            .placeholder_style(Style::new().attrs(Attrs::DIM))
            .max_lines(
                w.plain
                    .as_ref()
                    .and_then(|look| look.max_lines)
                    .unwrap_or(field_lines),
            );
        // shell mode shows its `!` and no placeholder
        if !w.ui.draft.shell() {
            area = area.placeholder(
                w.plain
                    .as_ref()
                    .and_then(|look| look.placeholder)
                    .or(w.placeholder.map(|held| held.text(composer_words)))
                    .unwrap_or(strings.chat.placeholder),
            );
        }
        let area: AnyWidget = IgnorePointer::new()
            .ignoring(w.history_field || w.passive)
            .child(area)
            .into();
        // the plain-text composer: the prompt and the field, nothing around
        if let Some(look) = &w.plain {
            let field = wrap_keys(cx, area);
            return plain::row(look, &tokens, chat_strings::of(cx).prompt, field);
        }
        let table = chat_strings::of(cx);
        let field = wrap_keys(cx, area);
        let mark = if w.ui.draft.shell() {
            prompt(
                strings::of(cx).shell_prompt,
                // `Span::from("!").light_red().bold()`; the footer's label is not bold
                tokens.shell().attrs(Attrs::BOLD),
            )
        } else {
            Prompt {
                label: table.prompt,
                style: tokens.bold(),
            }
            .into()
        };
        let draft_row = Row::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(mark)
            .child(Expanded::new(1, field));
        // the remote images stand above the draft, one blank row between
        let selected = w.ui.draft.remote_selected();
        let first = selected
            .unwrap_or_default()
            .saturating_sub(visible.saturating_sub(1));
        let labels = strings::of(cx);
        let start = Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .main_axis_size(MainAxisSize::Min);
        let rows = (first..first + visible).fold(start, |column, at| {
            let style = if selected == Some(at) {
                tokens.info().attrs(Attrs::REVERSE)
            } else {
                tokens.info()
            };
            column.child(Padding::new(
                EdgeInsets::only(PROMPT_COLS, 0, 0, 0),
                Text::line(labels.image(at + 1)).style(style),
            ))
        });
        let rows = if visible > 0 {
            rows.child(SizedBox::new(None, Some(1), None))
        } else {
            rows
        };
        let thumbnails = if w.history_field || w.ui.find.active() {
            SizedBox::shrink().into()
        } else {
            images::strip(&w.ui, read::<ThreadModel, _>(cx).id().clone())
        };
        let body = rows
            // Measure the draft first, then give any remaining rows to the thumbnails.
            .child(Flexible::new(1, thumbnails))
            .child(AnyWidget::from(draft_row).with_key(rtwk::Key::value("draft")));
        Aura {
            child: ConstrainedBox::new(
                BoxConstraints::new(0, UNBOUNDED, 0, body_rows.unwrap_or(UNBOUNDED)),
                body,
            )
            .into(),
        }
        .into()
    }
}

/// The columns the prompt takes before the draft's text
/// (`LIVE_PREFIX_COLS`): the remote image rows start there.
const PROMPT_COLS: i32 = 2;
