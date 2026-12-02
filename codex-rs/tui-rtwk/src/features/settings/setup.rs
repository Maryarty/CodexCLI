//! The status-line and terminal-title setups (the oracle's
//! `MultiSelectPicker`: `bottom_pane/multi_select_picker.rs`, configured by
//! `status_line_setup.rs` and `title_setup.rs`): a title and subtitle, a
//! search line, checkable rows with a description column, arrows for what is
//! hidden, the preview of what the checked rows make and a key hint. In
//! Flutter it is a bottom sheet whose content is a `Column(min)` over a
//! `TextField` with a `TextEditingController` (wrapped in an `EditingKeys`
//! layer over `Shortcuts` + `Actions` for the list's keys: Space, the arrows),
//! a `ListView` (`shrink_wrap`) over a `ListController` with the cursor in a
//! `SelectionController` keyed by the item's id. What is checked and in which
//! order before Save is the sheet's draft (`SetupDraft`); what Enter saves is
//! the model's request (`Edit::SetupSaved`, ADR-013). The mouse (ADR-011): a
//! tap moves the cursor to a row, a tap on the row the cursor is on toggles
//! it; the wheel is the `ListView`'s own.

use std::rc::Rc;

use rtwk::controls::SelectionController;
use rtwk::editing::{EditingKeys, TextEditingController, TextField};
use rtwk::focus::{Actions, CallbackAction, Focus, FocusNode, Intent};
use rtwk::foundation::{ListenableBuilder, Listening};
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::{
    BoxConstraints, BoxWidget, Column, ConstrainedBox, CrossAxisAlignment, EdgeInsets, Expanded,
    MainAxisSize, Padding, Row, SizedBox, UNBOUNDED,
};
use rtwk::overlay::{Dialog, close_dialog};
use rtwk::provider::{read, select};
use rtwk::scroll::{ListController, ListView};
use rtwk::style::Style;
use rtwk::text::{Text, TextOverflow, TextWrap, segmenter_of};
use rtwk::{AnyWidget, Cx, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};

use crate::widgets::picker::list::normalize_paste;
use codex_tui_core::features::FeatureStates;
use codex_tui_core::features::settings::{
    CHOOSE_STATUSLINE_PROVIDER, CREATE_CUSTOM_STATUSLINE, Offer, Setup, SetupItem, SetupKind,
    USE_THEME_COLORS, Which,
};
use codex_tui_core::keymap::actions::{LIST_ACCEPT, LIST_CANCEL};

use super::draft::SetupDraft;
use super::keys::{
    SheetShortcuts, editing_move, editing_side, field_consumes, is_plain_space, keyed,
    normalized_press, space_combo,
};
use super::strings::{self, Strings};
use crate::app::theme::Tokens;
use crate::keymap::{keymap, pressed};
use crate::widgets::dots::dots_end;
use crate::widgets::session_list::{Move, page_rows, target};

/// Rows of the list shown at once (`MAX_POPUP_ROWS`).
const WINDOW: usize = 8;

/// One row of the list: an item (an index into `Setup::items`) or the rule
/// after an item with `section_break_after`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Item(usize),
    Break,
}

/// The rows a search leaves; the rule stays only above further rows
/// (`MultiSelectPicker::build_rows`).
fn entries(setup: &Setup, query: &str) -> Vec<Entry> {
    let visible = setup.visible(query);
    let mut rows = Vec::new();
    for (at, index) in visible.iter().enumerate() {
        rows.push(Entry::Item(*index));
        if setup.items[*index].section_break_after && at + 1 < visible.len() {
            rows.push(Entry::Break);
        }
    }
    rows
}

/// The key of a row in the cursor: the item's id; the rule has none.
fn key_of(setup: &Setup, row: Entry) -> String {
    match row {
        Entry::Item(index) => setup.items[index].id.clone(),
        Entry::Break => String::new(),
    }
}

/// The name a row shows: the colour preference and status-line provider actions have names of
/// their own, a skill its display name.
fn name_of<'a>(s: &'a Strings, item: &'a SetupItem) -> &'a str {
    if item.id == USE_THEME_COLORS {
        s.use_theme_colors
    } else if item.id == CHOOSE_STATUSLINE_PROVIDER {
        s.status_choose_provider
    } else if item.id == CREATE_CUSTOM_STATUSLINE {
        s.status_create_custom
    } else {
        item.name()
    }
}

/// The sheet of the setups: the status line, the title, the skills.
#[derive(Clone, Debug, PartialEq)]
pub struct SetupSheet {
    pub which: Which,
    /// The preview shows what the chat shows now (a command opened the sheet).
    pub live: bool,
}

/// Widget state: the controllers and the draft (R14).
pub struct SetupState {
    draft: SetupDraft,
    ready: bool,
    node: FocusNode,
    query: TextEditingController,
    last_query: Rc<str>,
    query_listening: Option<Listening>,
    cursor: SelectionController<String>,
    list: ListController,
}

/// What a key means to the list (the oracle's list keymap and `MultiSelectPicker::handle_key_event`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Move(Move),
    Toggle,
    Reorder(i32),
    Save,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SetupIntent(Act);
impl Intent for SetupIntent {}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Act(Act),
    /// The search text changed.
    Query,
    /// A tap on the row at an index.
    Row(usize),
}

impl StatefulWidget for SetupSheet {
    type State = SetupState;

    fn create_state(&self) -> SetupState {
        SetupState {
            draft: SetupDraft::default(),
            ready: false,
            node: FocusNode::new(),
            query: TextEditingController::new(""),
            last_query: Rc::from(""),
            query_listening: None,
            cursor: SelectionController::new(),
            list: ListController::new(),
        }
    }
}

impl_widget!(stateful eq SetupSheet);

fn offered_from(states: &FeatureStates, which: Which) -> Option<Setup> {
    match states.settings.offers.get(&which) {
        Some(Offer::Setup(setup)) => Some(super::items::filled(setup.clone())),
        _ => None,
    }
}

/// The setup the model offers, with the words of its items.
fn offered(cx: &mut Cx<'_, SetupState>, which: Which) -> Option<Setup> {
    select::<FeatureStates, Option<Setup>, _>(cx, move |states| offered_from(states, which))
}

impl SetupState {
    /// The row the cursor is on.
    fn at(&self, setup: &Setup, rows: &[Entry]) -> Option<usize> {
        let key = self.cursor.cursor()?;
        rows.iter()
            .position(|row| matches!(row, Entry::Item(_)) && key_of(setup, *row) == key)
    }

    /// Puts the cursor on the row at `at` and keeps it in view.
    fn put(&self, setup: &Setup, rows: &[Entry], at: usize) {
        let key = key_of(setup, rows[at]);
        self.cursor.select(key.clone());
        self.cursor.set_cursor(Some(key));
        self.list.ensure_index_visible(at);
    }

    /// The rows changed (the search): the cursor stays on its item when it
    /// is still there, else goes to the first row.
    fn settle(&self, setup: &Setup, rows: &[Entry]) {
        let keep = self.at(setup, rows);
        let first = rows.iter().position(|row| matches!(row, Entry::Item(_)));
        self.list.jump_to_index(0);
        if let Some(at) = keep.or(first) {
            self.put(setup, rows, at);
        } else {
            self.cursor.set_cursor(None);
        }
    }

    /// `offered` is the setup as the model has it, `setup` as the user left it.
    fn act(
        &mut self,
        act: Act,
        offered: &Setup,
        setup: &Setup,
        rows: &[Entry],
        cx: &mut Cx<'_, Self>,
    ) {
        let at = self.at(setup, rows);
        let id = at.map(|at| key_of(setup, rows[at]));
        match act {
            Act::Move(mv) => {
                let selectable = |row: usize| matches!(rows[row], Entry::Item(_));
                if let Some(to) = target(rows.len(), at, &selectable, mv, page_rows(&self.list)) {
                    self.put(setup, rows, to);
                }
            }
            Act::Toggle => self.toggle(offered, id, cx),
            Act::Reorder(delta) => {
                // Reordering is off while a search is typed, and for the
                // skills, which have no order.
                let ordered = setup.kind != SetupKind::Skills && self.query.text().is_empty();
                if let (Some(id), Some(at), true) = (id, at, ordered) {
                    self.draft.shift(offered, &id, delta);
                    if let Some(to) = at.checked_add_signed(delta.signum() as isize)
                        && to < rows.len()
                    {
                        self.list.ensure_index_visible(to);
                    }
                }
            }
            // Enter saves the order and the checks; on the skills it flips
            // the row under the cursor like Space (each flip is saved).
            Act::Save if setup.kind == SetupKind::Skills => self.toggle(offered, id, cx),
            Act::Save
                if at.is_some_and(|row| {
                    matches!(rows[row], Entry::Item(index) if setup.items[index].action)
                }) => {}
            Act::Save | Act::Close => {
                let edit = if act == Act::Save {
                    self.draft.save(offered)
                } else {
                    SetupDraft::cancel(offered)
                };
                super::request(cx, edit);
                close_dialog::<_, ()>(cx, None);
            }
        }
    }

    fn toggle(&mut self, offered: &Setup, id: Option<String>, cx: &mut Cx<'_, Self>) {
        if let Some(id) = id
            && let Some(edit) = self.draft.toggle(offered, &id)
        {
            super::request(cx, edit);
        }
    }
}

impl State for SetupState {
    type Widget = SetupSheet;
    type Msg = Msg;

    fn init_state(&mut self, _: &SetupSheet, cx: &mut Cx<'_, Self>) {
        self.query_listening = Some(Listening::new(cx, Rc::new(self.query.clone()), Msg::Query));
    }

    fn dispose(&mut self) {
        if let Some(listening) = self.query_listening.take() {
            listening.cancel();
        }
        self.node.dispose();
        self.query.dispose();
        self.cursor.dispose();
        self.list.dispose();
    }

    fn did_change_dependencies(&mut self, w: &SetupSheet, cx: &mut Cx<'_, Self>) {
        if let (Some(setup), false) = (offered(cx, w.which), self.ready) {
            self.ready = true;
            let rows = entries(&setup, "");
            self.settle(&setup, &rows);
        }
    }

    fn update(&mut self, msg: Msg, w: &SetupSheet, cx: &mut Cx<'_, Self>) -> Rebuild {
        if matches!(msg, Msg::Query)
            && let Some(listening) = &self.query_listening
        {
            listening.handled();
        }
        let Some(offered) = offered_from(&read::<FeatureStates, _>(cx), w.which) else {
            return Rebuild::No;
        };
        let setup = self.draft.view(&offered);
        match msg {
            Msg::Query => {
                let now = self.query.text();
                if now == self.last_query {
                    return Rebuild::No;
                }
                self.last_query = now;
                let rows = entries(&setup, &self.last_query);
                self.settle(&setup, &rows);
            }
            Msg::Act(act) => {
                if matches!(act, Act::Toggle | Act::Save | Act::Close)
                    && cx.key_repeat().is_repeat()
                {
                    return Rebuild::No;
                }
                let rows = entries(&setup, &self.query.text());
                self.act(act, &offered, &setup, &rows, cx);
            }
            Msg::Row(row) => {
                let rows = entries(&setup, &self.query.text());
                if self.at(&setup, &rows) == Some(row) {
                    self.act(Act::Toggle, &offered, &setup, &rows, cx);
                } else if matches!(rows.get(row), Some(Entry::Item(_))) {
                    self.put(&setup, &rows, row);
                }
            }
        }
        Rebuild::Yes
    }

    fn build(&self, w: &SetupSheet, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let s = strings::of(cx);
        let tokens = Tokens::of(cx);
        let seg = segmenter_of(cx);
        let keys = keymap(cx);
        let Some(offered) = offered(cx, w.which) else {
            return Dialog::bare(Text::new(String::new())).into();
        };
        let offered = if w.live {
            super::preview::live(cx, offered)
        } else {
            offered
        };
        let setup = Rc::new(self.draft.view(&offered));
        let (title, subtitle, placeholder, hint) = match setup.kind {
            SetupKind::StatusLine => (
                s.status_title,
                s.status_subtitle,
                s.status_search_placeholder,
                s.status_hint,
            ),
            SetupKind::Title => (
                s.title_setup_title,
                s.title_setup_subtitle,
                s.status_search_placeholder,
                s.status_hint,
            ),
            SetupKind::Skills => (
                s.skills_title,
                s.skills_subtitle,
                s.skills_search_placeholder,
                s.skills_hint,
            ),
        };
        let query_text = self.query.text();
        let rows = Rc::new(entries(&setup, &query_text));
        let listed = !rows.is_empty();
        let taps: Rc<Vec<_>> = Rc::new(
            (0..rows.len())
                .map(|row| cx.map(move |_: PointerEvent| Msg::Row(row)))
                .collect(),
        );
        let body: AnyWidget = if !listed {
            Text::line(format!("{}{}", s.indent, s.no_matches))
                .style(tokens.dim())
                .into()
        } else {
            // The name column is as wide as the widest name in view
            // (`ColumnWidthMode::AutoVisible`).
            let widths: Rc<Vec<usize>> = Rc::new(
                rows.iter()
                    .map(|row| match row {
                        Entry::Item(index) => {
                            let item = &setup.items[*index];
                            let w = seg.width(name_of(s, item));
                            if item.action {
                                w.saturating_sub(4)
                            } else {
                                w
                            }
                        }
                        // the rule counts as a name of its own width, less the check
                        // the names carry (`compute_desc_col`)
                        Entry::Break => seg.width(s.section_break).saturating_sub(4),
                    })
                    .collect(),
            );
            let watched = Rc::new(self.list.as_scroll_controller().clone());
            let (setup_rows, rows_for_list, tokens_rows, cursor_rows, list_rows) = (
                setup.clone(),
                rows.clone(),
                tokens.clone(),
                self.cursor.clone(),
                self.list.clone(),
            );
            let items = ListView::builder(rows.len(), move |at: usize| -> AnyWidget {
                let (setup, rows, tokens, widths, cursor, list, watched, tap) = (
                    setup_rows.clone(),
                    rows_for_list.clone(),
                    tokens_rows.clone(),
                    widths.clone(),
                    cursor_rows.clone(),
                    list_rows.clone(),
                    watched.clone(),
                    taps.get(at).cloned(),
                );
                let row: AnyWidget = ListenableBuilder::new(watched, move |_, _| {
                    let top = list
                        .try_position()
                        .ok()
                        .map_or(0, |pos| usize::try_from(pos.pixels().max(0)).unwrap_or(0));
                    let wide = widths.iter().skip(top).take(WINDOW).copied().max();
                    let wide = i32::try_from(wide.unwrap_or(0)).unwrap_or(0);
                    match rows[at] {
                        Entry::Break => Text::line(format!("{}{}", s.indent, s.section_break))
                            .style(tokens.dim())
                            .into(),
                        Entry::Item(index) => {
                            let (setup, cursor, tokens) =
                                (setup.clone(), cursor.clone(), tokens.clone());
                            ListenableBuilder::new(cursor.listenable(), move |_, _| {
                                item_row(s, &setup, index, wide, &cursor, &tokens)
                            })
                            .into()
                        }
                    }
                })
                .into();
                match tap {
                    Some(tap) => GestureDetector::new().on_tap(tap).child(row).into(),
                    None => row,
                }
            })
            .controller(self.list.clone())
            .item_extent(1)
            .shrink_wrap(true);
            let max_rows = i32::try_from(WINDOW).unwrap_or(8);
            let constrained =
                ConstrainedBox::new(BoxConstraints::new(0, UNBOUNDED, 0, max_rows), items);
            // The skills' list area leaves two blank rows beneath its items
            // (`rows_height`: the rows, at most eight, plus two); the others'
            // is as tall as its rows.
            if setup.kind == SetupKind::Skills {
                Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .child(constrained)
                    .child(SizedBox::new(None, Some(2), None))
                    .into()
            } else {
                constrained.into()
            }
        };
        let mark = |above: bool| -> AnyWidget {
            let list = self.list.clone();
            let watched = Rc::new(self.list.as_scroll_controller().clone());
            let style = tokens.dim();
            SizedBox::new(
                None,
                Some(1),
                Some(
                    ListenableBuilder::new(watched, move |_, _| {
                        let on = listed
                            && list.try_position().is_ok_and(|at| {
                                if above {
                                    at.pixels() > 0
                                } else {
                                    at.pixels() < at.max_scroll_extent()
                                }
                            });
                        let text = if on {
                            if above { s.more_above } else { s.more_below }
                        } else {
                            ""
                        };
                        Text::line(text).style(style.clone()).into()
                    })
                    .into(),
                ),
            )
            .into()
        };
        let query_paste = self.query.clone();
        let field = TextField::new()
            .controller(self.query.clone())
            .placeholder(placeholder)
            .focus_node(self.node.clone())
            .autofocus(true)
            .on_paste(move |text| {
                // Whitespace folds to one blank; nothing left: ignored
                // (`normalize_pasted_search_query`).
                if let Some(text) = normalize_paste(text) {
                    query_paste.insert(&text);
                }
                true
            });
        let edit_keys = keys.clone();
        let search_field = EditingKeys::new(
            move |_, key, kcx| {
                if !field_consumes(key) {
                    return false;
                }
                let effective = normalized_press(key);
                if is_plain_space(&effective) {
                    kcx.invoke(SetupIntent(Act::Toggle));
                    return true;
                }
                if let Some(mv) = editing_move(&edit_keys, &effective) {
                    kcx.invoke(SetupIntent(Act::Move(mv)));
                    return true;
                }
                if let Some(right) = editing_side(&edit_keys, &effective) {
                    kcx.invoke(SetupIntent(Act::Reorder(if right { 1 } else { -1 })));
                    return true;
                }
                if pressed(&edit_keys, LIST_ACCEPT, &effective) {
                    kcx.invoke(SetupIntent(Act::Save));
                    return true;
                }
                if pressed(&edit_keys, LIST_CANCEL, &effective) {
                    kcx.invoke(SetupIntent(Act::Close));
                    return true;
                }
                false
            },
            field,
        );
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(Text::new(String::new()))
            .child(Text::line(format!("{}{title}", s.indent)).style(tokens.bold()))
            .child(Padding::new(
                EdgeInsets::symmetric(2, 0),
                Text::new(subtitle.to_string())
                    .style(tokens.dim())
                    .wrap(TextWrap::Word),
            ))
            .child(Text::new(String::new()))
            .child(
                Row::new()
                    .child(SizedBox::new(Some(2), None, None))
                    .child(Expanded::new(1, search_field)),
            )
            .child(mark(true))
            .child(body)
            .child(mark(false));
        let thread = if w.live {
            super::preview::thread(cx)
        } else {
            None
        };
        let pull_request_link = if w.live && setup.kind == SetupKind::StatusLine {
            super::preview::pull_request_link(cx)
        } else {
            None
        };
        if let Some(preview) = super::preview::row(
            &setup,
            &tokens,
            thread,
            pull_request_link.as_deref(),
            s.indent,
        ) {
            column = column.child(preview);
        }
        let default_hint = if setup.kind == SetupKind::Skills {
            keyed(hint, &keys)
        } else {
            hint.to_owned()
        };
        let action_hint = keyed(s.popup_hint, &keys);
        let hint_widget = {
            let cursor = self.cursor.clone();
            let dim = tokens.dim();
            ListenableBuilder::new(cursor.listenable(), move |_, _| {
                let on_action = cursor.cursor().is_some_and(|id| {
                    setup
                        .items
                        .iter()
                        .any(|item| item.id == id && item.action)
                });
                let text = if on_action {
                    &action_hint
                } else {
                    &default_hint
                };
                Text::line(format!("{}{text}", s.indent))
                    .style(dim.clone())
                    .into()
            })
        };
        column = column.child(hint_widget);
        let dialog = Dialog::bare(BoxWidget::new().style(Style::new()).child(column));
        let focused = Focus::new(dialog).can_request_focus(false);
        let mut shortcuts = SheetShortcuts::new();
        shortcuts.push_oneshot(space_combo(), SetupIntent(Act::Toggle));
        shortcuts.push_moves(&keys, true, |mv| SetupIntent(Act::Move(mv)));
        shortcuts.push_sides(
            &keys,
            true,
            SetupIntent(Act::Reorder(-1)),
            SetupIntent(Act::Reorder(1)),
        );
        shortcuts.push_action(&keys, LIST_ACCEPT, SetupIntent(Act::Save));
        shortcuts.push_action(&keys, LIST_CANCEL, SetupIntent(Act::Close));
        Actions::new(shortcuts.wrap(focused))
            .action(CallbackAction::new(
                cx.map(|SetupIntent(act)| Msg::Act(act)),
            ))
            .into()
    }
}

/// A row of an item: the marker of the cursor, the check, the name in a
/// column of `wide` cells and the description to the edge, cut with `…`.
fn item_row(
    s: &'static Strings,
    setup: &Setup,
    index: usize,
    wide: i32,
    cursor: &SelectionController<String>,
    tokens: &Tokens,
) -> AnyWidget {
    let item = &setup.items[index];
    let on = cursor.cursor().as_ref() == Some(&item.id);
    if item.action {
        let lead = if on { s.cursor_marker } else { s.indent };
        let style = if on { tokens.selected() } else { Style::new() };
        return Text::line(format!("{lead}{}", name_of(s, item)))
            .style(style)
            .overflow(TextOverflow::Ellipsis)
            .into();
    }
    let lead = format!(
        "{}{}",
        if on { s.cursor_marker } else { s.indent },
        if item.enabled {
            s.check_on
        } else {
            s.check_off
        }
    );
    let description = if item.id == USE_THEME_COLORS {
        s.use_theme_colors_description
    } else {
        item.description.as_str()
    };
    let name_text = name_of(s, item).to_string();
    let selected = tokens.selected();
    let (lead_style, name_style, description) = if on {
        (
            selected.clone(),
            selected.clone(),
            dots_end(description.to_string(), selected),
        )
    } else {
        (
            Style::new(),
            Style::new(),
            dots_end(description.to_string(), tokens.dim()),
        )
    };
    // The name column is `wide` cells and a gap, but never more than the
    // row has after the check: a name longer than that is cut with `…` and
    // leaves no room for the description (`render_rows_single_line`).
    LayoutBuilder::new(move |cx, constraints| {
        let seg = segmenter_of(cx);
        let taken = i32::try_from(seg.width(&lead)).unwrap_or(0);
        let column = (wide + 2).min((constraints.max_width - taken).max(0));
        Row::new()
            .child(Text::line(lead.clone()).style(lead_style.clone()))
            .child(SizedBox::new(
                Some(column),
                Some(1),
                Some(
                    Text::line(name_text.clone())
                        .style(name_style.clone())
                        .overflow(TextOverflow::Ellipsis)
                        .into(),
                ),
            ))
            .child(Expanded::new(1, description.clone()))
            .into()
    })
    .into()
}
