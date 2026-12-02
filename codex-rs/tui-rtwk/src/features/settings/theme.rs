//! The syntax theme picker (the oracle's `ListSelectionView` configured by
//! `theme_picker.rs`: `build_theme_picker_params`): a title, a subtitle, a
//! search line, the themes with a `›` on the cursor row, a sample diff as
//! the preview (beside the rows when the sheet is wide, below them when it is
//! not) and a key hint. In Flutter it is a bottom sheet whose content is a
//! `LayoutBuilder` choosing between a `Row` (rows, preview) and a `Column`
//! (rows, preview) by the width it is given, over a `TextField` with a
//! `TextEditingController` (wrapped in an `EditingKeys` layer over
//! `Shortcuts` + `Actions` for the list's keys), a `ListView` (`shrink_wrap`)
//! over a `ListController` with the cursor in a `SelectionController` keyed
//! by the theme's name. The theme in force while the picker is open is the
//! model's (`Intent::SyntaxTheme` on every move of the cursor and on Esc,
//! which restores it; `Edit::ThemeSelected` keeps it, ADR-013).
//! The mouse (ADR-011, beyond the oracle): a tap moves the cursor to a row, a
//! tap on the row the cursor is on picks it; the wheel is the `ListView`'s.

use std::rc::Rc;

use rtwk::controls::SelectionController;
use rtwk::editing::{EditingKeys, TextEditingController, TextField};
use rtwk::focus::{Actions, CallbackAction, Focus, FocusNode, Intent};
use rtwk::foundation::{ListenableBuilder, Listening};
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::{
    Align, Alignment, BoxConstraints, BoxWidget, Column, ConstrainedBox, CrossAxisAlignment,
    EdgeInsets, Expanded, IntrinsicHeight, MainAxisSize, Padding, Row, SizedBox, UNBOUNDED,
};
use rtwk::overlay::{Dialog, close_dialog};
use rtwk::provider::{read, select};
use rtwk::scroll::{ListController, ListView};
use rtwk::style::{Attrs, Span, Style, TerminalBrightness};
use rtwk::text::{Text, TextAlign, TextWrap, segmenter_of};
use rtwk::{AnyWidget, LayoutBuilder};
use rtwk::{Cx, Rebuild, State, StatefulWidget, impl_widget};
use rtwk_rich::highlight::{Highlighter, SyntaxTheme, language_named};

use crate::widgets::picker::list::{SIDE_GAP, Side, SideWidth};
use codex_tui_core::features::FeatureStates;
use codex_tui_core::features::settings::{Edit, Intent as SettingsIntent, Offer, ThemePicker, Which};
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{LIST_ACCEPT, LIST_CANCEL};

use super::keys::{SheetShortcuts, editing_move, field_consumes, normalized_press};
use super::strings::{self, Change, PreviewRow, Strings};
use crate::app::theme::Tokens;
use crate::app::view::Hs;
use crate::features::{verb, verb_by};
use crate::keymap::{keymap, pressed};
use crate::widgets::session_list::{Move, page_rows, target};

/// Rows of the list shown at once (`MAX_POPUP_ROWS`).
const WINDOW: usize = 8;
/// The narrowest side panel that sits beside the rows
/// (`WIDE_PREVIEW_MIN_WIDTH`).
const WIDE_MIN: u16 = 44;
/// Cells the wide preview leaves free before its first column
/// (`WIDE_PREVIEW_LEFT_INSET`).
const WIDE_LEFT: i32 = 2;
/// Cells the sheet keeps free on either side of its content.
const INSET: u16 = 2;

/// The sheet of the theme picker.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeSheet;

/// Widget state: the controllers (R14).
pub struct ThemeState {
    ready: bool,
    node: FocusNode,
    query: TextEditingController,
    last_query: Rc<str>,
    query_listening: Option<Listening>,
    cursor: SelectionController<String>,
    list: ListController,
    /// The door to the app, kept: the unmounting element cannot read it (`dispose_with`).
    hs: Option<Rc<Hs>>,
    /// Esc, Enter or a pick has said which theme is in force: a sheet that leaves without it (a
    /// click on the barrier) restores the theme the picker opened on, as Esc does.
    settled: bool,
    /// Cached syntax highlighters for the wide and narrow preview snippets.
    wide_lexer: Option<Rc<Highlighter>>,
    narrow_lexer: Option<Rc<Highlighter>>,
}

/// What a key means to the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Move(Move),
    Pick,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ThemeIntent(Act);
impl Intent for ThemeIntent {}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Act(Act),
    /// The search text changed.
    Query,
    /// A tap on the row at an index.
    Row(usize),
}

impl StatefulWidget for ThemeSheet {
    type State = ThemeState;

    fn create_state(&self) -> ThemeState {
        ThemeState {
            ready: false,
            node: FocusNode::new(),
            query: TextEditingController::new(""),
            last_query: Rc::from(""),
            query_listening: None,
            cursor: SelectionController::new(),
            list: ListController::new(),
            hs: None,
            settled: false,
            wide_lexer: None,
            narrow_lexer: None,
        }
    }
}

impl_widget!(stateful eq ThemeSheet);

fn offered_picker_from(states: &FeatureStates) -> Option<ThemePicker> {
    match states.settings.offers.get(&Which::Theme) {
        Some(Offer::Theme(picker)) => Some(picker.clone()),
        _ => None,
    }
}

fn open_picker_with(offered: ThemePicker, terminal_bg: Option<u32>) -> ThemePicker {
    let in_force = offered
        .original
        .clone()
        .filter(|name| offered.themes.contains(name))
        .unwrap_or_else(|| adaptive_default(terminal_bg).to_owned());
    ThemePicker {
        original: Some(in_force),
        ..offered
    }
}

/// The picker the model offers, as the sheet draws it: the theme in force is the one the
/// config names when it is among the themes, else the terminal's default theme
/// (`build_theme_picker_params`: `effective_name`), so the cursor starts on it and the row says
/// "(current)".
fn open_picker(cx: &mut Cx<'_, ThemeState>) -> Option<ThemePicker> {
    let offered = offered_picker(cx)?;
    Some(open_picker_with(
        offered,
        TerminalBrightness::background_of(cx),
    ))
}

/// The picker as the model offers it: `original` is the theme the config names, if any.
fn offered_picker(cx: &mut Cx<'_, ThemeState>) -> Option<ThemePicker> {
    select::<FeatureStates, Option<ThemePicker>, _>(cx, offered_picker_from)
}

/// The theme a terminal gets when the config names none (`adaptive_default_theme_selection`):
/// catppuccin-mocha, catppuccin-latte when its background is light (luma above 128).
fn adaptive_default(terminal_bg: Option<u32>) -> &'static str {
    let light = terminal_bg.is_some_and(|rgb| {
        let [_, r, g, b] = rgb.to_be_bytes();
        0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) > 128.0
    });
    if light {
        "catppuccin-latte"
    } else {
        "catppuccin-mocha"
    }
}

fn preview_highlighter(rows: &[PreviewRow]) -> Highlighter {
    let source = rows
        .iter()
        .map(|row| row.code)
        .collect::<Vec<_>>()
        .join("\n");
    Highlighter::new(language_named("rust"), &source)
}

impl ThemeState {
    /// The row the cursor is on, as a position in `rows`.
    fn at(&self, picker: &ThemePicker, rows: &[usize]) -> Option<usize> {
        let key = self.cursor.cursor()?;
        rows.iter().position(|row| picker.themes[*row] == key)
    }

    /// Puts the cursor on the row at `at`, keeps it in view and, when the
    /// theme under it changed, shows that theme (`on_selection_changed`).
    fn put(&self, picker: &ThemePicker, rows: &[usize], at: usize, cx: &mut Cx<'_, Self>) {
        let name = picker.themes[rows[at]].clone();
        let moved = self.cursor.cursor().as_ref() != Some(&name);
        self.cursor.select(name.clone());
        self.cursor.set_cursor(Some(name.clone()));
        self.list.ensure_index_visible(at);
        if moved {
            verb(cx, SettingsIntent::SyntaxTheme(Some(name)));
        }
    }

    /// The rows changed (the search): the cursor stays on its theme when it
    /// is still there, else goes to the first row.
    fn settle(&self, picker: &ThemePicker, rows: &[usize], cx: &mut Cx<'_, Self>) {
        let keep = self.at(picker, rows);
        self.list.jump_to_index(0);
        if let Some(at) = keep.or((!rows.is_empty()).then_some(0)) {
            self.put(picker, rows, at, cx);
        } else {
            self.cursor.set_cursor(None);
        }
    }

    /// Esc: the theme in force is the one the picker opened on again (the config's, if it names
    /// one: none is the terminal's default).
    fn cancel(&mut self, cx: &mut Cx<'_, Self>) {
        self.settled = true;
        let original =
            offered_picker_from(&read::<FeatureStates, _>(cx)).and_then(|picker| picker.original);
        verb(cx, SettingsIntent::SyntaxTheme(original));
        close_dialog::<_, ()>(cx, None);
    }

    fn act(&mut self, act: Act, picker: &ThemePicker, rows: &[usize], cx: &mut Cx<'_, Self>) {
        let at = self.at(picker, rows);
        match act {
            Act::Move(mv) => {
                if let Some(to) = target(rows.len(), at, &|_| true, mv, page_rows(&self.list)) {
                    self.put(picker, rows, to, cx);
                }
            }
            // Enter with no row left cancels (`enter_with_no_matches_triggers_cancel_callback`).
            Act::Pick => match at {
                Some(at) => {
                    self.settled = true;
                    let theme = picker.themes[rows[at]].clone();
                    verb(cx, SettingsIntent::Request(Edit::ThemeSelected(theme)));
                    close_dialog::<_, ()>(cx, None);
                }
                None => self.cancel(cx),
            },
            Act::Close => self.cancel(cx),
        }
    }
}

impl State for ThemeState {
    type Widget = ThemeSheet;
    type Msg = Msg;

    fn init_state(&mut self, _: &ThemeSheet, cx: &mut Cx<'_, Self>) {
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

    /// The sheet left the tree without a decision (a click on the barrier): the preview is over,
    /// the theme in force is the config's again (`Intent::SyntaxTheme(None)`).
    fn dispose_with(&mut self, cx: &mut Cx<'_, Self>) {
        if !self.settled
            && let Some(hs) = &self.hs
        {
            verb_by(cx, hs, SettingsIntent::SyntaxTheme(None));
        }
        self.dispose();
    }

    fn did_change_dependencies(&mut self, _: &ThemeSheet, cx: &mut Cx<'_, Self>) {
        if self.hs.is_none() {
            self.hs = Some(read::<Hs, _>(cx));
        }
        if self.wide_lexer.is_none() {
            let s = strings::of(cx);
            self.wide_lexer = Some(Rc::new(preview_highlighter(&s.theme_wide)));
            self.narrow_lexer = Some(Rc::new(preview_highlighter(&s.theme_narrow)));
        }
        let picker = open_picker(cx);
        if let (Some(picker), false) = (&picker, self.ready) {
            self.ready = true;
            // The cursor starts on the theme in force, without a preview of it.
            let at = picker.initial();
            if let Some(name) = picker.themes.get(at) {
                self.cursor.select(name.clone());
                self.cursor.set_cursor(Some(name.clone()));
                self.list.ensure_index_visible(at);
            }
        }
    }

    fn update(&mut self, msg: Msg, _: &ThemeSheet, cx: &mut Cx<'_, Self>) -> Rebuild {
        if matches!(msg, Msg::Query)
            && let Some(listening) = &self.query_listening
        {
            listening.handled();
        }
        let Some(offered) = offered_picker_from(&read::<FeatureStates, _>(cx)) else {
            return Rebuild::No;
        };
        let background = cx
            .get_inherited::<TerminalBrightness, _>(|t| t.background)
            .flatten();
        let picker = open_picker_with(offered, background);
        match msg {
            Msg::Query => {
                let now = self.query.text();
                if now == self.last_query {
                    return Rebuild::No;
                }
                self.last_query = now;
                let rows = picker.visible(&self.last_query);
                self.settle(&picker, &rows, cx);
            }
            Msg::Act(act) => {
                if matches!(act, Act::Pick | Act::Close) && cx.key_repeat().is_repeat() {
                    return Rebuild::No;
                }
                let rows = picker.visible(&self.query.text());
                self.act(act, &picker, &rows, cx);
            }
            Msg::Row(row) => {
                let rows = picker.visible(&self.query.text());
                if self.at(&picker, &rows) == Some(row) {
                    self.act(Act::Pick, &picker, &rows, cx);
                } else if row < rows.len() {
                    self.put(&picker, &rows, row, cx);
                }
            }
        }
        Rebuild::Yes
    }

    fn build(&self, _: &ThemeSheet, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let s = strings::of(cx);
        let tokens = Tokens::of(cx);
        let seg = segmenter_of(cx);
        let keys = keymap(cx);
        let syntax = SyntaxTheme::of(cx);
        let Some(picker) = open_picker(cx) else {
            return Dialog::bare(Text::new(String::new())).into();
        };
        let picker = Rc::new(picker);
        let rows = Rc::new(picker.visible(&self.query.text()));
        let taps: Rc<Vec<_>> = Rc::new(
            (0..rows.len())
                .map(|row| cx.map(move |_: PointerEvent| Msg::Row(row)))
                .collect(),
        );
        let wide_lexer = self
            .wide_lexer
            .clone()
            .unwrap_or_else(|| Rc::new(preview_highlighter(&s.theme_wide)));
        let narrow_lexer = self
            .narrow_lexer
            .clone()
            .unwrap_or_else(|| Rc::new(preview_highlighter(&s.theme_narrow)));
        let side = Side {
            width: SideWidth::Half,
            min_width: WIDE_MIN,
            ..Side::default()
        };
        let sheet = {
            let (tokens, query, cursor, list, node, edit_keys) = (
                tokens.clone(),
                self.query.clone(),
                self.cursor.clone(),
                self.list.clone(),
                self.node.clone(),
                keys.clone(),
            );
            LayoutBuilder::new(move |_, constraints| {
                let width = u16::try_from(constraints.max_width.max(0)).unwrap_or(u16::MAX);
                let content = width.saturating_sub(2 * INSET);
                let beside = side.beside(content);
                // The subtitle names the directory of the custom themes when
                // that fits above the rows (`theme_picker_subtitle`).
                let room = match beside {
                    Some(preview) => content.saturating_sub(SIDE_GAP + preview),
                    None => content,
                };
                let subtitle = picker
                    .themes_dir
                    .as_deref()
                    .filter(|dir| dir.starts_with('~'))
                    .map(|dir| s.custom_dir(dir).to_string())
                    .filter(|text| seg.width(text) <= usize::from(room))
                    .unwrap_or_else(|| s.theme_subtitle.to_string());
                let body = header_and_rows(
                    s,
                    &tokens,
                    &subtitle,
                    &picker,
                    &rows,
                    &query,
                    &cursor,
                    &list,
                    &node,
                    &edit_keys,
                    &taps,
                );
                match beside {
                    Some(preview) => IntrinsicHeight::new(
                        Row::new()
                            .cross_axis_alignment(CrossAxisAlignment::Stretch)
                            .child(Expanded::new(1, body))
                            .child(SizedBox::new(Some(i32::from(SIDE_GAP)), None, None))
                            .child(SizedBox::new(
                                Some(i32::from(preview)),
                                None,
                                Some(
                                    Align::new(
                                        Alignment::CENTER_LEFT,
                                        wide_preview(s, &tokens, &syntax, &wide_lexer),
                                    )
                                    .into(),
                                ),
                            ))
                            .child(SizedBox::new(Some(i32::from(INSET)), None, None)),
                    )
                    .into(),
                    None => Column::new()
                        .main_axis_size(MainAxisSize::Min)
                        .cross_axis_alignment(CrossAxisAlignment::Stretch)
                        .child(body)
                        .child(Text::new(String::new()))
                        .child(Padding::new(
                            EdgeInsets::only(i32::from(INSET), 0, 0, 0),
                            narrow_preview(s, &tokens, &syntax, &narrow_lexer),
                        ))
                        .into(),
                }
            })
        };
        let column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            // the panel's padding row: the preview centres below it, in the content area
            .child(Text::new(String::new()))
            .child(sheet)
            .child(Text::line(format!("{}{}", s.indent, s.popup_hint)).style(tokens.dim()));
        let dialog = Dialog::bare(BoxWidget::new().style(Style::new()).child(column));
        let focused = Focus::new(dialog).can_request_focus(false);
        let mut shortcuts = SheetShortcuts::new();
        shortcuts.push_moves(&keys, true, |mv| ThemeIntent(Act::Move(mv)));
        shortcuts.push_action(&keys, LIST_ACCEPT, ThemeIntent(Act::Pick));
        shortcuts.push_action(&keys, LIST_CANCEL, ThemeIntent(Act::Close));
        Actions::new(shortcuts.wrap(focused))
            .action(CallbackAction::new(
                cx.map(|ThemeIntent(act)| Msg::Act(act)),
            ))
            .into()
    }
}

/// The title, the subtitle, the search line and the rows between their marks.
#[allow(clippy::too_many_arguments)]
fn header_and_rows(
    s: &'static Strings,
    tokens: &Tokens,
    subtitle: &str,
    picker: &Rc<ThemePicker>,
    rows: &Rc<Vec<usize>>,
    query: &TextEditingController,
    cursor: &SelectionController<String>,
    list: &ListController,
    node: &FocusNode,
    keys: &Rc<Keymap>,
    taps: &Rc<Vec<rtwk::Handler<PointerEvent>>>,
) -> AnyWidget {
    let listed = !rows.is_empty();
    let rows_view: AnyWidget = if !listed {
        Text::line(s.no_matches.to_string())
            .style(tokens.dim().attrs(Attrs::ITALIC))
            .into()
    } else {
        let (picker, rows, tokens, cursor, taps) = (
            picker.clone(),
            rows.clone(),
            tokens.clone(),
            cursor.clone(),
            taps.clone(),
        );
        let items = ListView::builder(rows.len(), move |at: usize| -> AnyWidget {
            let index = rows[at];
            let (picker, cursor, tokens, tap) = (
                picker.clone(),
                cursor.clone(),
                tokens.clone(),
                taps.get(at).cloned(),
            );
            ListenableBuilder::new(cursor.listenable(), move |_, _| {
                let row = theme_row(s, &picker, index, &cursor, &tokens);
                match &tap {
                    Some(tap) => GestureDetector::new().on_tap(tap.clone()).child(row).into(),
                    None => row,
                }
            })
            .into()
        })
        .controller(list.clone())
        .item_extent(1)
        .shrink_wrap(true);
        let max_rows = i32::try_from(WINDOW).unwrap_or(8);
        ConstrainedBox::new(BoxConstraints::new(0, UNBOUNDED, 0, max_rows), items).into()
    };
    let mark = |above: bool| -> AnyWidget {
        let list = list.clone();
        let watched = Rc::new(list.as_scroll_controller().clone());
        let style = tokens.accent();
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
    let edit_keys = keys.clone();
    let search_field = EditingKeys::new(
        move |_, key, kcx| {
            if !field_consumes(key) {
                return false;
            }
            let effective = normalized_press(key);
            if let Some(mv) = editing_move(&edit_keys, &effective) {
                kcx.invoke(ThemeIntent(Act::Move(mv)));
                return true;
            }
            if pressed(&edit_keys, LIST_ACCEPT, &effective) {
                kcx.invoke(ThemeIntent(Act::Pick));
                return true;
            }
            if pressed(&edit_keys, LIST_CANCEL, &effective) {
                kcx.invoke(ThemeIntent(Act::Close));
                return true;
            }
            false
        },
        TextField::new()
            .controller(query.clone())
            .placeholder(s.theme_search_placeholder)
            .focus_node(node.clone())
            .autofocus(true),
    );
    Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(Text::line(format!("{}{}", s.indent, s.theme_title)).style(tokens.bold()))
        .child(Text::line(format!("{}{subtitle}", s.indent)).style(tokens.dim()))
        .child(Text::new(String::new()))
        .child(
            Row::new()
                .child(SizedBox::new(Some(2), None, None))
                .child(Expanded::new(1, search_field)),
        )
        .child(mark(true))
        .child(rows_view)
        .child(mark(false))
        .into()
}

/// A row of a theme: the marker of the cursor, the name, "(custom)" for the
/// user's own files and "(current)" for the theme in force.
fn theme_row(
    s: &'static Strings,
    picker: &ThemePicker,
    index: usize,
    cursor: &SelectionController<String>,
    tokens: &Tokens,
) -> AnyWidget {
    let name = &picker.themes[index];
    let on = cursor.cursor().as_ref() == Some(name);
    let current = picker.original.as_deref() == Some(name.as_str());
    let text = format!(
        "{}{}{}{}",
        if on { s.cursor_marker } else { s.indent },
        name,
        if picker.is_custom(name) {
            s.theme_custom_mark
        } else {
            ""
        },
        if current { s.current_marker } else { "" },
    );
    let style = if on {
        tokens.accent().attrs(Attrs::BOLD)
    } else {
        Style::new()
    };
    Text::line(text).style(style).into()
}

/// The wide preview: all its lines, left inset 2, centred by the caller.
fn wide_preview(
    s: &'static Strings,
    tokens: &Tokens,
    syntax: &SyntaxTheme,
    lexer: &Highlighter,
) -> AnyWidget {
    let rows = s.theme_wide;
    let lines = diff_lines(s, &rows, tokens, syntax, lexer);
    Padding::new(EdgeInsets::only(WIDE_LEFT, 0, 0, 0), lines).into()
}

/// The narrow preview below the rows: the four lines of the compact sample.
fn narrow_preview(
    s: &'static Strings,
    tokens: &Tokens,
    syntax: &SyntaxTheme,
    lexer: &Highlighter,
) -> AnyWidget {
    let rows = s.theme_narrow;
    diff_lines(s, &rows, tokens, syntax, lexer)
}

/// The sample diff: the number column aligned right, the sign, the code
/// highlighted as Rust (`render_preview`).
fn diff_lines(
    s: &'static Strings,
    rows: &[PreviewRow],
    tokens: &Tokens,
    syntax: &SyntaxTheme,
    lexer: &Highlighter,
) -> AnyWidget {
    let gutter = rows.iter().map(|row| row.no.len()).max().unwrap_or(1);
    let mut column = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch);
    for (index, row) in rows.iter().enumerate() {
        let (sign, sign_style) = match row.change {
            Change::Added => ("+", tokens.success()),
            Change::Removed => ("-", tokens.error()),
            Change::Context => (" ", Style::new()),
        };
        let body: Vec<Span> = syntax
            .spans(row.code, lexer.tokens(index))
            .into_iter()
            .map(|span| Span::styled(span.text, span.style))
            .collect();
        let body = if body.is_empty() {
            vec![Span::styled(row.code.to_string(), sign_style.clone())]
        } else {
            body
        };
        let fixed = |columns: usize, child: AnyWidget| {
            SizedBox::new(Some(i32::try_from(columns).unwrap_or(1)), None, Some(child))
        };
        column = column.child(
            Row::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(fixed(
                    gutter,
                    Text::new(row.no.to_string())
                        .style(tokens.dim())
                        .text_align(TextAlign::Right)
                        .into(),
                ))
                .child(fixed(
                    2,
                    Text::rich(vec![
                        Span::new(s.diff_gutter.to_string()),
                        Span::styled(sign.to_string(), sign_style),
                    ])
                    .into(),
                ))
                .child(Expanded::new(1, Text::rich(body).wrap(TextWrap::None))),
        );
    }
    column.into()
}
