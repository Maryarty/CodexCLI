//! The rows the transcript's modes put above the composer: Find's query and status, browsing's
//! hint, the follow gap. Each a widget listening to its controller; spellings via `footer_fit`.

use std::cell::RefCell;
use std::rc::Rc;

use rtwk::editing::{EditingKeys, TextEditingController, TextField};
use rtwk::focus::{FocusScope, KeyPress};
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::layout::{Column, CrossAxisAlignment, Expanded, MainAxisSize, Row, SizedBox};
use rtwk::provider::{Provider, read, select};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{Text, TextOverflow, segmenter_of};
use rtwk::{AnyWidget, Cx, LayoutBuilder, StatelessWidget, impl_widget};

use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::actions::*;
use codex_tui_core::threads::{HistoryState, ThreadModel};

use super::activity::ActivityFooter;
use super::find::{FindController, Phase, Progress};
use super::history;
use super::modes::{Held, Mode, TranscriptModes};
use crate::app::theme::Tokens;
use crate::keymap::press::yielding;
use crate::keymap::{c0_ctrl_h, keymap, pressed};
use crate::oracle_strings::transcript as words;
use crate::pages::session::composer::chords::{ChordHost, EditorChords};
use crate::pages::session::reading::{At, ModeKeys};
use crate::pages::session::thread_ui::ThreadUi;
use crate::pages::session::transcript::strings::{self, Strings};

/// What the status row says: in full and compact, by where the search is.
fn status(
    keys: &Strings,
    phase: Phase,
    progress: Progress,
    typed: bool,
    shown: bool,
    history: HistoryState,
) -> (String, String) {
    let (previous, next) = (keys.find_key_older, keys.find_key_newer);
    let retry = words::SEARCH_FOOTER_RETRY.replace("{previous}", previous);
    let accept = words::SEARCH_FOOTER_ENTER_ACCEPT_OLDER_NEWER
        .replace("{previous}", previous)
        .replace("{next}", next);
    let reading = phase == Phase::Reading;
    let say = |full: &str, compact: &str| (full.to_owned(), compact.to_owned());
    match progress {
        Progress::Idle | Progress::Found if reading => say(
            words::SEARCH_FOOTER_CTRL_P_OLDER_CTRL_N_NEWER,
            words::SEARCH_FOOTER_CTRL_P_OLDER,
        ),
        Progress::Idle if typed => say(&accept, words::SEARCH_FOOTER_ENTER_ACCEPT),
        Progress::Idle => say(
            words::SEARCH_FOOTER_TYPE_TO_FIND,
            words::SEARCH_FOOTER_TYPE_TO_FIND,
        ),
        Progress::Awaiting if history == HistoryState::Failed => (
            words::SEARCH_FOOTER_HISTORY_UNAVAILABLE.replace("{retry_hint}", &retry),
            retry,
        ),
        Progress::Awaiting => say(
            words::SEARCH_FOOTER_SEARCHING_EARLIER_HISTORY,
            keys.find_loading,
        ),
        Progress::Found => say(&accept, words::SEARCH_FOOTER_ENTER_ACCEPT),
        Progress::Exhausted if reading && shown => say(
            words::SEARCH_FOOTER_NO_MORE_MATCHES_CTRL_P_OLDER,
            words::SEARCH_FOOTER_CTRL_P_OLDER,
        ),
        Progress::Exhausted if shown => (
            words::SEARCH_FOOTER_NO_MORE_MATCHES.replace("{next_hint}", &accept),
            words::SEARCH_FOOTER_ENTER_ACCEPT.to_owned(),
        ),
        Progress::Exhausted => say(
            words::SEARCH_FOOTER_NO_MATCHES,
            words::SEARCH_FOOTER_NO_MATCHES,
        ),
    }
}

/// The spellings of the status row, the fullest first; each fits or the next is tried.
fn spellings(phase: Phase, (full, compact): (String, String), limited: bool) -> Vec<String> {
    let limit = if limited {
        words::SEARCH_FOOTER_QUERY_LIMITED_TO_4_KIB
    } else {
        ""
    };
    if phase == Phase::Reading {
        return vec![
            words::SEARCH_FOOTER_FIND_ESC_LATEST.replace("{status}", &full),
            words::SEARCH_FOOTER_FIND_ESC_LATEST_2.replace("{compact}", &compact),
            words::SEARCH_FOOTER_ESC_LATEST.to_owned(),
        ];
    }
    vec![
        words::SEARCH_FOOTER_FULL_TRANSCRIPT_ESC_CANCEL
            .replace("{status}", &full)
            .replace("{limit}", limit),
        words::SEARCH_FOOTER_ESC_CANCEL
            .replace("{status}", &full)
            .replace("{limit}", limit),
        words::SEARCH_FOOTER_ESC_CANCEL_2.replace("{compact}", &compact),
        words::SEARCH_FOOTER_ESC.replace("{compact}", &compact),
        words::SEARCH_FOOTER_ESC_CANCEL_3.to_owned(),
    ]
}

/// What Find's status row can say as it is now, the fullest spelling first (the footer shows
/// the first that fits its width).
pub fn find_spellings(keys: &Strings, find: &FindController, history: HistoryState) -> Vec<String> {
    let query = find.query.text();
    let said = status(
        keys,
        find.phase.value(),
        find.progress.value(),
        !query.is_empty(),
        find.current.value().is_some(),
        history,
    );
    spellings(find.phase.value(), said, find.limited.value())
}

const FIND_EDITOR_ACTIONS: &[ActionId] = &[
    EDITOR_DELETE_BACKWARD,
    EDITOR_DELETE_FORWARD,
    EDITOR_DELETE_BACKWARD_WORD,
    EDITOR_DELETE_FORWARD_WORD,
    EDITOR_KILL_LINE_START,
    EDITOR_KILL_WHOLE_LINE,
    EDITOR_KILL_LINE_END,
    EDITOR_YANK,
    EDITOR_MOVE_LEFT,
    EDITOR_MOVE_RIGHT,
    EDITOR_MOVE_WORD_LEFT,
    EDITOR_MOVE_WORD_RIGHT,
    EDITOR_MOVE_LINE_START,
    EDITOR_MOVE_LINE_END,
];

struct FindChordHost {
    query: TextEditingController,
    kill_ring: RefCell<String>,
}

impl FindChordHost {
    fn apply(&self, action: ActionId) {
        let q = &self.query;
        let buf = q.buffer();
        let cursor = q.selection().extent_offset.min(buf.len());
        match action {
            EDITOR_MOVE_LEFT => q.move_caret(buf.character_start_before(cursor), false),
            EDITOR_MOVE_RIGHT => q.move_caret(buf.character_end_after(cursor), false),
            EDITOR_MOVE_WORD_LEFT => q.move_caret(buf.word_start_before(cursor, false), false),
            EDITOR_MOVE_WORD_RIGHT => q.move_caret(buf.word_end_after(cursor, false), false),
            EDITOR_MOVE_LINE_START => q.move_caret(0, false),
            EDITOR_MOVE_LINE_END => q.move_caret(buf.len(), false),
            EDITOR_DELETE_BACKWARD => q.delete_to(buf.character_start_before(cursor)),
            EDITOR_DELETE_FORWARD => q.delete_to(buf.character_end_after(cursor)),
            EDITOR_DELETE_BACKWARD_WORD => {
                let target = buf.word_start_before(cursor, false);
                if target < cursor {
                    let text = q.text().to_string();
                    *self.kill_ring.borrow_mut() = text[target..cursor].to_owned();
                    q.delete_to(target);
                }
            }
            EDITOR_DELETE_FORWARD_WORD => {
                let target = buf.word_end_after(cursor, false);
                if target > cursor {
                    let text = q.text().to_string();
                    *self.kill_ring.borrow_mut() = text[cursor..target].to_owned();
                    q.delete_to(target);
                }
            }
            EDITOR_KILL_LINE_START => {
                if cursor > 0 {
                    let text = q.text().to_string();
                    *self.kill_ring.borrow_mut() = text[..cursor].to_owned();
                    q.delete_to(0);
                }
            }
            EDITOR_KILL_WHOLE_LINE => {
                let text = q.text().to_string();
                if !text.is_empty() {
                    *self.kill_ring.borrow_mut() = text;
                    q.clear();
                }
            }
            EDITOR_KILL_LINE_END => {
                if cursor < buf.len() {
                    let text = q.text().to_string();
                    *self.kill_ring.borrow_mut() = text[cursor..].to_owned();
                    q.delete_to(buf.len());
                }
            }
            EDITOR_YANK => {
                let yanked = self.kill_ring.borrow().clone();
                if !yanked.is_empty() {
                    q.insert(&yanked);
                }
            }
            _ => {}
        }
    }
}

impl ChordHost for FindChordHost {
    fn run(&self, action: ActionId) {
        self.apply(action);
    }
}

/// Find's query `TextField`, with bounded paste, editor chords/actions, and optional Find keys over
/// `ui`, inside its own `FocusScope` so mounting takes focus from the composer beside it.
fn query_field<S: 'static>(
    cx: &mut Cx<'_, S>,
    find: &FindController,
    ui: &Option<Rc<ThreadUi>>,
) -> AnyWidget {
    let paste = find.clone();
    let field: AnyWidget = TextField::new()
        .controller(find.query.clone())
        .focus_node(find.field.clone())
        .style(Style::new())
        .focused_style(Style::new())
        .key_hints(false)
        .autofocus(true)
        .on_paste(move |text| {
            paste.paste(text);
            true
        })
        .into();
    let field: AnyWidget = match ui {
        Some(ui) => ModeKeys {
            ui: ui.clone(),
            at: At::Query,
            workspace: false,
            child: field,
        }
        .into(),
        None => field,
    };
    let host = Rc::new(FindChordHost {
        query: find.query.clone(),
        kill_ring: RefCell::new(String::new()),
    });
    let km = keymap(cx);
    let edit_host = host.clone();
    let field: AnyWidget = EditingKeys::new(
        yielding(move |_: &TextEditingController, key: &KeyPress, _| {
            let c0 = c0_ctrl_h(key);
            let Some(&action) = FIND_EDITOR_ACTIONS.iter().find(|&&id| {
                pressed(&km, id, key) || c0.as_ref().is_some_and(|c0| pressed(&km, id, c0))
            }) else {
                return false;
            };
            edit_host.apply(action);
            true
        }),
        field,
    )
    .controller(find.query.clone())
    .into();
    let field: AnyWidget = EditorChords {
        host,
        child: field,
    }
    .into();
    FocusScope::new(field).into()
}

/// Renders a Find footer status line with bold key labels and plain-dim prose/separators.
fn find_hint_spans(table: &Strings, line: &str, key: &Style, dim: &Style) -> Vec<Span> {
    let actions = ["accept", "older", "newer", "cancel", "latest", "retry"];
    let mut spans = Vec::new();
    for (index, hint) in line.split(table.hint_joiner).enumerate() {
        if index > 0 {
            spans.push(Span::styled(table.hint_joiner, dim.clone()));
        }
        let action = actions.iter().find(|action| {
            hint.len() > action.len() + 1
                && hint.ends_with(**action)
                && hint[..hint.len() - action.len()].ends_with(' ')
        });
        match action {
            Some(action) => {
                let split = hint.len() - action.len() - 1;
                spans.push(Span::styled(hint[..split].to_owned(), key.clone()));
                spans.push(Span::styled(hint[split..].to_owned(), dim.clone()));
            }
            None => spans.push(Span::styled(hint.to_owned(), dim.clone())),
        }
    }
    spans
}

fn find_hint_row(table: &'static Strings, lines: Vec<String>, key: Style, dim: Style) -> AnyWidget {
    let fitted = LayoutBuilder::new(move |cx, constraints| {
        let segmenter = segmenter_of(cx);
        let spans: Vec<Vec<Span>> = lines
            .iter()
            .map(|line| find_hint_spans(table, line, &key, &dim))
            .collect();
        let fits = |spans: &&Vec<Span>| {
            let cells: usize = spans.iter().map(|span| segmenter.width(&span.text)).sum();
            i32::try_from(cells).unwrap_or(i32::MAX) <= constraints.max_width
        };
        let chosen = spans.iter().find(fits).or(spans.last()).cloned();
        Text::rich_line(chosen.unwrap_or_default())
            .overflow(TextOverflow::Clip)
            .into()
    });
    Row::new()
        .child(SizedBox::new(Some(2), None, None))
        .child(Expanded::new(1, fitted))
        .into()
}

/// Find's two rows (query field, status); reading a match, the status alone. The field is the
/// query's own `TextField` and takes the focus when it appears.
#[derive(Clone)]
pub struct FindFooter {
    /// The thread's controllers: when set, Find's keys (`ModeKeys` at `At::Query`) wrap the query
    /// field.
    pub ui: Option<Rc<ThreadUi>>,
}

impl PartialEq for FindFooter {
    fn eq(&self, other: &FindFooter) -> bool {
        match (&self.ui, &other.ui) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl_widget!(stateless eq FindFooter);

impl StatelessWidget for FindFooter {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        FindBar {
            ui: self.ui.clone(),
            paused: None,
        }
        .into()
    }
}

#[derive(Clone)]
struct FindBar {
    ui: Option<Rc<ThreadUi>>,
    paused: Option<AnyWidget>,
}

impl PartialEq for FindBar {
    fn eq(&self, other: &FindBar) -> bool {
        let same_ui = match (&self.ui, &other.ui) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same_ui && self.paused == other.paused
    }
}

impl_widget!(stateless eq FindBar);

impl StatelessWidget for FindBar {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let modes = read::<TranscriptModes, _>(cx);
        let find = modes.find.clone();
        let area = modes.area.clone();
        let history = select::<ThreadModel, HistoryState, _>(cx, ThreadModel::history_state);
        let dim = history::plain_dim();
        let bold = Style::new().attrs(Attrs::BOLD);
        let keys = strings::of(cx);
        let changes: [Rc<dyn Listenable>; 7] = [
            find.phase.clone(),
            find.progress.clone(),
            find.current.clone(),
            find.limited.clone(),
            find.manual_selection.clone(),
            Rc::new(Held(area.clone())),
            Rc::new(find.query.listenable()),
        ];
        let any = <dyn Listenable>::merge(changes.map(Some));
        let ui = self.ui.clone();
        let paused_row = self.paused.clone();
        ListenableBuilder::new(Rc::new(any), move |cx, _| {
            let phase = find.phase.value();
            if phase == Phase::Closed {
                return SizedBox::shrink().into();
            }
            let paused = find.paused(&area);
            let status_row = if paused && let Some(row) = &paused_row {
                row.clone()
            } else {
                let variants = find_spellings(keys, &find, history);
                find_hint_row(keys, variants, bold.clone(), dim.clone())
            };
            let mut rows = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch);
            if phase == Phase::Editing {
                let field = query_field(cx, &find, &ui);
                let line = Row::new()
                    .child(SizedBox::new(Some(2), None, None))
                    .child(Text::line(words::SEARCH_FOOTER_FIND).style(dim.clone()))
                    .child(Expanded::new(1, field));
                rows = rows.child(SizedBox::new(None, Some(1), Some(line.into())));
            }
            rows.child(status_row).into()
        })
        .into()
    }
}

/// One-row history loading/retry status shown by `ReaderBody` while reading a bare Find result
/// (`Phase::Reading`) with pending older history.
pub fn find_reading_history_row<S: 'static>(
    cx: &mut Cx<'_, S>,
    history: HistoryState,
) -> AnyWidget {
    let table = strings::of(cx);
    let tokens = Tokens::of(cx);
    let (key_style, dim) = (tokens.bold(), history::plain_dim());
    let look = history::Look {
        accent: tokens.accent(),
        dim: dim.clone(),
        key: key_style.clone(),
    };
    let fitted: AnyWidget = LayoutBuilder::new(move |cx, constraints| {
        let segmenter = segmenter_of(cx);
        let latest = vec![
            Span::styled(table.latest_keys, key_style.clone()),
            Span::styled(table.latest_action, dim.clone()),
        ];
        let fits = |spans: &[Span]| {
            let cells: usize = spans.iter().map(|span| segmenter.width(&span.text)).sum();
            i32::try_from(cells).unwrap_or(i32::MAX) <= constraints.max_width
        };
        let candidates = history::candidates(
            table,
            &look,
            &history::Say {
                history,
                news: false,
                navigation: &latest,
                selected: false,
            },
            &fits,
        );
        let chosen = candidates
            .iter()
            .find(|spans| fits(spans))
            .or(candidates.last())
            .cloned()
            .unwrap_or_default();
        Text::rich_line(chosen)
            .overflow(TextOverflow::Clip)
            .into()
    })
    .into();
    SizedBox::new(
        None,
        Some(1),
        Some(
            Row::new()
                .child(SizedBox::new(Some(2), None, None))
                .child(Expanded::new(1, fitted))
                .into(),
        ),
    )
    .into()
}

/// Find's query field mounted at zero height for a bare reader view (`Presentation::Reader`): holds
/// focus and accepts typing, paste, and Find keys without stealing rows from the transcript.
#[derive(Clone)]
pub struct UnseenFindQuery {
    pub ui: Option<Rc<ThreadUi>>,
}

impl PartialEq for UnseenFindQuery {
    fn eq(&self, other: &UnseenFindQuery) -> bool {
        match (&self.ui, &other.ui) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl_widget!(stateless eq UnseenFindQuery);

impl StatelessWidget for UnseenFindQuery {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let find = read::<TranscriptModes, _>(cx).find.clone();
        let ui = self.ui.clone();
        ListenableBuilder::new(find.phase.clone(), move |cx, _| {
            if find.phase.value() == Phase::Editing {
                SizedBox::new(None, Some(0), Some(query_field(cx, &find, &ui))).into()
            } else {
                SizedBox::shrink().into()
            }
        })
        .into()
    }
}

// ------------------------------------------------------------------- select and copy --

/// What the hint rows of select and copy mode say a key does: the key of a hint in bold and
/// its action dim, the plain words dim (`navigation_line`).
fn navigation_spans(table: &Strings, line: &str, key: &Style, dim: &Style) -> Vec<Span> {
    // select mode's words come first where one ends in another (`copy & latest`)
    let actions = [
        "copy & latest",
        "extend cells",
        "move in cell",
        "mark lines",
        "mark cell",
        "mark text",
        "select",
        "move",
        "ends",
        "page",
        "mark",
        "find",
        "swap",
        "copy",
        "clear",
        "next",
        "close",
    ];
    let mut spans = Vec::new();
    for (index, hint) in line.split(table.hint_joiner).enumerate() {
        if index > 0 {
            spans.push(Span::styled(table.hint_joiner, dim.clone()));
        }
        let action = actions.iter().find(|action| {
            hint.len() > action.len() + 1
                && hint.ends_with(**action)
                && hint[..hint.len() - action.len()].ends_with(' ')
        });
        match action {
            Some(action) => {
                let split = hint.len() - action.len() - 1;
                spans.push(Span::styled(hint[..split].to_owned(), key.clone()));
                spans.push(Span::styled(hint[split..].to_owned(), dim.clone()));
            }
            None => spans.push(Span::styled(hint.to_owned(), dim.clone())),
        }
    }
    spans
}

/// A row two cells in that takes the first of `lines` that fits its width (the last, clipped,
/// when none does).
fn hint_row(table: &'static Strings, lines: Vec<String>, key: Style, dim: Style) -> AnyWidget {
    let fitted = LayoutBuilder::new(move |cx, constraints| {
        let segmenter = segmenter_of(cx);
        let spans: Vec<Vec<Span>> = lines
            .iter()
            .map(|line| navigation_spans(table, line, &key, &dim))
            .collect();
        let fits = |spans: &&Vec<Span>| {
            let cells: usize = spans.iter().map(|span| segmenter.width(&span.text)).sum();
            i32::try_from(cells).unwrap_or(i32::MAX) <= constraints.max_width
        };
        let chosen = spans.iter().find(fits).or(spans.last()).cloned();
        Text::rich_line(chosen.unwrap_or_default())
            .overflow(TextOverflow::Clip)
            .into()
    });
    Row::new()
        .child(SizedBox::new(Some(2), None, None))
        .child(Expanded::new(1, fitted))
        .into()
}

const TABLE_ON_CELL_HINTS: [&str; 4] = [
    "arrows/hjkl move · v mark text · V mark lines · ⌃x v mark cell · / find · q close",
    "arrows move · ⌃x v mark cell · v mark text",
    "⌃x v mark cell · q close",
    "⌃x v mark cell",
];

const TABLE_CELLS_MARKED_HINTS: [&str; 4] = [
    "arrows/hjkl extend cells · v mark text · o swap · y copy · esc clear",
    "arrows move · v mark text · y copy",
    "v mark text · y copy",
    "esc clear",
];

const TABLE_TEXT_MARKED_HINTS: [&str; 4] = [
    "arrows/hjkl move in cell · o swap · y copy · v/esc clear",
    "arrows move · y copy · esc clear",
    "y copy · esc clear",
    "esc clear",
];

/// Select mode's hint row: the keys with nothing marked, with a table mark, or with a range marked
/// (the copy chord is spelled `⌃c`).
#[derive(Clone, PartialEq)]
pub struct SelectFooter {
    pub marked: bool,
    pub table_mark: Option<super::select::TableMarkKind>,
    pub on_table: bool,
}

impl_widget!(stateless eq SelectFooter);

impl StatelessWidget for SelectFooter {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (table, tokens) = (strings::of(cx), Tokens::of(cx));
        let spellings: &[&str] = match self.table_mark {
            Some(super::select::TableMarkKind::Cells) => &TABLE_CELLS_MARKED_HINTS,
            Some(super::select::TableMarkKind::Text) => &TABLE_TEXT_MARKED_HINTS,
            None if self.marked => &table.select_marked_hints,
            None if self.on_table => &TABLE_ON_CELL_HINTS,
            None => &table.select_hints,
        };
        let lines = spellings
            .iter()
            .map(|line| line.replace("{copy}", "⌃c"))
            .collect();
        hint_row(table, lines, tokens.bold(), tokens.dim())
    }
}

/// Copy mode's rows: what the cursor is on (`Copy code block`, bold) and the keys.
#[derive(Clone, PartialEq)]
pub struct CopyFooter {
    pub label: Option<super::copy::Label>,
}

impl_widget!(stateless eq CopyFooter);

impl StatelessWidget for CopyFooter {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (table, tokens) = (strings::of(cx), Tokens::of(cx));
        let words = self
            .label
            .map_or(table.copy_whole, |label| label.words(table));
        let title = table.copy_title.replace("{target}", words);
        let keys = hint_row(
            table,
            table
                .copy_hints
                .iter()
                .map(|line| (*line).to_owned())
                .collect(),
            tokens.bold(),
            tokens.dim(),
        );
        let title = Row::new()
            .child(SizedBox::new(Some(2), None, None))
            .child(Expanded::new(
                1,
                Text::rich_line(vec![Span::styled(title, tokens.bold())])
                    .overflow(TextOverflow::Clip),
            ));
        Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(title)
            .child(keys)
            .into()
    }
}

/// The footer under the composer by the mode the reader is in: Find's rows, copy's, select's, or
/// `normal`; a fold in focus (F4) has its keys before them all. `ui` wraps Find's query field in
/// its keys when set. Under a page that has no modes (the debug menu's composer) it is `normal`.
pub fn in_modes<S: 'static>(
    cx: &mut Cx<'_, S>,
    normal: AnyWidget,
    ui: Option<Rc<ThreadUi>>,
) -> AnyWidget {
    in_modes_with_margin(cx, normal, ui, 2)
}

/// Like [`in_modes`], with `margin` columns before F4's activity footer (`0` in the bare reader).
pub fn in_modes_with_margin<S: 'static>(
    cx: &mut Cx<'_, S>,
    normal: AnyWidget,
    ui: Option<Rc<ThreadUi>>,
    margin: i32,
) -> AnyWidget {
    let Some(modes) = Provider::<TranscriptModes>::maybe_of(cx, false) else {
        return normal;
    };
    let (mode, mark, table_mark, on_table, target) = (
        modes.mode.clone(),
        modes.select.mark.clone(),
        modes.select.table_mark.clone(),
        modes.select.on_table.clone(),
        modes.copy.target.clone(),
    );
    let changes: [Rc<dyn Listenable>; 5] = [
        mode.clone(),
        mark.clone(),
        table_mark.clone(),
        on_table.clone(),
        target,
    ];
    let any = <dyn Listenable>::merge(changes.map(Some));
    let modes_of = modes.clone();
    let picked = ListenableBuilder::new(Rc::new(any), move |_, _| match mode.value() {
        Mode::Find => FindBar {
            ui: ui.clone(),
            paused: Some(normal.clone()),
        }
        .into(),
        Mode::Copy => CopyFooter {
            label: modes_of.copy.current().map(|target| target.label),
        }
        .into(),
        Mode::Select => SelectFooter {
            marked: mark.value().is_some(),
            table_mark: table_mark.value().map(|tm| tm.kind),
            on_table: on_table.value(),
        }
        .into(),
        Mode::Reading | Mode::Activity => normal.clone(),
    });
    ActivityFooter {
        activity: modes.activity.clone(),
        open: modes.open.clone(),
        margin,
        normal: picked.into(),
    }
    .into()
}
