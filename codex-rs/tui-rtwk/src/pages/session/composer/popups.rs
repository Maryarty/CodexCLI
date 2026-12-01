//! The composer's popups: what the text before the caret asks for (`/` commands, `$` skills, `@`
//! mentions) and the keys of the popup while it is up. Flutter's `RawAutocomplete`, split the way
//! its parts are: two controllers that listen to the `text` controller and keep what is shown
//! (`ValueNotifier`s), the options views ABOVE the field ([`options`], composed in the page's
//! layout: the oracle's rows come out of the transcript, not a floating overlay), and
//! [`PopupKeys`], one `EditingKeys` layer whose keys are a table of keymap actions
//! ([`KEYS`]) meaning a [`PopupKey`], done by the controllers. It is an `EditingKeys`, not a
//! `Shortcuts` + `Actions`: ↑ ↓ ← → and Enter are keys the field eats (and `/` is text), and the
//! editor's keys above it would take Ctrl+P, Ctrl+N and Tab, all before any `Shortcuts` sees
//! them. rtwk's own `Autocomplete` is first in the same order for the same reason (modal while
//! its suggestions show); Tab and Esc alone could go up, and half a table on another door is
//! two mechanisms. `PickIntent` goes to the page via `KeyCx::invoke`.
//!
//! The domain is core's: `kit::mentions::session::MentionSession` (which popup, its rows, what a
//! pick puts in the draft, what a dismissed token stays hidden for) and `commands::CommandPopup`
//! (the commands and their filter). These controllers only feed them the text and the model's
//! data, and apply what they answer. What a pick does to the draft's atomic elements is the
//! draft's, behind [`MentionHost`].

pub mod options;

use std::ops::Range;
use std::rc::Rc;
use std::rc::Weak;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::StatelessWidget;
use rtwk::controls::SelectionController;
use rtwk::editing::EditingKeys;
use rtwk::editing::KeyCx;
use rtwk::editing::TextEditingController;
use rtwk::focus::KeyPress;
use rtwk::foundation::ChangeNotifier;
use rtwk::foundation::Listenable;
use rtwk::foundation::ValueNotifier;
use rtwk::foundation::VoidCallback;
use rtwk::impl_widget;
use rtwk::provider::Provider;
use rtwk::scroll::ListController;
use rtwk::widgets::SizedBox;

use codex_tui_core::commands::CommandFlags;
use codex_tui_core::commands::CommandItem;
use codex_tui_core::commands::CommandPopup;
use codex_tui_core::commands::CommandPopupFlags;
use codex_tui_core::commands::PopupRow;
use codex_tui_core::commands::ServiceTierCommand;
use codex_tui_core::commands::args::ArgumentTarget;
use codex_tui_core::commands::args::CompletionPolicy;
use codex_tui_core::commands::args::choices as arg_choices;
use codex_tui_core::commands::has_slash_command_prefix;
use codex_tui_core::data::files::FileMatches;
use codex_tui_core::data::files::FileSearchAsk;
use codex_tui_core::data::mention::Mention;
use codex_tui_core::data::task::TaskMention;
use codex_tui_core::data::usage::MentionUsage;
use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::COMPOSER_SUBMIT;
use codex_tui_core::keymap::fixed::DISMISS;
use codex_tui_core::keymap::fixed::POPUP_ACCEPT;
use codex_tui_core::keymap::fixed::POPUP_COMPLETE;
use codex_tui_core::keymap::fixed::POPUP_NEXT;
use codex_tui_core::keymap::fixed::POPUP_PREVIOUS;
use codex_tui_core::keymap::fixed::POPUP_TAB_NEXT;
use codex_tui_core::keymap::fixed::POPUP_TAB_PREVIOUS;
use codex_tui_core::keymap::fixed::SLASH_COMPLETE;
use codex_tui_core::kit::mentions::session::Active;
use codex_tui_core::kit::mentions::session::ComposerBinding;
use codex_tui_core::kit::mentions::session::MentionPick;
use codex_tui_core::kit::mentions::session::MentionSession;
use codex_tui_core::kit::mentions::session::PickAction;
use codex_tui_core::kit::mentions::session::Separator;
use codex_tui_core::kit::mentions::session::Sources;
use codex_tui_core::kit::mentions::session::completion_separator;
use codex_tui_core::kit::mentions::session::starts_after_element;
use codex_tui_core::kit::mentions::target::Doc;
use codex_tui_core::screens::composer::restricted::Restricted;

use crate::keymap::pressed;
use crate::keymap::pressed_fixed;
use crate::keymap::unmodified;
use crate::pages::session::intents::PickIntent;

// ---- the highlight ---------------------------------------------------------------------

/// The highlighted row of an open popup and the window over its rows: rtwk's two controllers,
/// which the options view reads (`ListenableBuilder` per row) and the keys move.
#[derive(Clone, Default)]
pub struct Highlight {
    pub cursor: SelectionController<usize>,
    pub list: ListController,
}

impl Highlight {
    pub fn at(&self) -> Option<usize> {
        self.cursor.cursor()
    }

    /// The highlight on `row` (none: no row), its row in view.
    pub fn put(&self, row: Option<usize>) {
        self.cursor.set_cursor(row);
        match row {
            Some(row) => self.list.ensure_index_visible(row),
            None => self.list.jump_to_index(0),
        }
    }

    /// Resets the scroll window to the top and puts the highlight on `row` (`state.reset()`).
    pub fn reset(&self, row: Option<usize>) {
        self.cursor.set_cursor(row);
        self.list.jump_to_index(0);
        if let Some(row) = row {
            self.list.ensure_index_visible(row);
        }
    }

    /// The row one on from `at` of `rows`, wrapping at the ends (`move_up`, `move_down`).
    fn after(at: Option<usize>, rows: usize, down: bool) -> Option<usize> {
        let at = at.filter(|at| *at < rows);
        (rows > 0).then(|| match (at, down) {
            (None, true) => 0,
            (None, false) | (Some(0), false) => rows - 1,
            (Some(at), true) => (at + 1) % rows,
            (Some(at), false) => at - 1,
        })
    }

    pub fn step(&self, rows: usize, down: bool) {
        if let Some(at) = Self::after(self.at(), rows, down) {
            self.put(Some(at));
        }
    }
}

/// A controller that listens to `text` for as long as it lives (the closure holds it weakly: the
/// controller holds the text controller, so a strong hold would be a cycle).
fn on_text<T: 'static>(text: &TextEditingController, owner: &Rc<T>, sync: fn(&T)) {
    let weak: Weak<T> = Rc::downgrade(owner);
    text.listenable().add_listener(Rc::new(move || {
        if let Some(owner) = weak.upgrade() {
            sync(&owner);
        }
    }));
}

// ---- `/` commands ----------------------------------------------------------------------

/// What the page tells the slash popup of the session: the commands that exist now.
#[derive(Clone, Debug, Default)]
pub struct SlashSetup {
    pub flags: CommandPopupFlags,
    pub tiers: Vec<ServiceTierCommand>,
}

/// The popup that is up: the command list, or the finite first-argument choices.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Commands { token: String, rows: Vec<PopupRow> },
    Arguments(ArgumentTarget),
}

/// What an Enter or a Tab on the popup asks of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slash {
    /// The line to run (`/status`, or the whole draft when the command takes its arguments).
    Run(Rc<str>),
    /// The key is done (a completion, or a row that cannot be taken).
    Taken,
    /// The popup has nothing to do with the key: the layers below get it.
    Pass,
}

/// The `/` popup of one composer: listens to `text`, keeps [`Shown`] and the highlight.
#[derive(Clone)]
pub struct SlashController(Rc<SlashInner>);

struct SlashInner {
    text: TextEditingController,
    mentions: MentionController,
    setup: ValueNotifier<SlashSetup>,
    /// The popup is allowed (not in a shell line, a search or Vim's Normal mode).
    on: ValueNotifier<bool>,
    /// Whether the thread is parent-owned (`blocks_direct_input`).
    parent_owned: ValueNotifier<bool>,
    /// The restricted composer mode, when active (`RestrictedInputMode`).
    restricted: ValueNotifier<Option<Restricted>>,
    shown: Rc<ValueNotifier<Option<Shown>>>,
    /// Esc closed the command popup for this command token.
    dismissed: ValueNotifier<Option<String>>,
    /// Esc or Tab closed the argument popup for this argument identity.
    dismissed_arg: ValueNotifier<Option<String>>,
    highlight: Highlight,
}

impl SlashController {
    pub fn new(text: TextEditingController, mentions: MentionController) -> SlashController {
        let inner = Rc::new(SlashInner {
            text: text.clone(),
            mentions,
            setup: ValueNotifier::new(SlashSetup::default()),
            on: ValueNotifier::new(true),
            parent_owned: ValueNotifier::new(false),
            restricted: ValueNotifier::new(None),
            shown: Rc::new(ValueNotifier::new(None)),
            dismissed: ValueNotifier::new(None),
            dismissed_arg: ValueNotifier::new(None),
            highlight: Highlight::default(),
        });
        on_text(&text, &inner, SlashInner::sync);
        SlashController(inner)
    }

    pub fn configure(&self, setup: SlashSetup) {
        self.0.setup.update(|held| *held = setup);
        self.0.sync();
    }

    pub fn set_on(&self, on: bool) {
        self.0.on.set_value(on);
        self.0.sync();
    }

    pub fn set_parent_owned(&self, parent_owned: bool) {
        if self.0.parent_owned.value() != parent_owned {
            self.0.parent_owned.set_value(parent_owned);
            self.0.sync();
        }
    }

    pub fn set_restricted(&self, restricted: Option<Restricted>) {
        let changed = self.0.restricted.value() != restricted;
        self.0.restricted.set_value(restricted);
        if changed || self.is_argument() {
            self.0.sync();
        }
    }

    /// What is shown, for the options view and the layer that mounts the keys.
    pub fn shown(&self) -> &Rc<ValueNotifier<Option<Shown>>> {
        &self.0.shown
    }

    pub fn highlight(&self) -> &Highlight {
        &self.0.highlight
    }

    pub fn is_open(&self) -> bool {
        self.0.shown.with(Option::is_some)
    }

    pub fn is_command(&self) -> bool {
        self.0
            .shown
            .with(|s| matches!(s, Some(Shown::Commands { .. })))
    }

    pub fn is_argument(&self) -> bool {
        self.0
            .shown
            .with(|s| matches!(s, Some(Shown::Arguments(_))))
    }

    /// The row the highlight is on, when it can be taken (a side conversation lists commands it
    /// cannot run).
    pub fn selected(&self) -> Option<CommandItem> {
        self.row(self.0.highlight.at()?)
    }

    fn row(&self, at: usize) -> Option<CommandItem> {
        self.0.shown.with(|shown| {
            let Some(Shown::Commands { rows, .. }) = shown.as_ref() else {
                return None;
            };
            let row = rows.get(at)?;
            (!row.unavailable).then(|| row.item.clone())
        })
    }

    /// One row on, over the rows that cannot be taken (the oracle's `move_up`/`move_down` look
    /// for a row that `selected_item` answers); none to take: the highlight stays.
    pub fn step(&self, down: bool) {
        let hl = &self.0.highlight;
        let next = self.0.shown.with(|shown| match shown.as_ref()? {
            Shown::Commands { rows, .. } => {
                let mut at = hl.at();
                for _ in 0..rows.len() {
                    at = Highlight::after(at, rows.len(), down);
                    if rows.get(at?).is_some_and(|row| !row.unavailable) {
                        return at;
                    }
                }
                None
            }
            Shown::Arguments(target) => Highlight::after(hl.at(), target.matches.len(), down),
        });
        if next.is_some() {
            hl.put(next);
        }
    }

    /// Esc: the popup closes for this token, the draft stays.
    pub fn dismiss(&self) {
        let arg_identity = self.0.shown.with(|shown| match shown.as_ref() {
            Some(Shown::Arguments(target)) => Some(target.identity.clone()),
            _ => None,
        });
        if let Some(identity) = arg_identity {
            self.0.dismissed_arg.set_value(Some(identity));
            self.0.close();
            return;
        }
        let token = self.0.token();
        self.0.dismissed.set_value(token);
        self.0.sync();
    }

    /// Records the current command token as dismissed (Vim Insert Esc after closing an argument
    /// popup so the command popup does not reopen on the same line).
    pub fn dismiss_command_token(&self) {
        let token = self.0.token();
        self.0.dismissed.set_value(token);
    }

    /// Closes the popup without recording a dismissed token.
    pub fn close(&self) {
        self.0.close();
    }

    /// Tab (or tap on row `at`) on the argument popup: revalidates the live token, policy, and
    /// restricted mode before replacing the argument range while preserving any trailing text.
    pub fn accept_argument(&self, at: Option<usize>) -> bool {
        let picked = self.0.shown.with(|shown| {
            let Some(Shown::Arguments(target)) = shown.as_ref() else {
                return None;
            };
            let idx = at.or(self.0.highlight.at())?;
            let value = *target.matches.get(idx)?;
            Some((target.clone(), value))
        });
        if let Some((shown_target, value)) = picked
            && self.0.arg_target().is_some_and(|live| {
                live.range == shown_target.range
                    && live.identity == shown_target.identity
                    && live.prefix == shown_target.prefix
                    && live.choices.contains(&value)
            })
        {
            let text = self.0.text.text();
            let line = text.split('\n').next().unwrap_or("");
            let next_identity = format!("{}{value}", &line[..shown_target.range.start]);
            self.0.dismissed_arg.set_value(Some(next_identity));
            self.0
                .text
                .replace(shown_target.range.start, shown_target.range.end, value);
            self.0
                .text
                .move_caret(shown_target.range.start + value.len(), false);
            let dismissed = self.0.arg_target().map(|t| t.identity);
            self.0.dismissed_arg.set_value(dismissed);
        }
        self.0.close();
        true
    }

    /// Enter (or a tap on row `at`): the command runs; one that takes arguments keeps what was
    /// typed after it.
    pub fn accept(&self, at: Option<usize>) -> Slash {
        let Some(item) = at.or(self.0.highlight.at()).and_then(|at| self.row(at)) else {
            return Slash::Pass;
        };
        if self.0.complete_keeping_tail(&item) {
            return Slash::Run(Rc::from(&*self.0.text.text()));
        }
        Slash::Run(Rc::from(format!("/{}", item.command())))
    }

    /// Tab: the command as text, nothing runs (`/skills` runs: its picker is the completion).
    pub fn complete(&self) -> Slash {
        let Some(item) = self.selected() else {
            return Slash::Pass;
        };
        if matches!(&item, CommandItem::Builtin(cmd) if *cmd == codex_tui_core::commands::SlashCommand::Skills)
        {
            return Slash::Run(Rc::from("/skills"));
        }
        self.complete_as_text(&item, true)
    }

    /// `/`: the highlighted command is accepted as text.
    pub fn slash(&self) -> Slash {
        match self.selected() {
            Some(item) => self.complete_as_text(&item, false),
            None => Slash::Pass,
        }
    }

    fn complete_as_text(&self, item: &CommandItem, tab: bool) -> Slash {
        if self.0.complete_keeping_tail(item) {
            return Slash::Taken;
        }
        let text = self.0.text.text();
        let first = text.lines().next().unwrap_or("");
        let named = format!("/{}", item.command());
        let exact_with_arguments = first == named
            && matches!(item, CommandItem::Builtin(cmd) if !arg_choices(*cmd).is_empty());
        if exact_with_arguments || !first.trim_start().starts_with(&named) {
            let completed = format!("{named} ");
            self.0.text.set_text(&completed);
            self.0.text.move_caret(completed.len(), false);
            return Slash::Taken;
        }
        if tab { Slash::Pass } else { Slash::Taken }
    }
}

impl SlashInner {
    /// The `/name` of the draft's first line (the popup's filter and what Esc dismisses).
    fn token(&self) -> Option<String> {
        let text = self.text.text();
        let first = text.lines().next().unwrap_or("");
        name_under(first, 0).map(|(name, _)| format!("/{name}"))
    }

    fn arg_target(&self) -> Option<ArgumentTarget> {
        let text = self.text.text();
        let cursor = self.text.selection().extent_offset;
        let elements = self.mentions.elements();
        let setup = self.setup.value();
        let policy = CompletionPolicy {
            flags: setup.flags.into(),
            restricted: self.restricted.value(),
            parent_owned: self.parent_owned.value(),
        };
        ArgumentTarget::resolve(&text, cursor, &elements, policy)
    }

    fn sync(&self) {
        // an `@token` at the caret has the `@` popup (a path as the command's argument)
        let allowed = self.on.value() && !self.mentions.claims_caret();
        // first try the finite first-argument completion popup (`sync_slash_argument_popup`)
        let arg_target = allowed.then(|| self.arg_target()).flatten();
        if arg_target.as_ref().is_some_and(|t| {
            self.dismissed_arg.value().as_deref() == Some(t.identity.as_str())
        }) {
            self.close();
            return;
        }
        self.dismissed_arg.set_value(None);
        if let Some(target) = arg_target.filter(|t| !t.matches.is_empty()) {
            let before = self.shown.value();
            let same = matches!(
                &before,
                Some(Shown::Arguments(was))
                    if was.identity == target.identity
                        && was.prefix == target.prefix
                        && was.range == target.range
                        && was.choices == target.choices
            );
            let len = target.matches.len();
            self.shown.set_value(Some(Shown::Arguments(target)));
            if same {
                self.highlight
                    .put(self.highlight.at().filter(|at| *at < len).or(Some(0)));
            } else {
                self.highlight.reset(Some(0));
            }
            return;
        }

        let text = self.text.text();
        let cursor = self.text.selection().extent_offset;
        let first_end = text.find('\n').unwrap_or(text.len());
        let first = &text[..first_end];
        let token = name_under(first, 0).map(|(name, _)| format!("/{name}"));
        if token.is_some() && self.dismissed.value() == token {
            self.close();
            return;
        }
        self.dismissed.set_value(None);
        let setup = self.setup.value();
        let flags: CommandFlags = setup.flags.into();
        let open = allowed
            && cursor <= first_end
            && name_under(first, cursor).is_some_and(|(name, rest)| {
                if name.is_empty() {
                    rest.is_empty()
                } else {
                    has_slash_command_prefix(name, flags, &setup.tiers)
                }
            });
        let shown = open
            .then(|| {
                let (name, _) = name_under(first, cursor)?;
                let token = format!("/{name}");
                let mut popup = CommandPopup::new(setup.flags, setup.tiers);
                popup.on_composer_text_change(token.clone());
                Some(Shown::Commands {
                    token,
                    rows: popup.rows(),
                })
            })
            .flatten();
        let before = self.shown.value();
        self.shown.set_value(shown.clone());
        // a row that cannot be taken is never the highlight (the oracle draws it unselected)
        let first = shown.as_ref().and_then(|now| match now {
            Shown::Commands { rows, .. } => rows.iter().position(|row| !row.unavailable),
            Shown::Arguments(_) => Some(0),
        });
        match (&before, &shown) {
            (_, None) => self.highlight.put(None),
            // the same filter: the highlight stays; a new one: the first row, the window at the
            // top (`state.reset()`)
            (
                Some(Shown::Commands {
                    token: was_token, ..
                }),
                Some(Shown::Commands {
                    token: now_token,
                    rows,
                }),
            ) if was_token == now_token => self.highlight.put(
                self.highlight
                    .at()
                    .filter(|at| rows.get(*at).is_some_and(|row| !row.unavailable))
                    .or(first),
            ),
            (_, Some(_)) => self.highlight.reset(first),
        }
    }

    fn close(&self) {
        self.shown.set_value(None);
        self.highlight.put(None);
    }

    /// A command that takes arguments, picked while the draft already holds a tail after its
    /// name: the name is put in place and the tail stays as the arguments.
    fn complete_keeping_tail(&self, item: &CommandItem) -> bool {
        let CommandItem::Builtin(cmd) = item else {
            return false;
        };
        if !cmd.supports_inline_args() {
            return false;
        }
        let text = self.text.text();
        let first_end = text.find('\n').unwrap_or(text.len());
        let cursor = self.text.selection().extent_offset;
        if cursor > first_end || !text.starts_with('/') || !text.is_char_boundary(cursor) {
            return false;
        }
        let name_end = text[1..first_end]
            .find(char::is_whitespace)
            .map_or(first_end, |at| 1 + at);
        let typed = &text[1..name_end];
        let tail_is_empty = text[name_end..].trim().is_empty();
        if tail_is_empty && (cursor <= 1 || cursor >= name_end) {
            return false;
        }
        let end = if cursor <= 1 || (typed == cmd.command() && tail_is_empty) {
            name_end
        } else {
            cursor
        };
        let blank_follows = text[end..].chars().next().is_some_and(char::is_whitespace);
        let name = format!("/{}", cmd.command());
        let replacement = if blank_follows {
            name
        } else {
            format!("{name} ")
        };
        self.text.replace(0, end, &replacement);
        let len = self.text.text().len();
        self.text.move_caret(len, false);
        true
    }
}

/// The command name under the caret on the first line and what follows it up to the line's end:
/// the whole name for a caret at the `/`, the part before it else, none for a caret past it.
fn name_under(first: &str, cursor: usize) -> Option<(&str, &str)> {
    let rest = first.strip_prefix('/')?;
    let name_end = 1 + rest.find(char::is_whitespace).unwrap_or(rest.len());
    let at = if cursor <= 1 { name_end } else { cursor };
    (at <= name_end && first.is_char_boundary(at)).then(|| (&first[1..at], &first[at..]))
}

// ---- `$` and `@` mentions ----------------------------------------------------------------

/// What the mention popups are fed from, the model's data (owned: the page replaces it as the
/// catalog, the tasks, the usage or the file search answers).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MentionSources {
    pub mentions: Vec<Mention>,
    pub tasks: Vec<TaskMention>,
    pub usage: MentionUsage,
    pub file_matches: FileMatches,
}

impl MentionSources {
    fn borrowed(&self) -> Sources<'_> {
        Sources {
            mentions: &self.mentions,
            tasks: &self.tasks,
            usage: &self.usage,
            file_matches: &self.file_matches,
        }
    }
}

/// What a pick needs of the draft, which owns its atomic elements (`draft/mod.rs` implements it).
pub trait MentionHost {
    /// The ranges of the atomic elements, ordered by start.
    fn elements(&self) -> Vec<Range<usize>>;
    /// `range` becomes the element `text` (bound to `binding`), the caret after it; its range.
    fn insert_element(
        &self,
        range: Range<usize>,
        text: &str,
        binding: Option<ComposerBinding>,
    ) -> Range<usize>;
    /// `range` (an image's path) becomes the image attachment when the file reads as one; the
    /// caret is at `range.start`. `false`: nothing changed, the path goes in as text.
    fn attach_image(&self, range: Range<usize>, path: &str) -> bool;
    /// The pick is in: its usage is recorded, a picked task spends the task list, a space the
    /// completion added after a skill may give way to punctuation.
    fn picked(&self, pick: &MentionPick, space: Option<usize>);
    /// The popup wants the file search to run `ask`.
    fn ask(&self, ask: FileSearchAsk);
}

/// The `$` and `@` popups of one composer: core's session, fed with the text and the model's data.
#[derive(Clone)]
pub struct MentionController(Rc<MentionInner>);

/// Wraps a multi-step completion edit in one undoable transaction (Vim's undo history).
type Transact = Rc<dyn Fn(&mut dyn FnMut())>;

struct MentionInner {
    text: TextEditingController,
    host: Rc<dyn MentionHost>,
    transact: Option<Transact>,
    session: Rc<ValueNotifier<MentionSession>>,
    sources: ValueNotifier<MentionSources>,
    on: ValueNotifier<bool>,
    highlight: Highlight,
    /// Tells when a pick went into the draft.
    picked: ChangeNotifier,
}

impl MentionController {
    pub fn new(text: TextEditingController, host: Rc<dyn MentionHost>) -> MentionController {
        Self::make(text, host, None)
    }

    /// As [`new`](Self::new), wrapping each picked completion in `transact` so undo restores the
    /// draft before the completion whole.
    pub fn with_transaction(
        text: TextEditingController,
        host: Rc<dyn MentionHost>,
        transact: Transact,
    ) -> MentionController {
        Self::make(text, host, Some(transact))
    }

    fn make(
        text: TextEditingController,
        host: Rc<dyn MentionHost>,
        transact: Option<Transact>,
    ) -> MentionController {
        let inner = Rc::new(MentionInner {
            text: text.clone(),
            host,
            transact,
            session: Rc::new(ValueNotifier::new(MentionSession::default())),
            sources: ValueNotifier::new(MentionSources::default()),
            on: ValueNotifier::new(true),
            highlight: Highlight::default(),
            picked: ChangeNotifier::new(),
        });
        on_text(&text, &inner, MentionInner::sync);
        MentionController(inner)
    }

    /// The model's data changed: the open popup follows (a file search answered).
    pub fn set_sources(&self, sources: MentionSources) {
        self.0.sources.set_value(sources);
        self.0.sync();
    }

    /// `listener` is told when a pick went into the draft (what Replace overwrote before is not
    /// what Backspace could put back).
    pub fn on_pick(&self, listener: VoidCallback) {
        self.0.picked.add_listener(listener);
    }

    pub fn set_on(&self, on: bool) {
        self.0.on.set_value(on);
        self.0.sync();
    }

    /// The session, for the options view and the layer that mounts the keys.
    pub fn session(&self) -> &Rc<ValueNotifier<MentionSession>> {
        &self.0.session
    }

    pub fn highlight(&self) -> &Highlight {
        &self.0.highlight
    }

    pub fn is_open(&self) -> bool {
        self.0.session.with(MentionSession::is_open)
    }

    /// Whether `@` or `$` calls for a popup at the caret (the slash popup then stays down).
    pub fn claims_caret(&self) -> bool {
        self.0.with_doc(|doc, src| {
            self.0.on.value() && self.0.session.with(|s| s.claims_caret(doc, src))
        })
    }

    /// The byte ranges of atomic elements in the draft.
    pub fn elements(&self) -> Vec<Range<usize>> {
        self.0.host.elements()
    }

    pub fn rows(&self) -> usize {
        self.0.session.with(|s| match s.active() {
            Active::None => 0,
            Active::At(popup) => popup.rows().len(),
            Active::Dollar(popup) => popup.rows().len(),
        })
    }

    pub fn step(&self, down: bool) {
        self.0.highlight.step(self.rows(), down);
    }

    /// Left and Right switch the `@` popup's tab while the caret is on the token; `false`: they
    /// move the caret.
    pub fn switch_tab(&self, next: bool) -> bool {
        let can = self
            .0
            .with_doc(|doc, _| self.0.session.with(|s| s.can_switch_search_mode(doc)));
        if can {
            self.0.session.update(|s| {
                if next {
                    s.next_search_mode();
                } else {
                    s.previous_search_mode();
                }
            });
            self.0.rekeep(None);
        }
        can
    }

    pub fn set_search_mode(&self, mode: codex_tui_core::kit::mentions::search_mode::SearchMode) {
        self.0.session.update(|s| s.set_search_mode(mode));
        self.0.rekeep(None);
    }

    /// Esc: the popup closes and stays closed for this token.
    pub fn dismiss(&self) {
        self.0.with_doc(|doc, src| {
            self.0.session.update(|s| s.dismiss(doc, src));
        });
        self.0.highlight.put(None);
        self.0.stop_search();
    }

    /// Enter and Tab (or a tap on row `at`): the row goes into the draft. `false`: there was no
    /// row to take (the caret left the token, or none listed).
    pub fn accept(&self, at: Option<usize>) -> bool {
        let Some(row) = at.or(self.0.highlight.at()) else {
            self.0.close();
            return false;
        };
        let pick = self
            .0
            .with_doc(|doc, src| self.0.session.with(|s| s.pick(row, doc, src)));
        let Some(pick) = pick else {
            self.0.close();
            return false;
        };
        if let Some(transact) = &self.0.transact {
            let mut run = || self.0.apply(&pick);
            transact(&mut run);
        } else {
            self.0.apply(&pick);
        }
        true
    }
}

impl MentionInner {
    /// Runs `f` on the draft as core reads it and on the model's data.
    fn with_doc<R>(&self, f: impl FnOnce(&Doc, &Sources) -> R) -> R {
        let text = self.text.text();
        let elements = self.host.elements();
        let doc = Doc {
            text: &text,
            cursor: self.text.selection().extent_offset,
            elements: &elements,
        };
        self.sources.with(|sources| f(&doc, &sources.borrowed()))
    }

    fn sync(&self) {
        let selection = self.picked_row();
        let mut session = self.session.value();
        let asks = if self.on.value() {
            self.with_doc(|doc, src| session.sync(doc, src))
        } else {
            session.close()
        };
        self.session.set_value(session);
        self.rekeep(selection);
        for ask in asks {
            self.host.ask(ask);
        }
    }

    /// The row the highlight is on, by what it picks (the `@` rows change as the search answers).
    fn picked_row(&self) -> Option<codex_tui_core::data::mention::Selection> {
        let at = self.highlight.at()?;
        self.session.with(|s| {
            s.at_popup()
                .and_then(|popup| popup.rows().get(at))
                .map(|row| row.selection.clone())
        })
    }

    /// The highlight after the rows changed: on the same pick when it is still listed, else the
    /// first row; none for a closed popup.
    fn rekeep(&self, keep: Option<codex_tui_core::data::mention::Selection>) {
        let (rows, found) = self.session.with(|s| match s.active() {
            Active::None => (0, None),
            Active::Dollar(popup) => (popup.rows().len(), None),
            Active::At(popup) => (
                popup.rows().len(),
                keep.as_ref().and_then(|keep| popup.position_of(keep)),
            ),
        });
        let current = self.highlight.at().filter(|at| *at < rows);
        self.highlight.put(match (rows, found) {
            (0, _) => None,
            (_, Some(at)) => Some(at),
            (_, None) => current.or(Some(0)),
        });
    }

    fn close(&self) {
        let mut session = self.session.value();
        let asks = session.close();
        self.session.set_value(session);
        self.highlight.put(None);
        for ask in asks {
            self.host.ask(ask);
        }
    }

    fn stop_search(&self) {
        let mut session = self.session.value();
        for ask in session.close() {
            self.host.ask(ask);
        }
    }

    /// A pick into the draft: the token's range becomes the path or the element, a blank stands
    /// between it and a neighbouring element, and the caret rests after one separator.
    fn apply(&self, pick: &MentionPick) {
        let mut range = pick.range.clone();
        // a completion that starts right after an element is set apart by a blank
        let after_element = self.with_doc(|doc, _| starts_after_element(doc, &range));
        if after_element {
            self.text.replace(range.start, range.start, " ");
            range = range.start + 1..range.end + 1;
        }
        let inserted = match &pick.action {
            PickAction::Element { text, binding } => {
                self.host.insert_element(range, text, binding.clone())
            }
            PickAction::Image { path, .. } if self.host.attach_image(range.clone(), path) => {
                range.start..range.start
            }
            PickAction::Path(text) | PickAction::Image { text, .. } => {
                self.text.replace(range.start, range.end, text);
                range.start..range.start + text.len()
            }
        };
        let space = self.separate();
        let mut session = self.session.value();
        let text = self.text.text();
        let doc = Doc {
            text: &text,
            cursor: self.text.selection().extent_offset,
            elements: &self.host.elements(),
        };
        session.finish_pick(pick, inserted, &doc);
        self.session.set_value(session);
        self.highlight.put(None);
        self.host.picked(pick, space);
        self.picked.notify_listeners();
    }

    /// The caret after one horizontal separator after the completion; a blank goes in where none
    /// does (`advance_past_completion_separator`). The blank's offset, when one went in.
    fn separate(&self) -> Option<usize> {
        let text = self.text.text();
        let cursor = self.text.selection().extent_offset;
        match completion_separator(&text, cursor) {
            Separator::MoveCaretTo(to) => {
                self.text.move_caret(to, false);
                None
            }
            Separator::InsertSpaceAt(at) => {
                self.text.replace(at, at, " ");
                Some(at)
            }
        }
    }
}

// ---- the keys ----------------------------------------------------------------------------

/// What a key means to an open popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupKey {
    Previous,
    Next,
    TabPrevious,
    TabNext,
    /// Enter: the row is picked (a command runs, a mention goes in).
    Accept,
    /// Tab: the row as text.
    Complete,
    /// `/`: the highlighted command as text.
    SlashComplete,
    Dismiss,
}

/// The popup's keys as the keymap's fixed composer actions, one row each.
pub const KEYS: &[(ActionId, PopupKey)] = &[
    (POPUP_PREVIOUS, PopupKey::Previous),
    (POPUP_NEXT, PopupKey::Next),
    (POPUP_TAB_PREVIOUS, PopupKey::TabPrevious),
    (POPUP_TAB_NEXT, PopupKey::TabNext),
    (POPUP_ACCEPT, PopupKey::Accept),
    (POPUP_COMPLETE, PopupKey::Complete),
    (SLASH_COMPLETE, PopupKey::SlashComplete),
    (DISMISS, PopupKey::Dismiss),
];

/// What `key` means to a popup. Enter picks only unmodified (Shift+Enter is the field's newline).
pub fn key_of(key: &KeyPress) -> Option<PopupKey> {
    KEYS.iter()
        .find(|(id, meaning)| {
            pressed_fixed(*id, key) && (*meaning != PopupKey::Accept || unmodified(key))
        })
        .map(|(_, meaning)| *meaning)
}

/// The popup's keys for the field below, mounted only while a popup is open. Raises
/// `PickIntent` via [`KeyCx::invoke`] when a slash command is chosen to run.
#[derive(Clone)]
pub struct PopupKeys {
    pub text: TextEditingController,
    pub slash: SlashController,
    pub mentions: MentionController,
    /// A turn is running: Tab on a command typed in full is the queue's (the line is queued);
    /// idle it is done with nothing changed.
    pub running: bool,
}

impl PopupKeys {
    pub fn over(self, child: impl Into<AnyWidget>) -> AnyWidget {
        PopupKeyLayer {
            keys: self,
            child: child.into(),
        }
        .into()
    }

    fn take(&self, km: &Keymap, key: &KeyPress, cx: KeyCx<'_>) -> bool {
        if self.slash.is_argument() {
            // Configured submit bindings (e.g. a modified Down) route to submission instead of
            // moving the argument selection (`slash_argument.rs:223`).
            if pressed(km, COMPOSER_SUBMIT, key) {
                return false;
            }
            return match key_of(key) {
                Some(PopupKey::Previous) => {
                    self.slash.step(false);
                    true
                }
                Some(PopupKey::Next) => {
                    self.slash.step(true);
                    true
                }
                Some(PopupKey::Complete) => self.slash.accept_argument(None),
                Some(PopupKey::Dismiss) => {
                    self.slash.dismiss();
                    true
                }
                _ => false,
            };
        }
        let Some(meaning) = key_of(key) else {
            return false;
        };
        if self.slash.is_open() {
            self.slash_key(meaning, cx)
        } else if self.mentions.is_open() {
            self.mention_key(meaning)
        } else {
            false
        }
    }

    fn slash_key(&self, meaning: PopupKey, cx: KeyCx<'_>) -> bool {
        let done = match meaning {
            PopupKey::Previous => {
                self.slash.step(false);
                Slash::Taken
            }
            PopupKey::Next => {
                self.slash.step(true);
                Slash::Taken
            }
            PopupKey::Dismiss => {
                self.slash.dismiss();
                Slash::Taken
            }
            PopupKey::Accept => self.slash.accept(None),
            PopupKey::Complete => match self.slash.complete() {
                Slash::Pass if !self.running => Slash::Taken,
                done => done,
            },
            PopupKey::SlashComplete => self.slash.slash(),
            PopupKey::TabPrevious | PopupKey::TabNext => Slash::Pass,
        };
        match done {
            Slash::Run(line) => {
                cx.invoke(PickIntent(line));
                true
            }
            Slash::Taken => true,
            Slash::Pass => false,
        }
    }

    fn mention_key(&self, meaning: PopupKey) -> bool {
        match meaning {
            PopupKey::Previous => self.mentions.step(false),
            PopupKey::Next => self.mentions.step(true),
            PopupKey::TabPrevious => return self.mentions.switch_tab(false),
            PopupKey::TabNext => return self.mentions.switch_tab(true),
            PopupKey::Dismiss => self.mentions.dismiss(),
            // an empty `@` popup lets Enter submit; the `$` popup takes it either way
            PopupKey::Accept => {
                let at_popup = self.mentions.0.session.with(|s| s.at_popup().is_some());
                let picked = self.mentions.accept(None);
                return picked || !at_popup;
            }
            PopupKey::Complete => {
                self.mentions.accept(None);
            }
            PopupKey::SlashComplete => return false,
        }
        true
    }
}

/// A popup's place in the column above the composer while it is closed: nothing.
pub(crate) fn closed() -> AnyWidget {
    SizedBox::shrink().into()
}

#[derive(Clone)]
struct PopupKeyLayer {
    keys: PopupKeys,
    child: AnyWidget,
}

impl_widget!(stateless PopupKeyLayer);

impl StatelessWidget for PopupKeyLayer {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let km = Provider::<Keymap>::maybe_of(cx, true)
            .unwrap_or_else(|| Rc::new(Keymap::defaults()));
        let keys = self.keys.clone();
        let text = keys.text.clone();
        EditingKeys::new(
            move |_, key, kcx| keys.take(&km, key, kcx),
            self.child.clone(),
        )
        .controller(text)
        .into()
    }
}
