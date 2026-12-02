//! The rows the transcript's modes put above the composer: Find's query and status, browsing's
//! hint, the follow gap. Each a widget listening to its controller; spellings via `footer_fit`.

use std::rc::Rc;

use rtwk::editing::{EditingKeys, TextEditingController, TextField};
use rtwk::focus::{FocusScope, KeyPress};
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::layout::{
    Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisSize, Padding, Row, SizedBox,
};
use rtwk::provider::{Provider, read, select};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{Text, TextOverflow, segmenter_of};
use rtwk::{AnyWidget, Cx, LayoutBuilder, StatelessWidget, impl_widget};

use codex_tui_core::keymap::actions::*;
use codex_tui_core::keymap::{ActionId, Keymap};
use codex_tui_core::threads::{HistoryState, ThreadModel};

use super::activity::ActivityFooter;
use super::find::{FindController, Phase, Progress};
use super::history;
use super::modes::{Held, Mode, TranscriptModes};
use crate::app::theme::Tokens;
use crate::keymap::press::yielding;
use crate::keymap::{c0_ctrl_h, pressed};
use crate::oracle_strings::transcript as words;
use crate::pages::session::composer::chords::{ChordHost, EditorChord, EditorChords};
use crate::pages::session::reading::{At, ModeKeys};
use crate::pages::session::thread_ui::ThreadUi;
use crate::pages::session::transcript::strings::{self, Strings};

/// Left indent of transcript footer rows (matches the composer's margin).
const MARGIN: i32 = 2;

/// One segment of a footer hint row: either plain dim prose or a bold key label with a dim action.
#[derive(Clone, Copy)]
enum Hint {
    Text(&'static str),
    Key(&'static str, &'static str),
}

fn indented(child: impl Into<AnyWidget>) -> AnyWidget {
    Padding::new(EdgeInsets::only(MARGIN, 0, 0, 0), child).into()
}

fn spans_width(segmenter: crate::widgets::measure::Measure, spans: &[Span]) -> i32 {
    let cells: usize = spans.iter().map(|span| segmenter.width(&span.text)).sum();
    i32::try_from(cells).unwrap_or(i32::MAX)
}

/// First candidate whose display width fits `constraints.max_width` (else the last, clipped).
fn fitting_spans(candidates: Vec<Vec<Span>>) -> AnyWidget {
    LayoutBuilder::new(move |cx, constraints| {
        let segmenter = segmenter_of(cx);
        let chosen = candidates
            .iter()
            .find(|spans| spans_width(segmenter, spans) <= constraints.max_width)
            .or(candidates.last())
            .cloned()
            .unwrap_or_default();
        Text::rich_line(chosen).overflow(TextOverflow::Clip).into()
    })
    .into()
}

fn render_hints_spans(table: &Strings, hints: &[Hint], key: &Style, dim: &Style) -> Vec<Span> {
    let mut spans = Vec::new();
    for (index, hint) in hints.iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(table.hint_joiner, dim.clone()));
        }
        match *hint {
            Hint::Text(text) => spans.push(Span::styled(text, dim.clone())),
            Hint::Key(keys, action) => {
                spans.push(Span::styled(keys, key.clone()));
                if !action.is_empty() {
                    spans.push(Span::styled(table.hint_gap, dim.clone()));
                    spans.push(Span::styled(action, dim.clone()));
                }
            }
        }
    }
    spans
}

fn render_hints_text(table: &Strings, hints: &[Hint]) -> String {
    let mut out = String::new();
    for (index, hint) in hints.iter().enumerate() {
        if index > 0 {
            out.push_str(table.hint_joiner);
        }
        match *hint {
            Hint::Text(text) => out.push_str(text),
            Hint::Key(keys, action) => {
                out.push_str(keys);
                if !action.is_empty() {
                    out.push_str(table.hint_gap);
                    out.push_str(action);
                }
            }
        }
    }
    out
}

fn hint_row(table: &'static Strings, candidates: &[&[Hint]], key: Style, dim: Style) -> AnyWidget {
    let spans = candidates
        .iter()
        .map(|hints| render_hints_spans(table, hints, &key, &dim))
        .collect();
    indented(fitting_spans(spans))
}

fn owned_hint_row(
    table: &'static Strings,
    candidates: Vec<Vec<Hint>>,
    key: Style,
    dim: Style,
) -> AnyWidget {
    let spans = candidates
        .iter()
        .map(|hints| render_hints_spans(table, hints, &key, &dim))
        .collect();
    indented(fitting_spans(spans))
}

fn action_word<'a>(pair: &'a str, key: &str) -> &'a str {
    pair.strip_prefix(key).map_or(pair, str::trim_start)
}

/// Structured status segments for Find: full and compact, by where the search is.
fn status_hints(
    keys: &Strings,
    phase: Phase,
    progress: Progress,
    typed: bool,
    shown: bool,
    history: HistoryState,
) -> (Vec<Hint>, Vec<Hint>) {
    let (previous, next) = (keys.find_key_older, keys.find_key_newer);
    let accept_word = action_word(keys.find_accept, keys.key_enter);
    let retry = vec![Hint::Key(previous, keys.find_retry)];
    let accept = vec![
        Hint::Key(keys.key_enter, accept_word),
        Hint::Key(previous, keys.find_older),
        Hint::Key(next, keys.find_newer),
    ];
    let accept_short = vec![Hint::Key(keys.key_enter, accept_word)];
    let reading_nav = vec![
        Hint::Key(keys.find_plain_older, keys.find_older),
        Hint::Key(keys.find_plain_newer, keys.find_newer),
    ];
    let reading_short = vec![Hint::Key(keys.find_plain_older, keys.find_older)];
    let reading = phase == Phase::Reading;
    match progress {
        Progress::Idle | Progress::Found if reading => (reading_nav, reading_short),
        Progress::Idle if typed => (accept, accept_short),
        Progress::Idle => (
            vec![Hint::Text(keys.find_type)],
            vec![Hint::Text(keys.find_type)],
        ),
        Progress::Awaiting if history == HistoryState::Failed => (
            vec![
                Hint::Text(keys.find_history_unavailable),
                Hint::Key(previous, keys.find_retry),
            ],
            retry,
        ),
        Progress::Awaiting => (
            vec![Hint::Text(keys.find_searching_history)],
            vec![Hint::Text(keys.find_loading)],
        ),
        Progress::Found => (accept, accept_short),
        Progress::Exhausted if reading && shown => {
            let mut full = vec![Hint::Text(keys.find_no_more)];
            full.extend(reading_nav);
            (full, reading_short)
        }
        Progress::Exhausted if shown => {
            let mut full = vec![Hint::Text(keys.find_no_more)];
            full.extend(accept);
            (full, accept_short)
        }
        Progress::Exhausted => (
            vec![Hint::Text(keys.find_no_matches)],
            vec![Hint::Text(keys.find_no_matches)],
        ),
    }
}

/// Structured spellings of Find's status row, the fullest first; each fits or the next is tried.
fn find_hint_candidates(
    keys: &Strings,
    find: &FindController,
    history: HistoryState,
) -> Vec<Vec<Hint>> {
    let phase = find.phase.value();
    let (full, compact) = status_hints(
        keys,
        phase,
        find.progress.value(),
        !find.query.text().is_empty(),
        find.current.value().is_some(),
        history,
    );
    if phase == Phase::Reading {
        let latest = Hint::Key(keys.key_esc, action_word(keys.find_latest, keys.key_esc));
        let mut wide = vec![Hint::Text(keys.find_label)];
        wide.extend(full);
        wide.push(latest);
        let mut mid = vec![Hint::Text(keys.find_label)];
        mid.extend(compact);
        mid.push(latest);
        return vec![wide, mid, vec![latest]];
    }
    let cancel = Hint::Key(keys.key_esc, action_word(keys.find_cancel, keys.key_esc));
    let limit = find.limited.value().then_some(Hint::Text(keys.find_limited));

    let mut s1 = full.clone();
    s1.push(Hint::Text(keys.find_full_transcript));
    s1.push(cancel);
    if let Some(lim) = limit {
        s1.push(lim);
    }

    let mut s2 = full;
    s2.push(cancel);
    if let Some(lim) = limit {
        s2.push(lim);
    }

    let mut s3 = compact.clone();
    s3.push(cancel);

    let mut s4 = compact;
    s4.push(Hint::Text(keys.key_esc));

    vec![s1, s2, s3, s4, vec![cancel]]
}

/// What Find's status row can say as it is now, the fullest spelling first (the footer shows
/// the first that fits its width).
pub fn find_spellings(keys: &Strings, find: &FindController, history: HistoryState) -> Vec<String> {
    find_hint_candidates(keys, find, history)
        .iter()
        .map(|hints| render_hints_text(keys, hints))
        .collect()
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

struct FindChordHost(FindController);

impl ChordHost for FindChordHost {
    fn run(&self, action: ActionId) {
        self.0.apply_editor_action(action);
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
    let field: AnyWidget = if let Some(km) = Provider::<Keymap>::maybe_of(cx, false) {
        let field: AnyWidget = EditingKeys::new(
            yielding(move |_: &TextEditingController, key: &KeyPress, kcx| {
                let c0 = c0_ctrl_h(key);
                let Some(&action) = FIND_EDITOR_ACTIONS.iter().find(|&&id| {
                    pressed(&km, id, key) || c0.as_ref().is_some_and(|c0| pressed(&km, id, c0))
                }) else {
                    return false;
                };
                kcx.invoke(EditorChord(action));
                true
            }),
            field,
        )
        .controller(find.query.clone())
        .into();
        EditorChords {
            host: Rc::new(FindChordHost(find.clone())),
            child: field,
        }
        .into()
    } else {
        field
    };
    FocusScope::new(field).into()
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
                let variants = find_hint_candidates(keys, &find, history);
                owned_hint_row(keys, variants, bold.clone(), dim.clone())
            };
            let mut rows = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch);
            if phase == Phase::Editing {
                let field = query_field(cx, &find, &ui);
                let line = indented(
                    Row::new()
                        .child(Text::line(words::SEARCH_FOOTER_FIND).style(dim.clone()))
                        .child(Expanded::new(1, field)),
                );
                rows = rows.child(SizedBox::new(None, Some(1), Some(line)));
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
        let fits = |spans: &[Span]| spans_width(segmenter, spans) <= constraints.max_width;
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
    SizedBox::new(None, Some(1), Some(indented(fitted))).into()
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

const SELECT_DEFAULT: &[&[Hint]] = &[
    &[
        Hint::Key("arrows/hjkl/w/b/e", "move"),
        Hint::Key("home/end/0/$/g/G/⌃home/⌃end", "ends"),
        Hint::Key("pgup/pgdn/⌃b/⌃f/⌃u/⌃d", "page"),
        Hint::Key("v/space/V/shift+arrows", "mark"),
        Hint::Key("/", "find"),
        Hint::Key("n/N", "next"),
        Hint::Key("enter/q/esc", "close"),
    ],
    &[
        Hint::Key("arrows/hjkl/w/b/e", "move"),
        Hint::Key("0/$/g/G", "ends"),
        Hint::Key("v/space/V", "mark"),
        Hint::Key("/", "find"),
        Hint::Key("enter/q/esc", "close"),
    ],
    &[
        Hint::Key("arrows/hjkl", "move"),
        Hint::Key("v/space/V", "mark"),
        Hint::Key("/", "find"),
        Hint::Key("enter/q/esc", "close"),
    ],
    &[Hint::Key("v", "mark"), Hint::Key("enter/q", "close")],
];

const SELECT_MARKED: &[&[Hint]] = &[
    &[
        Hint::Key("arrows/hjkl/w/b/e/shift+arrows", "move"),
        Hint::Key("home/end/0/$/g/G/⌃home/⌃end", "ends"),
        Hint::Key("pgup/pgdn/⌃b/⌃f/⌃u/⌃d", "page"),
        Hint::Key("v/space/V", "mark"),
        Hint::Key("o", "swap"),
        Hint::Key("/", "find"),
        Hint::Key("y/⌃c", "copy"),
        Hint::Key("enter", "copy & latest"),
        Hint::Key("esc", "clear"),
        Hint::Key("q", "close"),
    ],
    &[
        Hint::Key("arrows/hjkl", "move"),
        Hint::Key("o", "swap"),
        Hint::Key("y/⌃c", "copy"),
        Hint::Key("enter", "copy & latest"),
        Hint::Key("esc", "clear"),
        Hint::Key("q", "close"),
    ],
    &[
        Hint::Key("y/⌃c", "copy"),
        Hint::Key("enter", "copy & latest"),
        Hint::Key("esc", "clear"),
        Hint::Key("q", "close"),
    ],
    &[Hint::Key("enter", "copy"), Hint::Key("q", "close")],
];

const SELECT_TABLE_CELL: &[&[Hint]] = &[
    &[
        Hint::Key("arrows/hjkl", "move"),
        Hint::Key("v", "mark text"),
        Hint::Key("V", "mark lines"),
        Hint::Key("⌃x v", "mark cell"),
        Hint::Key("/", "find"),
        Hint::Key("q", "close"),
    ],
    &[
        Hint::Key("arrows", "move"),
        Hint::Key("⌃x v", "mark cell"),
        Hint::Key("v", "mark text"),
    ],
    &[Hint::Key("⌃x v", "mark cell"), Hint::Key("q", "close")],
    &[Hint::Key("⌃x v", "mark cell")],
];

const SELECT_TABLE_CELLS_MARKED: &[&[Hint]] = &[
    &[
        Hint::Key("arrows/hjkl", "extend cells"),
        Hint::Key("v", "mark text"),
        Hint::Key("o", "swap"),
        Hint::Key("y", "copy"),
        Hint::Key("esc", "clear"),
    ],
    &[
        Hint::Key("arrows", "move"),
        Hint::Key("v", "mark text"),
        Hint::Key("y", "copy"),
    ],
    &[Hint::Key("v", "mark text"), Hint::Key("y", "copy")],
    &[Hint::Key("esc", "clear")],
];

const SELECT_TABLE_TEXT_MARKED: &[&[Hint]] = &[
    &[
        Hint::Key("arrows/hjkl", "move in cell"),
        Hint::Key("o", "swap"),
        Hint::Key("y", "copy"),
        Hint::Key("v/esc", "clear"),
    ],
    &[
        Hint::Key("arrows", "move"),
        Hint::Key("y", "copy"),
        Hint::Key("esc", "clear"),
    ],
    &[Hint::Key("y", "copy"), Hint::Key("esc", "clear")],
    &[Hint::Key("esc", "clear")],
];

const COPY_ROWS: &[&[Hint]] = &[
    &[
        Hint::Key("↑/↓/j/k", "select"),
        Hint::Key("g/G", "ends"),
        Hint::Key("enter", "copy"),
        Hint::Key("esc", "close"),
    ],
    &[
        Hint::Key("↑/↓", "select"),
        Hint::Key("enter", "copy"),
        Hint::Key("esc", "close"),
    ],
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
        let spellings = match self.table_mark {
            Some(super::select::TableMarkKind::Cells) => SELECT_TABLE_CELLS_MARKED,
            Some(super::select::TableMarkKind::Text) => SELECT_TABLE_TEXT_MARKED,
            None if self.marked => SELECT_MARKED,
            None if self.on_table => SELECT_TABLE_CELL,
            None => SELECT_DEFAULT,
        };
        hint_row(table, spellings, tokens.bold(), tokens.dim())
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
        let keys = hint_row(table, COPY_ROWS, tokens.bold(), tokens.dim());
        let title = indented(
            Text::rich_line(vec![Span::styled(title, tokens.bold())]).overflow(TextOverflow::Clip),
        );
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
