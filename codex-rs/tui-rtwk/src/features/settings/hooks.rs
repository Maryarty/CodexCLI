//! The hooks browser (the oracle's `HooksBrowserView`:
//! `bottom_pane/hooks_browser_view.rs`, `hooks_browser_render.rs`): the
//! lifecycle hooks the server listed, by event. In Flutter it is a bottom sheet
//! whose content is a `Column(min)` of a header, a scrolling list with its
//! two marks, the details of the row and a footer hint, over two pages: the
//! events, and the hooks of one event. Each page's cursor is a
//! `SelectionController`, the list's scroll a `ListController` (the sheet owns
//! them; going to a page puts them where the oracle's fresh `ScrollState`
//! does), and keys route declaratively through `Shortcuts` + `Actions` above
//! the sheet's `Focus`. Which page is open and what Space and `t` changed
//! before the app takes it are the sheet's draft (`HooksDraft`); what a hook
//! is, and what Space and `t` ask of the app, are the model's (`Hooks`,
//! `Edit::HookEnabled`, `Edit::HookTrusted`, `Edit::HooksTrusted`, ADR-013).
//! The mouse (ADR-011, beyond the oracle): a tap puts the cursor on a row, a
//! tap on the row the cursor is on does what Enter does; the wheel scrolls the
//! list.
//!
//! The events table has two spellings, picked from the measured width
//! (`LayoutBuilder`): under 72 cells of content (the oracle's threshold) it
//! is the narrow one, the counts in one column.

use std::ops::Range;
use std::rc::Rc;

use linkify::{LinkFinder, LinkKind};
use rtwk::controls::SelectionController;
use rtwk::focus::{Actions, CallbackAction, Focus, FocusNode, Intent, KeyCombo};
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::{
    BoxConstraints, BoxWidget, Column, ConstrainedBox, CrossAxisAlignment, EdgeInsets, Expanded,
    Flexible, MainAxisSize, Padding, Row, SizedBox, UNBOUNDED,
};
use rtwk::overlay::{Dialog, close_dialog};
use rtwk::provider::{read, select};
use rtwk::render::grapheme_boundaries;
use rtwk::scroll::{ListController, ListView};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{LineBreaks, Text, TextAlign, TextOverflow, TextWrap, segmenter_of};
use rtwk::{AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};
use rtwk_render::objects::text::break_lines_by;

use codex_tui_core::features::FeatureStates;
use codex_tui_core::features::settings::hooks::{
    EventRow, Hook, HookEvent, HookHandler, HookSource, HookTrust, Hooks,
};
use codex_tui_core::features::settings::{Offer, Which};
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{LIST_ACCEPT, LIST_CANCEL};

use super::draft::{HooksDraft, HooksView};
use super::keys::{SheetShortcuts, ctrl_c_combo, space_combo};
use super::strings::{self, Strings};
use crate::app::theme::Tokens;
use crate::keymap::{keymap, primary_label};
use crate::widgets::dots::dots_end;
use crate::widgets::measure::Measure;
use crate::widgets::session_list::{Move, target};

/// The sheet of the hooks browser.
#[derive(Clone, Debug, PartialEq)]
pub struct HooksSheet;

/// Rows of a list shown at once (`MAX_POPUP_ROWS`).
const WINDOW: usize = 8;

/// The width of the events table's columns (`EVENT_COLUMN_WIDTH`,
/// `COUNT_COLUMN_WIDTH`), of the narrow one's name column, and of the cursor
/// marker; under `NARROW` cells of content the table is the narrow one.
const EVENT_COLUMN: i32 = 22;
const COUNT_COLUMN: i32 = 12;
const NARROW_NAME: i32 = 20;
const MARKER: i32 = 2;
const NARROW: i32 = 72;
/// What a surface leaves round its content: two cells either side.
const INSET: i32 = 2;
/// The most lines of a command in the details (`MAX_COMMAND_DETAIL_LINES`).
const COMMAND_LINES: usize = 3;

/// Widget state: the controllers (R14).
pub struct HooksState {
    draft: HooksDraft,
    /// The page the controllers were last put for (none: no page yet).
    seen: Option<usize>,
    node: FocusNode,
    /// The cursor of the events page: an index among the events.
    events: SelectionController<usize>,
    /// The cursor of the hooks page: an index among the hooks of the event.
    handlers: SelectionController<usize>,
    /// The list of the page open (one at a time).
    list: ListController,
}

/// What a key means to the browser (the oracle's list keymap and
/// `HooksBrowserView::handle_key_event`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Move(Move),
    Accept,
    Toggle,
    Trust,
    Close,
    /// Ctrl+C: the browser closes from either page.
    Dismiss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HooksIntent(Act);
impl Intent for HooksIntent {}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Act(Act),
    /// A tap on the row at an index.
    Row(usize),
}

impl StatefulWidget for HooksSheet {
    type State = HooksState;

    fn create_state(&self) -> HooksState {
        HooksState {
            draft: HooksDraft::default(),
            seen: None,
            node: FocusNode::new(),
            events: SelectionController::new(),
            handlers: SelectionController::new(),
            list: ListController::new(),
        }
    }
}

impl_widget!(stateful eq HooksSheet);

fn offered_from(states: &FeatureStates) -> Option<Hooks> {
    match states.settings.offers.get(&Which::Hooks) {
        Some(Offer::Hooks(browser)) => Some(browser.clone()),
        _ => None,
    }
}

/// The browser the model offers.
fn offered(cx: &mut Cx<'_, HooksState>) -> Option<Hooks> {
    select::<FeatureStates, Option<Hooks>, _>(cx, offered_from)
}

impl HooksState {
    /// The cursor of the page open, and how many rows it has.
    fn active(&self, hooks: &HooksView) -> (&SelectionController<usize>, usize) {
        match hooks.page {
            None => (&self.events, HookEvent::ALL.len()),
            Some(event) => (&self.handlers, hooks.of(event).len()),
        }
    }

    /// Puts the cursor on a row and keeps it in view.
    fn put(&self, cursor: &SelectionController<usize>, at: usize) {
        cursor.select(at);
        cursor.set_cursor(Some(at));
        self.list.ensure_index_visible(at);
    }

    /// The sheet opened or switched page: place the cursor and scroll position
    /// where the oracle's `open_selected_event` / `return_to_events` put them.
    fn arrive(&mut self, hooks: &HooksView) {
        let page = hooks.page.map_or(0, |event| event.index() + 1);
        if self.seen == Some(page) {
            return;
        }
        let first = self.seen.is_none();
        self.seen = Some(page);
        self.list.jump_to_index(0);
        match hooks.page {
            None => {
                let at = if first {
                    hooks.initial_event()
                } else {
                    self.events.cursor().unwrap_or(0)
                };
                self.put(&self.events, at);
            }
            Some(event) => {
                let rows = hooks.of(event).len();
                if rows > 0 {
                    self.put(&self.handlers, 0);
                } else {
                    self.handlers.set_cursor(None);
                }
            }
        }
    }

    /// The key of the hook under the cursor of the hooks page.
    fn hook_under_cursor<'a>(&self, hooks: &'a HooksView) -> Option<&'a Hook> {
        let event = hooks.page?;
        let at = self.handlers.cursor()?;
        hooks.of(event).get(at).copied()
    }

    /// `offered` is the browser as the model has it.
    fn act(&mut self, act: Act, offered: &Hooks, cx: &mut Cx<'_, Self>) {
        let hooks = self.draft.view(offered);
        let edit = match act {
            Act::Move(mv) => {
                let (cursor, len) = self.active(&hooks);
                if let Some(to) = target(len, cursor.cursor(), &|_| true, mv, WINDOW.min(len)) {
                    self.put(cursor, to);
                }
                None
            }
            Act::Accept if hooks.page.is_none() => {
                if let Some(at) = self.events.cursor() {
                    self.draft.page = Some(HookEvent::ALL[at]);
                    let next = self.draft.view(offered);
                    self.arrive(&next);
                }
                None
            }
            Act::Accept | Act::Toggle if hooks.page.is_some() => {
                let key = self.hook_under_cursor(&hooks).map(|hook| hook.key.clone());
                key.and_then(|key| self.draft.toggle(offered, &key))
            }
            Act::Accept | Act::Toggle => None,
            Act::Trust if hooks.page.is_none() => self.draft.trust_all(offered),
            Act::Trust => {
                let key = self.hook_under_cursor(&hooks).map(|hook| hook.key.clone());
                key.and_then(|key| self.draft.trust(offered, &key))
            }
            // Esc: the hooks of an event go back to the events; the events close.
            Act::Close if hooks.page.is_some() => {
                self.draft.page = None;
                let next = self.draft.view(offered);
                self.arrive(&next);
                None
            }
            Act::Close | Act::Dismiss => {
                close_dialog::<_, ()>(cx, None);
                None
            }
        };
        if let Some(edit) = edit {
            super::request(cx, edit);
        }
    }
}

impl State for HooksState {
    type Widget = HooksSheet;
    type Msg = Msg;

    fn dispose(&mut self) {
        self.node.dispose();
        self.events.dispose();
        self.handlers.dispose();
        self.list.dispose();
    }

    fn did_change_dependencies(&mut self, _: &HooksSheet, cx: &mut Cx<'_, Self>) {
        if let Some(offered) = offered(cx) {
            let hooks = self.draft.view(&offered);
            self.arrive(&hooks);
        }
    }

    fn update(&mut self, msg: Msg, _: &HooksSheet, cx: &mut Cx<'_, Self>) -> Rebuild {
        let Some(offered) = offered_from(&read::<FeatureStates, _>(cx)) else {
            return Rebuild::No;
        };
        match msg {
            Msg::Act(act) => self.act(act, &offered, cx),
            Msg::Row(row) => {
                let hooks = self.draft.view(&offered);
                let (cursor, len) = self.active(&hooks);
                if cursor.cursor() == Some(row) {
                    self.act(Act::Accept, &offered, cx);
                } else if row < len {
                    let cursor = cursor.clone();
                    self.put(&cursor, row);
                }
            }
        }
        Rebuild::Yes
    }

    fn build(&self, _: &HooksSheet, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let s = strings::of(cx);
        let tokens = Tokens::of(cx);
        let keys = keymap(cx);
        let Some(offered) = offered(cx) else {
            return Dialog::bare(Text::new(String::new())).into();
        };
        let hooks = Rc::new(self.draft.view(&offered));
        let surface = tokens.prompt_surface(cx, false);
        let cursor = match hooks.page {
            None => self.events.clone(),
            Some(_) => self.handlers.clone(),
        };
        let footer = {
            let (keys, hooks, cursor, dim) =
                (keys.clone(), hooks.clone(), cursor.clone(), tokens.dim());
            ListenableBuilder::new(cursor.listenable(), move |_, _| {
                let hook = hooks.page.and_then(|event| {
                    let at = cursor.cursor()?;
                    hooks.of(event).get(at).copied()
                });
                let hint = footer_hint(s, &keys, &hooks, hook);
                Padding::new(
                    EdgeInsets::only(INSET, 0, 0, 0),
                    Text::line(hint).style(dim.clone()),
                )
                .into()
            })
        };
        let page = Page {
            s,
            tokens: tokens.clone(),
            hooks,
            cursor,
            list: self.list.clone(),
            taps: Rc::new(Vec::new()),
        };
        let taps: Rc<Vec<_>> = Rc::new(
            (0..HookEvent::ALL.len().max(page.hooks.hooks.len()))
                .map(|row| cx.map(move |_: PointerEvent| Msg::Row(row)))
                .collect(),
        );
        let page = Page { taps, ..page };
        // The page is laid out in the width the sheet has: the events table
        // picks its spelling from it.
        let body = LayoutBuilder::new(move |cx, constraints| {
            let content = constraints.max_width - 2 * INSET;
            page.build(segmenter_of(cx), content)
        });
        let column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(Flexible::new(
                1,
                BoxWidget::new()
                    .style(surface)
                    .child(Padding::new(EdgeInsets::symmetric(0, 1), body)),
            ))
            .child(footer);
        // The footer row is the sheet's too: what it does not write is
        // cleared, not left to the page under it.
        let focused = Focus::new(Dialog::bare(
            BoxWidget::new().style(Style::new()).child(column),
        ))
        .focus_node(self.node.clone())
        .autofocus();
        let mut shortcuts = SheetShortcuts::new();
        shortcuts.push_oneshot(space_combo(), HooksIntent(Act::Toggle));
        shortcuts.push_oneshot(KeyCombo::char('t'), HooksIntent(Act::Trust));
        shortcuts.push_oneshot(ctrl_c_combo(), HooksIntent(Act::Dismiss));
        shortcuts.push_moves(&keys, false, |mv| HooksIntent(Act::Move(mv)));
        shortcuts.push_action(&keys, LIST_ACCEPT, HooksIntent(Act::Accept));
        shortcuts.push_action(&keys, LIST_CANCEL, HooksIntent(Act::Close));
        Actions::new(shortcuts.wrap(focused))
            .action(CallbackAction::new(
                cx.map(|HooksIntent(act)| Msg::Act(act)),
            ))
            .into()
    }
}

/// The footer's hint (`render_footer`, driven by runtime keymap bindings).
fn footer_hint(s: &Strings, keys: &Keymap, hooks: &HooksView, hook: Option<&Hook>) -> String {
    let accept = primary_label(keys, LIST_ACCEPT);
    let cancel = primary_label(keys, LIST_CANCEL).unwrap_or_else(|| s.hooks_hint_esc.to_owned());
    let mut parts: Vec<String> = Vec::new();
    match hooks.page {
        None => {
            if hooks.review_total() > 0 {
                parts.push(s.hooks_hint_trust_all.to_owned());
                if let Some(accept) = accept {
                    parts.push(format!("{accept} {}", s.hooks_hint_review));
                }
            } else if let Some(accept) = accept {
                parts.push(format!("{accept} {}", s.hooks_hint_details));
            }
            parts.push(format!("{cancel} {}", s.hooks_hint_close));
        }
        Some(_) => {
            if let Some(hook) = hook {
                if hook.is_managed {
                    parts.push(s.hooks_hint_managed.to_owned());
                } else if hook.needs_review() {
                    parts.push(s.hooks_hint_trust.to_owned());
                } else {
                    let toggle = match accept {
                        Some(accept) => format!("{}/{accept}", s.hooks_hint_space),
                        None => s.hooks_hint_space.to_owned(),
                    };
                    parts.push(format!("{toggle} {}", s.hooks_hint_toggle));
                }
            }
            parts.push(format!("{cancel} {}", s.hooks_hint_back));
        }
    }
    parts.join(s.hooks_hint_separator)
}

/// Everything a page is built of.
#[derive(Clone)]
struct Page {
    s: &'static Strings,
    tokens: Tokens,
    hooks: Rc<HooksView>,
    cursor: SelectionController<usize>,
    list: ListController,
    taps: Rc<Vec<Handler<PointerEvent>>>,
}

impl Page {
    fn build(&self, seg: Measure, content: i32) -> AnyWidget {
        match self.hooks.page {
            None => self.events_page(content < NARROW),
            Some(event) => {
                self.handlers_page(seg, usize::try_from(content.max(1)).unwrap_or(1), event)
            }
        }
    }

    fn event_label(&self, event: HookEvent) -> &'static str {
        self.s.hooks_event_labels[event.index()]
    }

    /// A line of text in a cell `width` wide.
    fn cell(text: String, style: Style, width: i32) -> AnyWidget {
        SizedBox::new(
            Some(width),
            Some(1),
            Some(Text::line(text).style(style).into()),
        )
        .into()
    }

    fn blank() -> AnyWidget {
        Text::new(String::new()).into()
    }

    /// The header's lines sit inside the surface's two cells.
    fn header(lines: Vec<AnyWidget>) -> AnyWidget {
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch);
        for line in lines {
            column = column.child(line);
        }
        Padding::new(EdgeInsets::symmetric(INSET, 0), column).into()
    }

    fn note(&self, text: String, style: Style) -> AnyWidget {
        Text::new(text).style(style).wrap(TextWrap::Word).into()
    }

    fn review_message(&self, count: usize) -> Option<String> {
        match count {
            0 => None,
            1 => Some(self.s.hooks_review_one.to_string()),
            count => Some(self.s.review_many(count).to_string()),
        }
    }

    /// The mark of rows above or below the window, in the accent colour; the
    /// row stays when it shows nothing.
    fn mark(&self, above: bool) -> AnyWidget {
        let (s, style, list) = (self.s, self.tokens.accent(), self.list.clone());
        let watched = Rc::new(self.list.as_scroll_controller().clone());
        SizedBox::new(
            None,
            Some(1),
            Some(
                ListenableBuilder::new(watched, move |_, _| {
                    let on = list.try_position().is_ok_and(|at| {
                        if above {
                            at.pixels() > 0
                        } else {
                            at.pixels() < at.max_scroll_extent()
                        }
                    });
                    let text = match (on, above) {
                        (false, _) => "",
                        (true, true) => s.more_above,
                        (true, false) => s.more_below,
                    };
                    Text::line(text).style(style.clone()).into()
                })
                .into(),
            ),
        )
        .into()
    }

    /// The scrolling list of `count` rows between its two marks: at most
    /// `WINDOW` rows, fewer in a short terminal.
    fn list(
        &self,
        page: u32,
        count: usize,
        row: impl Fn(usize) -> AnyWidget + 'static,
    ) -> AnyWidget {
        let taps = self.taps.clone();
        let cursor = self.cursor.clone();
        let row = Rc::new(row);
        let items = ListView::builder(count, move |at: usize| -> AnyWidget {
            let (row, tap) = (row.clone(), taps.get(at).cloned());
            ListenableBuilder::new(cursor.listenable(), move |_, _| {
                let built = row(at);
                match &tap {
                    Some(tap) => GestureDetector::new()
                        .on_tap(tap.clone())
                        .child(built)
                        .into(),
                    None => built,
                }
            })
            .into()
        })
        .controller(self.list.clone())
        .item_extent(1)
        .shrink_wrap(true);
        let max_rows = i32::try_from(WINDOW).unwrap_or(8);
        // Flexible in the page: the header and the details keep their rows, the
        // list gives way in a short terminal.
        Flexible::new(
            1,
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .overflow_intended(true)
                .child(self.mark(true))
                .child(Flexible::new(
                    1,
                    ConstrainedBox::new(
                        BoxConstraints::new(0, UNBOUNDED, 0, max_rows),
                        // A page's list is its own (a fresh scroll position, as
                        // the oracle's fresh `ScrollState`).
                        AnyWidget::from(items).with_key(page),
                    ),
                ))
                .child(self.mark(false)),
        )
        .into()
    }

    // ---- the events page

    fn events_page(&self, narrow: bool) -> AnyWidget {
        let (s, tokens) = (self.s, &self.tokens);
        let rows = self.hooks.rows();
        let show_review = !narrow && rows.iter().any(|row| row.needs_review > 0);
        let mut lines: Vec<AnyWidget> = vec![
            Text::line(s.hooks_title.to_string())
                .style(tokens.bold())
                .into(),
            self.note(s.hooks_subtitle.to_string(), tokens.dim()),
            Self::blank(),
        ];
        if let Some(message) = self.review_message(self.hooks.review_total()) {
            lines.push(self.note(
                format!("{}{message}", s.hooks_warning_mark),
                tokens.warning(),
            ));
            lines.push(Self::blank());
        }
        if !self.hooks.warnings.is_empty() || !self.hooks.errors.is_empty() {
            lines.push(
                Text::line(s.hooks_issues.to_string())
                    .style(tokens.bold())
                    .into(),
            );
            for warning in &self.hooks.warnings {
                lines.push(self.note(format!("{}{warning}", s.hooks_warning_mark), Style::new()));
            }
            for error in &self.hooks.errors {
                lines.push(self.note(
                    format!(
                        "{}{}",
                        s.hooks_error_mark,
                        s.hooks_error(&error.path, &error.message)
                    ),
                    tokens.error(),
                ));
            }
            lines.push(Self::blank());
        }
        lines.push(self.table_header(narrow, show_review));
        let page = self.clone();
        let rows = Rc::new(rows);
        let list = self.list(0, HookEvent::ALL.len(), move |at| {
            page.event_row(&rows[at], narrow, show_review)
        });
        // In a terminal shorter than the header, the table header and the two
        // marks the page is cut at the bottom, as the oracle's buffer is.
        Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .overflow_intended(true)
            .child(Self::header(lines))
            .child(list)
            .into()
    }

    fn table_header(&self, narrow: bool, show_review: bool) -> AnyWidget {
        let s = self.s;
        if narrow {
            let dim = self.tokens.dim();
            return Row::new()
                .child(Self::cell(
                    s.hooks_col_event.to_string(),
                    dim.clone(),
                    NARROW_NAME,
                ))
                .child(Text::line(s.hooks_col_counts.to_string()).style(dim))
                .into();
        }
        let plain = Style::new();
        let mut row = Row::new()
            .child(Self::cell(
                s.hooks_col_event.to_string(),
                plain.clone(),
                EVENT_COLUMN,
            ))
            .child(Self::cell(
                s.hooks_col_installed.to_string(),
                plain.clone(),
                COUNT_COLUMN,
            ))
            .child(Self::cell(
                s.hooks_col_active.to_string(),
                plain.clone(),
                COUNT_COLUMN,
            ));
        if show_review {
            row = row.child(Self::cell(
                s.hooks_col_review.to_string(),
                plain.clone(),
                COUNT_COLUMN,
            ));
        }
        row.child(Expanded::new(
            1,
            Text::line(s.hooks_col_description.to_string()).style(plain),
        ))
        .into()
    }

    /// A row of the events table; the one under the cursor is in the
    /// selection colour whole, the others dim but their name (the narrow
    /// table's rows to review are whole in the warning colour).
    fn event_row(&self, row: &EventRow, narrow: bool, show_review: bool) -> AnyWidget {
        let (s, tokens) = (self.s, &self.tokens);
        let index = row.event.index();
        let on = self.cursor.cursor() == Some(index);
        let marker = if on { s.cursor_marker } else { s.indent }.to_string();
        let name = self.event_label(row.event).to_string();
        let review = row.needs_review > 0;
        let reverse = on && !tokens.has_terminal_bg();
        let selected_style = if reverse {
            Style::new().attrs(Attrs::BOLD | Attrs::REVERSE)
        } else {
            tokens.selected()
        };
        if narrow {
            let style = if on {
                selected_style.clone()
            } else if review {
                tokens.warning()
            } else {
                Style::new()
            };
            let mark = if review { s.hooks_review_mark } else { "" };
            let counts = format!("{}{mark}", s.counts(row.active, row.installed));
            let line = Row::new()
                .child(Self::cell(marker, style.clone(), MARKER))
                .child(Self::cell(name, style.clone(), NARROW_NAME))
                .child(Text::line(counts).style(style));
            return if reverse {
                BoxWidget::new().style(selected_style).child(line).into()
            } else {
                line.into()
            };
        }
        let (name_style, count_style, review_style, description_style) = if on {
            (
                selected_style.clone(),
                selected_style.clone(),
                selected_style.clone(),
                selected_style.clone(),
            )
        } else {
            let dim = tokens.dim();
            (
                Style::new(),
                dim.clone(),
                if review {
                    tokens.warning()
                } else {
                    dim.clone()
                },
                dim,
            )
        };
        let mut line = Row::new()
            .child(Self::cell(marker, name_style.clone(), MARKER))
            .child(Self::cell(name, name_style, EVENT_COLUMN))
            .child(Self::cell(
                row.installed.to_string(),
                count_style.clone(),
                COUNT_COLUMN,
            ))
            .child(Self::cell(
                row.active.to_string(),
                count_style,
                COUNT_COLUMN,
            ));
        if show_review {
            line = line.child(Self::cell(
                row.needs_review.to_string(),
                review_style,
                COUNT_COLUMN,
            ));
        }
        let line = line.child(Expanded::new(
            1,
            Text::line(s.hooks_event_descriptions[index].to_string()).style(description_style),
        ));
        if reverse {
            BoxWidget::new().style(selected_style).child(line).into()
        } else {
            line.into()
        }
    }

    // ---- the hooks page

    fn handlers_page(&self, seg: Measure, content_width: usize, event: HookEvent) -> AnyWidget {
        let (s, tokens) = (self.s, &self.tokens);
        let hooks: Vec<Hook> = self.hooks.of(event).into_iter().cloned().collect();
        let review = hooks.iter().filter(|hook| hook.needs_review()).count();
        let subtitle = match self.review_message(review) {
            Some(message) => self.note(message, tokens.warning()),
            None => self.note(s.hooks_handlers_subtitle.to_string(), tokens.dim()),
        };
        let header = Self::header(vec![
            Text::line(s.handlers_title(self.event_label(event)).to_string())
                .style(tokens.bold())
                .into(),
            subtitle,
        ]);
        // Cut at the bottom in a terminal shorter than the header, the marks
        // and the details (the oracle's buffer clips).
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .overflow_intended(true)
            .child(header);
        if hooks.is_empty() {
            // The message takes the first row of the body, the two rows of
            // the marks stay blank under it.
            column = column
                .child(Text::line(format!("{}{}", s.indent, s.hooks_none)).style(tokens.dim()))
                .child(Self::blank())
                .child(Self::blank());
            return column.into();
        }
        let index_width = hooks.len().to_string().len().max(2);
        let hooks = Rc::new(hooks);
        let page = self.clone();
        let rows = {
            let hooks = hooks.clone();
            move |at: usize| page.handler_row(&hooks[at], at, index_width)
        };
        let page_id = u32::try_from(event.index() + 1).unwrap_or(1);
        column = column.child(self.list(page_id, hooks.len(), rows));
        let details = {
            let page = self.clone();
            let cursor = self.cursor.clone();
            ListenableBuilder::new(cursor.listenable(), move |_, _| {
                match cursor.cursor().and_then(|at| hooks.get(at)) {
                    Some(hook) => page.details(seg, content_width, event, hook),
                    None => SizedBox::shrink().into(),
                }
            })
        };
        column = column.child(details);
        // One row stays free under the details.
        column.child(Self::blank()).into()
    }

    fn handler_row(&self, hook: &Hook, at: usize, index_width: usize) -> AnyWidget {
        let (s, tokens) = (self.s, &self.tokens);
        let on = self.cursor.cursor() == Some(at);
        let review = hook.needs_review();
        let check = if review {
            s.hooks_check_review
        } else if hook.is_active() {
            s.check_on
        } else {
            s.check_off
        };
        let marker = if on { s.cursor_marker } else { s.indent };
        let title = hook
            .status_message
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .unwrap_or(s.hooks_unnamed);
        let suffix = match hook.trust {
            HookTrust::Modified => s.hooks_suffix_modified,
            HookTrust::Untrusted => s.hooks_suffix_new,
            HookTrust::Managed | HookTrust::Trusted => "",
        };
        let reverse = on && !tokens.has_terminal_bg();
        let base = if reverse {
            Style::new().attrs(Attrs::BOLD | Attrs::REVERSE)
        } else if on {
            tokens.selected()
        } else if review {
            tokens.warning()
        } else if hook.is_managed {
            tokens.dim()
        } else {
            Style::new()
        };
        let number = base.clone().attrs(Attrs::DIM);
        let row = Row::new()
            .child(Text::line(format!("{marker}{check}")).style(base.clone()))
            .child(SizedBox::new(
                Some(i32::try_from(index_width).unwrap_or(2)),
                Some(1),
                Some(
                    Text::line((at + 1).to_string())
                        .style(number)
                        .text_align(TextAlign::Right)
                        .into(),
                ),
            ))
            .child(Expanded::new(
                1,
                dots_end(format!("{}{title}{suffix}", s.indent), base.clone()),
            ));
        if reverse {
            BoxWidget::new().style(base).child(row).into()
        } else {
            row.into()
        }
    }

    // ---- the details of the hook under the cursor

    fn details(
        &self,
        seg: Measure,
        content_width: usize,
        event: HookEvent,
        hook: &Hook,
    ) -> AnyWidget {
        let s = self.s;
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(self.detail(
                seg,
                content_width,
                s.hooks_label_event,
                self.event_label(event),
                None,
            ));
        if let Some(matcher) = &hook.matcher {
            column = column.child(self.detail(
                seg,
                content_width,
                s.hooks_label_matcher,
                matcher,
                None,
            ));
        }
        column = column.child(self.detail(
            seg,
            content_width,
            s.hooks_label_source,
            &self.source_of(hook),
            None,
        ));
        match &hook.handler {
            HookHandler::Command { command, is_async } => {
                column = column
                    .child(self.detail(
                        seg,
                        content_width,
                        s.hooks_label_command,
                        command,
                        Some(COMMAND_LINES),
                    ))
                    .child(self.detail(
                        seg,
                        content_width,
                        s.hooks_label_mode,
                        if *is_async {
                            s.hooks_mode_async
                        } else {
                            s.hooks_mode_sync
                        },
                        None,
                    ));
            }
            HookHandler::McpTool { server, tool } => {
                column = column
                    .child(self.detail(
                        seg,
                        content_width,
                        s.hooks_label_server,
                        server,
                        None,
                    ))
                    .child(self.detail(seg, content_width, s.hooks_label_tool, tool, None));
            }
            HookHandler::Prompt => {
                column = column.child(self.detail(
                    seg,
                    content_width,
                    s.hooks_label_handler,
                    s.hooks_handler_prompt,
                    None,
                ));
            }
            HookHandler::Agent => {
                column = column.child(self.detail(
                    seg,
                    content_width,
                    s.hooks_label_handler,
                    s.hooks_handler_agent,
                    None,
                ));
            }
        }
        column = column.child(self.detail(
            seg,
            content_width,
            s.hooks_label_timeout,
            &s.timeout(hook.timeout_sec).to_string(),
            None,
        ));
        if let Some(limit) = hook.additional_context_limit {
            let value = if limit == 0 {
                s.hooks_context_unlimited.to_string()
            } else {
                s.context_limit(limit).to_string()
            };
            column = column.child(self.detail(
                seg,
                content_width,
                s.hooks_label_context,
                &value,
                None,
            ));
        }
        let trust = match hook.trust {
            HookTrust::Managed => s.hooks_trust_managed,
            HookTrust::Trusted => s.hooks_trust_trusted,
            HookTrust::Untrusted => s.hooks_trust_untrusted,
            HookTrust::Modified => s.hooks_trust_modified,
        };
        column = column.child(self.detail(
            seg,
            content_width,
            s.hooks_label_trust,
            trust,
            None,
        ));
        Padding::new(EdgeInsets::symmetric(INSET, 0), column).into()
    }

    /// A row of the details: the label in a column of its own (ten cells at
    /// least), the value dim beside it, wrapped under its own column with URL
    /// break opportunities and complete OSC 8 destinations, in at most `lines`
    /// lines when it says (the last one cut with an unlinked `…`).
    fn detail(
        &self,
        seg: Measure,
        content_width: usize,
        label: &str,
        value: &str,
        lines: Option<usize>,
    ) -> AnyWidget {
        let dim = self.tokens.dim();
        let (breakable, urls) = breakable_with_urls(value);
        let value_widget: AnyWidget = match lines {
            Some(max_lines) => {
                let label_width = (seg.width(label) + 1).max(10);
                let available = content_width.saturating_sub(label_width).max(1);
                let wrapped = wrap_byte_ranges(seg, &breakable, available);
                if wrapped.len() > max_lines {
                    let ellipsis_width = seg.width(self.s.ellipsis);
                    let mut col = Column::new()
                        .main_axis_size(MainAxisSize::Min)
                        .cross_axis_alignment(CrossAxisAlignment::Stretch);
                    for (idx, slice) in wrapped.into_iter().take(max_lines).enumerate() {
                        let is_last = idx + 1 == max_lines;
                        let mut spans = if is_last {
                            let clipped = clip_range_to_width(
                                seg,
                                &breakable,
                                slice,
                                available.saturating_sub(ellipsis_width),
                            );
                            spans_in_range(&breakable, clipped, &urls, &dim)
                        } else {
                            spans_in_range(&breakable, slice, &urls, &dim)
                        };
                        if is_last {
                            spans.push(Span::styled(self.s.ellipsis.to_owned(), dim.clone()));
                        }
                        col = col.child(
                            Text::rich(spans)
                                .style(dim.clone())
                                .wrap(TextWrap::None)
                                .overflow(TextOverflow::Clip),
                        );
                    }
                    col.into()
                } else {
                    rich_detail_text(&breakable, &urls, dim)
                }
            }
            None => rich_detail_text(&breakable, &urls, dim),
        };
        Row::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            // The label's own width and one cell, ten at least.
            .child(ConstrainedBox::new(
                BoxConstraints::new(10, UNBOUNDED, 0, UNBOUNDED),
                Text::line(format!("{label} ")),
            ))
            .child(Expanded::new(1, value_widget))
            .into()
    }

    /// Where a hook comes from (`detail_source_value`): its environment, its
    /// plugin, the admin's config, or a file of the user's or the project's.
    fn source_of(&self, hook: &Hook) -> String {
        let s = self.s;
        if let Some(id) = &hook.environment_id {
            return s.source_of(s.hooks_source_environment, id).to_string();
        }
        let label = match hook.source {
            HookSource::Plugin => {
                return match &hook.plugin_id {
                    Some(id) => s.source_of(s.hooks_source_plugin_id, id).to_string(),
                    None => s.hooks_source_plugin.to_string(),
                };
            }
            HookSource::System
            | HookSource::Mdm
            | HookSource::CloudRequirements
            | HookSource::LegacyManagedConfigFile
            | HookSource::LegacyManagedConfigMdm => return s.hooks_source_admin.to_string(),
            HookSource::CloudManagedConfig => return s.hooks_source_cloud.to_string(),
            HookSource::User => s.hooks_source_user,
            HookSource::Project => s.hooks_source_project,
            HookSource::SessionFlags => s.hooks_source_session,
            HookSource::Unknown => s.hooks_source_unknown,
        };
        s.source_path(label, &hook.source_path).to_string()
    }
}

/// Byte ranges and destinations of `http://` / `https://` URLs in `text`.
fn web_url_ranges(text: &str) -> Vec<(Range<usize>, String)> {
    if !text.contains("http://") && !text.contains("https://") {
        return Vec::new();
    }
    let mut finder = LinkFinder::new();
    finder.kinds(&[LinkKind::Url]);
    finder
        .spans(text)
        .filter_map(|span| {
            span.kind()?;
            let raw = span.as_str();
            let parsed = url::Url::parse(raw).ok()?;
            (matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some())
                .then(|| (span.start()..span.end(), raw.to_owned()))
        })
        .collect()
}

/// Inserts zero-width break opportunities (`U+200B`, dropped when painted by rtwk) where URLs
/// break beyond `LineBreaks::all()`: after `://` and after `?`.
fn breakable_url(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i..].starts_with("://") {
            out.push_str("://");
            i += 3;
            if i < bytes.len() && bytes[i] != b'/' {
                out.push('\u{200B}');
            }
            continue;
        }
        let Some(ch) = raw[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
        if ch == '?'
            && raw[i..]
                .chars()
                .next()
                .is_some_and(|next| !next.is_whitespace())
        {
            out.push('\u{200B}');
        }
    }
    out
}

/// Returns `text` with breakable URL opportunities inserted alongside the URL byte ranges in the
/// returned string and their complete unmodified destinations.
fn breakable_with_urls(text: &str) -> (String, Vec<(Range<usize>, String)>) {
    let raw_urls = web_url_ranges(text);
    if raw_urls.is_empty() {
        return (text.to_owned(), Vec::new());
    }
    let mut out = String::with_capacity(text.len() + raw_urls.len() * 4);
    let mut urls = Vec::with_capacity(raw_urls.len());
    let mut at = 0;
    for (range, dest) in raw_urls {
        out.push_str(&text[at..range.start]);
        let start = out.len();
        out.push_str(&breakable_url(&text[range.clone()]));
        let end = out.len();
        urls.push((start..end, dest));
        at = range.end;
    }
    out.push_str(&text[at..]);
    (out, urls)
}

/// Converts `text[slice]` into spans, attaching `.link(dest)` to every part inside a URL range.
fn spans_in_range(
    text: &str,
    slice: Range<usize>,
    urls: &[(Range<usize>, String)],
    style: &Style,
) -> Vec<Span> {
    if slice.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = slice.start;
    for (range, dest) in urls {
        if range.end <= slice.start {
            continue;
        }
        if range.start >= slice.end {
            break;
        }
        let lo = range.start.max(slice.start);
        let hi = range.end.min(slice.end);
        if lo > at {
            out.push(Span::styled(text[at..lo].to_owned(), style.clone()));
        }
        if hi > lo {
            out.push(Span::styled(
                text[lo..hi].to_owned(),
                style.clone().link(dest.as_str()),
            ));
        }
        at = hi;
    }
    if at < slice.end {
        out.push(Span::styled(text[at..slice.end].to_owned(), style.clone()));
    }
    out
}

fn rich_detail_text(text: &str, urls: &[(Range<usize>, String)], style: Style) -> AnyWidget {
    if urls.is_empty() {
        Text::new(text.to_owned())
            .style(style)
            .wrap(TextWrap::Word)
            .line_breaks(LineBreaks::all())
            .into()
    } else {
        let spans = spans_in_range(text, 0..text.len(), urls, &style);
        Text::rich(spans)
            .style(style)
            .wrap(TextWrap::Word)
            .line_breaks(LineBreaks::all())
            .into()
    }
}

/// Wraps `text` into byte ranges per line using `LineBreaks::all()`.
fn wrap_byte_ranges(seg: Measure, text: &str, width: usize) -> Vec<Range<usize>> {
    let width = i32::try_from(width.max(1)).unwrap_or(i32::MAX);
    let mut ranges = Vec::new();
    let mut offset = 0;
    for part in text.split('\n') {
        if part.is_empty() {
            ranges.push(offset..offset);
        } else {
            for (a, b) in break_lines_by(&seg, part, width, TextWrap::Word, LineBreaks::all()) {
                ranges.push((offset + a)..(offset + b));
            }
        }
        offset += part.len() + 1;
    }
    ranges
}

/// Trims `slice` of `text` to at most `max_width` cells on grapheme boundaries.
fn clip_range_to_width(
    seg: Measure,
    text: &str,
    slice: Range<usize>,
    max_width: usize,
) -> Range<usize> {
    let sub = &text[slice.clone()];
    if seg.width(sub) <= max_width {
        return slice;
    }
    let mut used = 0;
    let mut end = slice.start;
    for (g_start, g_end) in grapheme_boundaries(sub) {
        let w = seg.width(&sub[g_start..g_end]);
        if used + w > max_width {
            break;
        }
        used += w;
        end = slice.start + g_end;
    }
    slice.start..end
}
