//! Test-only standalone transcript sheet harness driving the production `Transcript` widget
//! directly without a bottom pane (used by `tests/oracle/transcript_view_*.rs`,
//! `tests/oracle/pager.rs`, `tests/pages/transcript_sheet.rs`, `tests/pages/find.rs`,
//! `tests/pages/pager_nav.rs`). Production code deleted `src/pages/session/transcript/sheet.rs`
//! whole (`session-page-tree.md` §5 row 4).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rtwk::focus::{Focus, FocusNode, KeyBindings, KeyEventResult};
use rtwk::foundation::{Listenable, ListenableBuilder, Listening};
use rtwk::layout::{Column, CrossAxisAlignment, Expanded, MainAxisSize, SizedBox};
use rtwk::navigation::Navigator;
use rtwk::provider::{read, select};
use rtwk::style::Span;
use rtwk::text::{Text, TextOverflow, segmenter_of};
use rtwk::{AnyWidget, Cx, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::keymap::actions::{
    GLOBAL_FIND_TRANSCRIPT, GLOBAL_FOCUS_ACTIVITY, PAGER_CLOSE, PAGER_CLOSE_TRANSCRIPT, PAGER_FIND,
    PAGER_JUMP_BOTTOM,
};
use codex_tui_core::keymap::{Keymap, fixed};
use codex_tui_core::screens::backtrack::{EscStep, Targets};
use codex_tui_core::screens::{ScreenThreadIntent, chat};
use codex_tui_core::threads::{HistoryState, ThreadModel};

use codex_tui_rtwk::app::debug::seeded::Seeded;
use codex_tui_rtwk::app::theme::Tokens;
use codex_tui_rtwk::app::view::Hs;
use codex_tui_rtwk::keymap;
use codex_tui_rtwk::pages::session::backtrack;
use codex_tui_rtwk::pages::session::transcript::activity_focus::{self, Step as ActivityStep};
use codex_tui_rtwk::pages::session::transcript::copy::{CopyJob, CopyOrigin};
use codex_tui_rtwk::pages::session::transcript::select::{self, Chord, Step};
use codex_tui_rtwk::pages::session::transcript::strings::{self, Strings};
use codex_tui_rtwk::pages::session::transcript::view::Transcript;
use codex_tui_rtwk::pages::session::transcript::{
    browsing, find, find_footer, history, pager, selection,
};
use codex_tui_rtwk::widgets::finder::Mode as FindMode;
use codex_tui_rtwk::widgets::thread_ui::{Input, ThreadUi};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chrome {
    Overlay,
    Bare,
    Compact,
}

#[derive(Clone, PartialEq)]
pub struct TranscriptSheet {
    pub ui: ThreadUi,
    pub chrome: Chrome,
}

pub fn seeded(seeded: &Seeded<'_>) -> AnyWidget {
    seeded_with(seeded, Chrome::Overlay)
}

pub fn seeded_bare(seeded: &Seeded<'_>) -> AnyWidget {
    seeded_with(seeded, Chrome::Bare)
}

pub fn seeded_bare_compact(seeded: &Seeded<'_>) -> AnyWidget {
    seeded_with(seeded, Chrome::Compact)
}

fn seeded_with(seeded: &Seeded<'_>, chrome: Chrome) -> AnyWidget {
    let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
    TranscriptSheet {
        ui: (*ui).clone(),
        chrome,
    }
    .into()
}

pub fn fixture_script(name: &str) -> (&'static str, Chrome) {
    match name {
        "sheet_basic" => (include_str!("fixtures/sheet_basic.jsonl"), Chrome::Overlay),
        "sheet_owned" => (include_str!("fixtures/sheet_basic.jsonl"), Chrome::Bare),
        "sheet_reveal" => (include_str!("fixtures/sheet_reveal.jsonl"), Chrome::Overlay),
        "sheet_link" => (include_str!("fixtures/sheet_link.jsonl"), Chrome::Overlay),
        "sheet_empty" => (include_str!("fixtures/sheet_empty.jsonl"), Chrome::Overlay),
        "sheet_copy_me" => (
            include_str!("fixtures/sheet_copy_me.jsonl"),
            Chrome::Overlay,
        ),
        "sheet_prompts" => (
            include_str!("fixtures/sheet_prompts.jsonl"),
            Chrome::Overlay,
        ),
        other => panic!("unknown test sheet fixture `{other}`"),
    }
}

pub struct SheetState {
    leader: Rc<Cell<bool>>,
    selecting: Option<Listening>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Pager(pager::Msg),
    Find,
    Activity,
    Selection(selection::Key),
    Select,
    Left,
    Selecting,
    Esc,
    Older,
    Newer,
    Confirm,
    Beginning,
    Latest,
}

impl StatefulWidget for TranscriptSheet {
    type State = SheetState;

    fn create_state(&self) -> SheetState {
        SheetState {
            leader: Rc::default(),
            selecting: None,
        }
    }
}

impl_widget!(stateful eq TranscriptSheet);

impl State for SheetState {
    type Widget = TranscriptSheet;
    type Msg = Msg;

    fn init_state(&mut self, w: &TranscriptSheet, cx: &mut Cx<'_, Self>) {
        self.selecting = Some(Listening::new(cx, w.ui.select.listenable(), Msg::Selecting));
    }

    fn dispose(&mut self) {
        if let Some(selecting) = &self.selecting {
            selecting.cancel();
        }
    }

    fn update(&mut self, msg: Msg, w: &TranscriptSheet, cx: &mut Cx<'_, Self>) -> Rebuild {
        let thread = read::<ThreadModel, _>(cx);
        let targets = Targets::of(thread.transcript(), thread.can_load_history());
        match msg {
            Msg::Find => {
                w.ui.activity.leave();
                w.ui.find.begin(&w.ui.follow, &w.ui.selection);
            }
            Msg::Activity => {
                if !w.ui.activity.focused() {
                    w.ui.selection.controller().clear();
                }
                w.ui.activity.begin();
            }
            Msg::Select => {
                w.ui.select.begin(&w.ui.follow);
                w.ui.modes.hold(Input::Select);
            }
            Msg::Selecting => {
                if let Some(selecting) = &self.selecting {
                    selecting.handled();
                }
                if w.ui.select.refused() {
                    w.ui.modes.hold(Input::Plain);
                    Navigator::maybe_pop(cx);
                }
            }
            Msg::Left => {
                w.ui.modes.hold(Input::Plain);
                Navigator::maybe_pop(cx);
            }
            Msg::Selection(key) => {
                let held = w.ui.selection.controller();
                let text = held.text();
                if key == selection::Key::Clear {
                    w.ui.select.end_extension();
                    held.clear();
                } else if !text.is_empty() {
                    let hs = read::<Hs, _>(cx);
                    let job = w.ui.copy.shape(CopyJob::selected(
                        text,
                        true,
                        &read::<TuiSettings, _>(cx),
                        CopyOrigin::capture(
                            &w.ui.selection,
                            &w.ui.follow,
                            &w.ui.find,
                            &w.ui.select,
                            cx,
                        ),
                    ));
                    cx.emit(
                        &hs.copy,
                        if key == selection::Key::CopyAndFollow {
                            job.following()
                        } else {
                            job
                        },
                    );
                }
            }
            Msg::Pager(pager::Msg::Rows(rows)) => w.ui.follow.scroll_by(rows),
            Msg::Pager(pager::Msg::Pages(pages)) => w.ui.follow.page(pages),
            Msg::Pager(pager::Msg::HalfPages(pages)) => w.ui.follow.half_page(pages),
            Msg::Pager(pager::Msg::Top) | Msg::Beginning => history::to_beginning(cx, &w.ui.follow),
            Msg::Pager(pager::Msg::Bottom) | Msg::Latest => w.ui.follow.jump_to_latest(),
            Msg::Pager(pager::Msg::Close | pager::Msg::Action) => {
                w.ui.select.end(&w.ui.selection);
                w.ui.modes.hold(Input::Plain);
                w.ui.modes.reset();
                Navigator::maybe_pop(cx);
            }
            Msg::Esc => {
                if w.ui.modes.esc(Some(thread.id()), targets) == EscStep::NoPrevious {
                    let hs = read::<Hs, _>(cx);
                    let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::NoPreviousMessage);
                    cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
                    w.ui.modes.reset();
                    Navigator::maybe_pop(cx);
                }
            }
            Msg::Older if w.ui.modes.browsing() => {
                w.ui.modes.older(targets.count);
            }
            Msg::Newer if w.ui.modes.browsing() => {
                w.ui.modes.newer(targets.count);
            }
            Msg::Confirm => {
                if let Some(chosen) = w.ui.modes.confirm(Some(thread.id()), targets.count) {
                    if let Some(intent) = backtrack::edit_intent(cx, &thread, &chosen) {
                        let hs = read::<Hs, _>(cx);
                        cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
                    }
                    Navigator::maybe_pop(cx);
                }
            }
            Msg::Older | Msg::Newer => {}
        }
        Rebuild::No
    }

    fn build(&self, w: &TranscriptSheet, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let table = strings::of(cx);
        let tokens = Tokens::of(cx);
        let keymap = keymap::keymap(cx);
        let (dim, bold, accent) = (tokens.dim(), tokens.bold(), tokens.accent());
        let (follow, modes) = (w.ui.follow.clone(), w.ui.modes.clone());
        let marked: AnyWidget =
            Transcript::standalone(w.ui.clone(), w.chrome != Chrome::Compact).into();
        let bottom = (w.chrome == Chrome::Overlay).then(|| {
            let state = select::<ThreadModel, _, _>(cx, ThreadModel::history_state);
            let listenable = <dyn Listenable>::merge([
                Some(follow.listenable()),
                Some(modes.listenable() as Rc<dyn Listenable>),
            ]);
            let keymap = keymap.clone();
            let latest = pager::hint(&keymap, PAGER_JUMP_BOTTOM, table.key_end);
            ListenableBuilder::new(Rc::new(listenable), move |_, _| {
                let browse = modes.browsing();
                let look = history::Look {
                    accent: accent.clone(),
                    dim: dim.clone(),
                    key: bold.clone(),
                };
                let hints = second(&keymap, modes.selected().is_some(), table);
                let mut rows = Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch);
                if browse {
                    rows = rows
                        .child(browsing::row(
                            table,
                            browsing::details_label(&keymap),
                            bold.clone(),
                            accent.clone(),
                            dim.clone(),
                        ))
                        .child(pager::hint_row(
                            &pager::navigation(&keymap, table),
                            table,
                            dim.clone(),
                        ))
                        .child(pager::hint_row(&hints, table, dim.clone()));
                } else if follow.reading() || history::pending(state) {
                    rows = rows
                        .child(status(
                            follow.reading(),
                            true,
                            follow.unseen(),
                            state,
                            table,
                            &look,
                            latest.clone(),
                        ))
                        .child(SizedBox::new(None, Some(3), None));
                } else {
                    rows = rows
                        .child(status(false, false, false, state, table, &look, None))
                        .child(pager::hint_row(
                            &pager::navigation(&keymap, table),
                            table,
                            dim.clone(),
                        ))
                        .child(pager::hint_row(&hints, table, dim.clone()))
                        .child(SizedBox::new(None, Some(1), None));
                }
                rows.into()
            })
        });
        let bottom = match bottom {
            Some(rows) => Some(find_footer::slot_in(cx, &w.ui, rows.into(), 0)),
            None => Some(bare_bottom(cx, &w.ui)),
        };
        let mut column = Column::new().cross_axis_alignment(CrossAxisAlignment::Stretch);
        if w.chrome == Chrome::Overlay {
            column = column.child(pager::header(table.sheet_title, table, tokens.dim()));
        }
        column = column.child(Expanded::new(1, marked));
        if let Some(bottom) = bottom {
            column = column.child(bottom);
        }
        let reading = w.ui.find.clone();
        let send = cx.local_sender();
        let (caret, selection, leader) = (
            w.ui.select.clone(),
            w.ui.selection.clone(),
            self.leader.clone(),
        );
        let activity = (w.chrome == Chrome::Compact).then(|| w.ui.activity.clone());
        let held = keymap.clone();
        let pager_keys = pager::bindings(&keymap, false);
        let pager_scroll: Vec<_> = pager_keys
            .iter()
            .filter(|(_, msg)| !matches!(msg, pager::Msg::Close | pager::Msg::Action))
            .map(|(key, _)| key.clone())
            .collect();
        let jumps = [
            (fixed::TRANSCRIPT_TOP, Msg::Beginning),
            (fixed::TRANSCRIPT_TOP_ALT, Msg::Beginning),
            (fixed::TRANSCRIPT_LATEST, Msg::Latest),
            (fixed::TRANSCRIPT_LATEST_ALT, Msg::Latest),
        ];
        let jump_keys = jumps.each_ref().map(|(id, _)| *id);
        let back: Rc<RefCell<Option<FocusNode>>> = Rc::default();
        let mut focus = Focus::new(column)
            .autofocus()
            .can_request_focus(true)
            .on_key_event(move |node, key| {
                let focusing =
                    activity.is_some() && keymap::pressed(&held, GLOBAL_FOCUS_ACTIVITY, &key);
                if !focusing && stops_let_go(node, activity.as_ref()) {
                    FocusNode::give_back(back.borrow().as_ref(), None);
                }
                if focusing && !node.has_primary_focus() {
                    *back.borrow_mut() = node.manager().and_then(|manager| manager.primary_focus());
                    node.request_focus();
                }
                let result = if !caret.active()
                    && (reading.paused()
                        || (!reading.active() && (selection.held() || caret.extending())))
                    && let Some(step) = selection::key(&key)
                {
                    send(Msg::Selection(step));
                    KeyEventResult::Handled
                } else if caret.take(&held, &key, &selection, &reading, &|step| match step {
                    Step::Copy => send(Msg::Selection(selection::Key::Copy)),
                    Step::CopyAndFollow => {
                        send(Msg::Selection(selection::Key::CopyAndFollow));
                        send(Msg::Left);
                    }
                    Step::Exit => send(Msg::Left),
                    Step::Moved | Step::Find => {}
                }) || (!reading.active() && caret.extend(&key, &selection))
                {
                    KeyEventResult::Handled
                } else if reading.mode() != FindMode::Editing
                    && let Some(step) = activity
                        .as_ref()
                        .and_then(|activity| activity.key(&held, &key))
                {
                    match step {
                        ActivityStep::Taken => KeyEventResult::Handled,
                        ActivityStep::Left => KeyEventResult::Ignored,
                    }
                } else if !reading.active()
                    && !caret.active()
                    && let Some(chord) = select::chord(&held, &leader, &key)
                {
                    if chord == Chord::Begin {
                        send(Msg::Select);
                    }
                    KeyEventResult::Handled
                } else if reading.reading()
                    && let Some(taken) = find::key(reading.mode(), &key)
                    && reading.take(taken)
                {
                    KeyEventResult::Handled
                } else {
                    if !reading.active()
                        && !caret.active()
                        && (selection.held() || caret.extending())
                        && !pager_scroll.contains(&key)
                        && !jump_keys.iter().any(|id| keymap::pressed(&held, *id, &key))
                    {
                        caret.end_extension();
                        selection.controller().clear();
                    }
                    KeyEventResult::Ignored
                };
                if !focusing && stops_let_go(node, activity.as_ref()) {
                    FocusNode::give_back(back.borrow().as_ref(), None);
                }
                result
            });
        for (key, msg) in pager_keys {
            focus = focus.bind(key, cx.send(Msg::Pager(msg)));
        }
        let step = |id, msg: Msg| {
            keymap::presses(&keymap, id)
                .into_iter()
                .map(|key| (key, msg.clone()))
                .collect::<Vec<_>>()
        };
        let focusing = if w.chrome == Chrome::Compact {
            step(GLOBAL_FOCUS_ACTIVITY, Msg::Activity)
        } else {
            Vec::new()
        };
        let close_transcript = if w.chrome == Chrome::Overlay {
            step(PAGER_CLOSE_TRANSCRIPT, Msg::Pager(pager::Msg::Close))
        } else {
            Vec::new()
        };
        for (key, msg) in [
            focusing,
            close_transcript,
            step(PAGER_FIND, Msg::Find),
            step(GLOBAL_FIND_TRANSCRIPT, Msg::Find),
            step(fixed::DISMISS, Msg::Esc),
            step(fixed::BROWSE_OLDER, Msg::Older),
            step(fixed::BROWSE_OLDER_VIM, Msg::Older),
            step(fixed::BROWSE_NEWER, Msg::Newer),
            step(fixed::BROWSE_NEWER_VIM, Msg::Newer),
            step(fixed::ENTER, Msg::Confirm),
        ]
        .into_iter()
        .flatten()
        .chain(jumps.into_iter().flat_map(|(id, msg)| step(id, msg)))
        {
            focus = focus.bind(key, cx.send(msg));
        }
        let mut chords = vec![(PAGER_FIND, Msg::Find)];
        if w.chrome == Chrome::Overlay {
            chords.push((PAGER_CLOSE_TRANSCRIPT, Msg::Pager(pager::Msg::Close)));
        }
        let chords = pager::chords(&keymap)
            .map(|(name, msg)| (name, Msg::Pager(msg)))
            .chain(chords.into_iter().flat_map(|(id, msg)| {
                keymap::bindings(&keymap, id, &msg)
                    .into_iter()
                    .filter(|(name, _)| name.contains(' '))
            }))
            .map(|(name, msg)| (name, cx.send(msg)))
            .collect();
        KeyBindings::new(keymap::first_of_each(chords), focus).into()
    }
}

fn bare_bottom(cx: &mut Cx<'_, SheetState>, ui: &ThreadUi) -> AnyWidget {
    let nothing = || -> AnyWidget { SizedBox::new(None, Some(0), None).into() };
    let seen = find_footer::slot_in(cx, ui, nothing(), 0);
    let unseen = find_footer::unseen_query(cx, ui);
    let (caret, copier, activity) = (ui.select.clone(), ui.copy.clone(), ui.activity.clone());
    let listenable = <dyn Listenable>::merge([
        Some(caret.listenable() as Rc<dyn Listenable>),
        Some(activity.listenable() as Rc<dyn Listenable>),
    ]);
    ListenableBuilder::new(Rc::new(listenable), move |_, _| {
        if caret.active() || copier.active() || activity.focused() {
            seen.clone()
        } else {
            unseen.clone()
        }
    })
    .into()
}

fn second(keymap: &Keymap, highlight: bool, table: &'static Strings) -> Vec<pager::Pair> {
    let mut pairs = vec![
        (
            pager::hint(keymap, PAGER_CLOSE, table.key_close)
                .into_iter()
                .collect(),
            table.hint_close,
        ),
        (
            pager::hint(keymap, PAGER_FIND, table.key_find)
                .into_iter()
                .collect(),
            table.hint_find,
        ),
        (vec![table.key_esc.to_owned()], table.hint_browse),
    ];
    if highlight {
        pairs.push((vec![table.key_right.to_owned()], table.hint_edit_next));
        pairs.push((vec![table.key_enter.to_owned()], table.hint_edit_message));
    }
    pairs
}

fn status(
    away: bool,
    passive: bool,
    news: bool,
    history: HistoryState,
    table: &'static Strings,
    look: &history::Look,
    latest: Option<String>,
) -> AnyWidget {
    let look = look.clone();
    let (key, dim) = (look.key.clone(), look.dim.clone());
    LayoutBuilder::new(move |cx, constraints| {
        let segmenter = segmenter_of(cx);
        let navigation = if away {
            latest
                .as_ref()
                .map(|label| {
                    vec![
                        Span::styled(label.clone(), key.clone()),
                        Span::styled(table.latest_action, dim.clone()),
                    ]
                })
                .unwrap_or_default()
        } else if passive {
            Vec::new()
        } else {
            vec![
                Span::styled(table.status_select_key, key.clone()),
                Span::styled(table.status_select_action, dim.clone()),
            ]
        };
        let fits = |spans: &[Span]| {
            let cells: usize = spans.iter().map(|span| segmenter.width(&span.text)).sum();
            i32::try_from(cells).unwrap_or(i32::MAX) <= constraints.max_width
        };
        let say = history::Say {
            history,
            news,
            navigation: &navigation,
            selected: false,
        };
        let chosen = if passive {
            history::candidates(table, &look, &say, &fits)
                .into_iter()
                .find(|spans| fits(spans))
                .unwrap_or_default()
        } else {
            history::whole(table, &look, &say)
        };
        Text::rich_line(chosen).overflow(TextOverflow::Clip).into()
    })
    .into()
}

fn stops_let_go(node: &FocusNode, activity: Option<&activity_focus::Activity>) -> bool {
    node.has_primary_focus() && activity.is_some_and(|activity| !activity.focused())
}
