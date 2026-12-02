//! The /config panel (the oracle's `config_panel/`: `mod.rs`, `input.rs`, `render.rs`): a tab
//! strip of five groups over the rows of the catalogue, each a name, a value and a description,
//! with a search line (`TextField` + `TextEditingController`) that lists every group's matches.
//! In Flutter it is a bottom sheet with a `TabBar` over a `Column` of tappable rows,
//! `Shortcuts` + `Actions` above the sheet's `Focus`, and an `EditingKeys` layer around the search
//! `TextField`. What the group, the cursor and the search text are is the sheet's (`ConfigState`);
//! holds is the model's (`ConfigPanel`, ADR-013): a switch asks `Edit::Toggled`, a choice
//! `Edit::Chosen`, the test `Edit::TestNotification`.
//! The mouse (ADR-011, beyond the oracle): a tap puts the cursor on a row, a second tap does
//! what Enter does; a tap on a tab selects the group.

mod editors;

use std::rc::Rc;

use rtwk::Handler;
use rtwk::controls::SelectionController;
use rtwk::editing::{EditingKeys, TextEditingController, TextField};
use rtwk::focus::{Actions, CallbackAction, Focus, FocusNode, Intent, KeyCombo};
use rtwk::foundation::{ListenableBuilder, Listening};
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisSize, Padding, Row,
    SizedBox,
};
use rtwk::overlay::{Dialog, close_dialog};
use rtwk::provider::{read, select};
use rtwk::style::Style;
use rtwk::text::{Text, TextWrap, segmenter_of};
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::features::FeatureStates;
use codex_tui_core::features::settings::{
    ConfigPanel, Edit, Offer, PanelNotice, Section, SettingId, Value, Which,
};
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{LIST_ACCEPT, LIST_CANCEL};

use super::keys::{
    SheetShortcuts, ctrl_c_combo, editing_move, editing_side, field_consumes, normalized_press,
};
use super::strings::{self, Strings};
use crate::app::theme::Tokens;
use crate::keymap::{keymap, pressed};
use crate::widgets::dots::dots_end;
use crate::widgets::session_list::{Move, target};
use crate::widgets::tab_strip::Tabs;

pub use editors::Editor;

/// The sheet of the configuration panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConfigSheet;

/// Widget state: the group, the cursor and the search text, and the editor on top.
pub struct ConfigState {
    node: FocusNode,
    section: usize,
    cursor: SelectionController<usize>,
    searching: bool,
    query: TextEditingController,
    last_query: Rc<str>,
    query_listening: Option<Listening>,
    /// The editor of a row that is up in place of the list.
    editor: Option<Editor>,
    /// The row of the editor's list the cursor is on.
    pick: SelectionController<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Move(Move),
    Group(bool),
    Accept,
    Close,
    Search,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConfigIntent(Act);
impl Intent for ConfigIntent {}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Act(Act),
    /// The search text changed.
    Query,
    /// A tap on a row (of the list or of the editor).
    Row(usize),
    Tab(usize),
}

impl StatefulWidget for ConfigSheet {
    type State = ConfigState;

    fn create_state(&self) -> ConfigState {
        ConfigState {
            node: FocusNode::new(),
            section: 0,
            cursor: SelectionController::new(),
            searching: false,
            query: TextEditingController::new(""),
            last_query: Rc::from(""),
            query_listening: None,
            editor: None,
            pick: SelectionController::new(),
        }
    }
}

impl_widget!(stateful eq ConfigSheet);

fn offered_from(states: &FeatureStates) -> Option<ConfigPanel> {
    match states.settings.offers.get(&Which::Config) {
        Some(Offer::Config(panel)) => Some(panel.clone()),
        _ => None,
    }
}

fn offered(cx: &mut Cx<'_, ConfigState>) -> Option<ConfigPanel> {
    select::<FeatureStates, Option<ConfigPanel>, _>(cx, offered_from)
}

impl ConfigState {
    fn put(controller: &SelectionController<usize>, at: usize) {
        controller.select(at);
        controller.set_cursor(Some(at));
    }

    fn visible(&self, panel: &ConfigPanel) -> Vec<usize> {
        panel.visible(Section::ALL[self.section], &self.query.text())
    }

    /// The row Enter acts on: the model's request, or the dialog it opens.
    fn accept(&mut self, panel: &ConfigPanel, cx: &mut Cx<'_, Self>) {
        let rows = self.visible(panel);
        let at = self.cursor.cursor().unwrap_or(0);
        let Some(row) = rows.get(at).map(|at| &panel.rows[*at]) else {
            return;
        };
        match (&row.value, row.id) {
            (Value::Toggle(on), id) => super::request(cx, Edit::Toggled(id, !on)),
            (Value::Test, _) => super::request(cx, Edit::TestNotification),
            (Value::Unavailable, _) => {}
            (_, SettingId::Effects) => self.edit(Editor::Effects),
            (_, id) if crate::features::opens_setting(id) => {
                close_dialog::<_, ()>(cx, None);
                crate::features::open_setting(cx, id);
            }
            (_, id) => match editors::dialog_of(id) {
                Some(which) => {
                    close_dialog::<_, ()>(cx, None);
                    super::open(
                        cx,
                        super::Args {
                            which,
                            inspect: false,
                        },
                    );
                }
                None if editors::is_choice(id) => self.edit(Editor::Choice(id)),
                None => {}
            },
        }
    }

    fn edit(&mut self, editor: Editor) {
        self.editor = Some(editor);
        Self::put(&self.pick, 0);
    }

    fn act(&mut self, act: Act, panel: &ConfigPanel, cx: &mut Cx<'_, Self>) {
        if let Some(editor) = self.editor {
            self.act_editor(editor, act, panel, cx);
            return;
        }
        let rows = self.visible(panel);
        match act {
            Act::Move(mv) => {
                if let Some(to) = target(
                    rows.len(),
                    self.cursor.cursor(),
                    &|_| true,
                    mv,
                    rows.len(),
                ) {
                    Self::put(&self.cursor, to);
                }
            }
            Act::Group(next) if self.query.text().is_empty() => {
                let count = Section::ALL.len();
                self.section = (self.section + if next { 1 } else { count - 1 }) % count;
                Self::put(&self.cursor, 0);
            }
            Act::Group(_) => {}
            Act::Accept => self.accept(panel, cx),
            // Esc clears the search first, then closes (`esc clear search/close`).
            Act::Close if self.searching || !self.query.text().is_empty() => {
                self.searching = false;
                self.last_query = Rc::from("");
                self.query.set_text("");
                Self::put(&self.cursor, 0);
            }
            Act::Close => close_dialog::<_, ()>(cx, None),
            Act::Search => self.searching = true,
        }
    }
}

impl State for ConfigState {
    type Widget = ConfigSheet;
    type Msg = Msg;

    fn init_state(&mut self, _: &ConfigSheet, cx: &mut Cx<'_, Self>) {
        Self::put(&self.cursor, 0);
        Self::put(&self.pick, 0);
        self.query_listening = Some(Listening::new(cx, Rc::new(self.query.clone()), Msg::Query));
    }

    fn dispose(&mut self) {
        if let Some(listening) = self.query_listening.take() {
            listening.cancel();
        }
        self.node.dispose();
        self.query.dispose();
        self.cursor.dispose();
        self.pick.dispose();
    }

    fn update(&mut self, msg: Msg, _: &ConfigSheet, cx: &mut Cx<'_, Self>) -> Rebuild {
        if matches!(msg, Msg::Query)
            && let Some(listening) = &self.query_listening
        {
            listening.handled();
        }
        let Some(panel) = offered_from(&read::<FeatureStates, _>(cx)) else {
            return Rebuild::No;
        };
        match msg {
            Msg::Query => {
                let now = self.query.text();
                if now == self.last_query {
                    return Rebuild::No;
                }
                self.last_query = now;
                Self::put(&self.cursor, 0);
            }
            Msg::Act(act) => {
                if matches!(act, Act::Accept | Act::Close | Act::Search)
                    && cx.key_repeat().is_repeat()
                {
                    return Rebuild::No;
                }
                self.act(act, &panel, cx);
            }
            Msg::Tab(index) if self.editor.is_none() && index < Section::ALL.len() => {
                self.section = index;
                Self::put(&self.cursor, 0);
            }
            Msg::Tab(_) => {}
            Msg::Row(row) => {
                let controller = if self.editor.is_some() {
                    self.pick.clone()
                } else {
                    self.cursor.clone()
                };
                if controller.cursor() == Some(row) {
                    self.act(Act::Accept, &panel, cx);
                } else {
                    Self::put(&controller, row);
                }
            }
        }
        Rebuild::Yes
    }

    fn build(&self, _: &ConfigSheet, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let s = strings::of(cx);
        let tokens = Tokens::of(cx);
        let keys = keymap(cx);
        let Some(panel) = offered(cx) else {
            return Dialog::bare(Text::new(String::new())).into();
        };
        let searching = self.editor.is_none() && (self.searching || !self.query.text().is_empty());
        let body = match self.editor {
            Some(editor) => self.editor_body(editor, &panel, s, &tokens, cx),
            None => self.list_body(&panel, s, &tokens, &keys, searching, cx),
        };
        let surface = tokens.prompt_surface(cx, false);
        let dialog = Dialog::bare(BoxWidget::new().style(surface).child(body));
        let focused: AnyWidget = if searching {
            Focus::new(dialog).can_request_focus(false).into()
        } else {
            Focus::new(dialog)
                .focus_node(self.node.clone())
                .autofocus()
                .into()
        };
        let mut shortcuts = SheetShortcuts::new();
        shortcuts.push_oneshot(ctrl_c_combo(), ConfigIntent(Act::Close));
        if self.editor.is_none() && !searching {
            shortcuts.push_oneshot(KeyCombo::char('/'), ConfigIntent(Act::Search));
        }
        shortcuts.push_moves(&keys, searching, |mv| ConfigIntent(Act::Move(mv)));
        if self.editor.is_none() {
            shortcuts.push_sides(
                &keys,
                searching,
                ConfigIntent(Act::Group(false)),
                ConfigIntent(Act::Group(true)),
            );
        }
        shortcuts.push_action(&keys, LIST_ACCEPT, ConfigIntent(Act::Accept));
        shortcuts.push_action(&keys, LIST_CANCEL, ConfigIntent(Act::Close));
        Actions::new(shortcuts.wrap(focused))
            .action(CallbackAction::new(
                cx.map(|ConfigIntent(act)| Msg::Act(act)),
            ))
            .into()
    }
}

/// The words of the value column.
fn value_text(s: &Strings, value: &Value) -> String {
    match value {
        Value::Toggle(true) => s.value_on.to_string(),
        Value::Toggle(false) => s.value_off.to_string(),
        Value::Choice(label) => s.choice(label).to_string(),
        Value::Configure => s.value_configure.to_string(),
        Value::Test => s.value_test.to_string(),
        Value::Unavailable => s.value_unavailable.to_string(),
    }
}

fn notice_text(s: &Strings, notice: &PanelNotice) -> String {
    match notice {
        PanelNotice::CouldNotSave(error) => s.could_not_save(error).to_string(),
        PanelNotice::AppliesToNewComposers => s.notice_new_composers.to_string(),
        PanelNotice::TestScheduled => s.notice_test_scheduled.to_string(),
        PanelNotice::TestAlreadyScheduled => s.notice_test_already.to_string(),
    }
}

impl ConfigState {
    fn list_body(
        &self,
        panel: &ConfigPanel,
        s: &'static Strings,
        tokens: &Tokens,
        keys: &Rc<Keymap>,
        searching: bool,
        cx: &mut Cx<'_, Self>,
    ) -> AnyWidget {
        let seg = segmenter_of(cx);
        let marks = crate::widgets::picker::strings::of(cx);
        let gutter = EdgeInsets::symmetric(2, 0);
        let blank = || Text::new(String::new());
        let rows = Rc::new(self.visible(panel));
        // The columns are as wide as the widest of every group's rows.
        let name_wide = panel
            .rows
            .iter()
            .map(|row| seg.width(&row.label))
            .max()
            .unwrap_or(0);
        let value_wide = panel
            .rows
            .iter()
            .map(|row| seg.width(&value_text(s, &row.value)))
            .max()
            .unwrap_or(0)
            .max(
                editors::choice_labels()
                    .map(|label| seg.width(&s.choice(&label).to_string()))
                    .max()
                    .unwrap_or(0),
            );
        let taps: Rc<Vec<Handler<PointerEvent>>> = Rc::new(
            (0..rows.len())
                .map(|index| cx.map(move |_: PointerEvent| Msg::Row(index)))
                .collect(),
        );
        let panel_rc = Rc::new(panel.clone());
        let list = {
            let (panel, rows, cursor, tokens) = (
                panel_rc.clone(),
                rows.clone(),
                self.cursor.clone(),
                tokens.clone(),
            );
            ListenableBuilder::new(cursor.listenable(), move |_, _| {
                let current = cursor.cursor().unwrap_or(0);
                let mut col = Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch);
                for (index, at) in rows.iter().enumerate() {
                    let row = &panel.rows[*at];
                    let on = index == current;
                    let (name_style, value_style, description_style) = if on {
                        (tokens.selected(), tokens.selected(), tokens.selected())
                    } else if matches!(row.value, Value::Unavailable) {
                        (tokens.dim(), tokens.dim(), tokens.dim())
                    } else {
                        (Style::new(), Style::new(), tokens.dim())
                    };
                    let marker = if on { s.cursor_marker } else { s.indent };
                    let description = if searching {
                        s.search_desc(
                            s.config_groups[Section::ALL
                                .iter()
                                .position(|section| *section == row.section)
                                .unwrap_or(0)],
                            row.description.as_str(),
                        )
                        .to_string()
                    } else {
                        row.description.clone()
                    };
                    let line = Row::new()
                        .child(SizedBox::new(
                            Some(i32::try_from(name_wide + 4).unwrap_or(0)),
                            Some(1),
                            Some(dots_end(format!("{marker}{}", row.label), name_style)),
                        ))
                        .child(SizedBox::new(
                            Some(i32::try_from(value_wide + 2).unwrap_or(0)),
                            Some(1),
                            Some(dots_end(value_text(s, &row.value), value_style)),
                        ))
                        .child(Expanded::new(1, dots_end(description, description_style)));
                    col = match taps.get(index) {
                        Some(tap) => col.child(GestureDetector::new().on_tap(tap.clone()).child(line)),
                        None => col.child(line),
                    };
                }
                if rows.is_empty() {
                    col = col.child(
                        Text::line(format!("{}{}", s.indent, s.no_matches)).style(tokens.dim()),
                    );
                }
                col.into()
            })
        };

        let labels: Rc<[String]> = s.config_groups.iter().map(|g| (*g).to_string()).collect();
        let tab_taps = (0..labels.len())
            .map(|index| cx.map(move |_: PointerEvent| Msg::Tab(index)))
            .collect();
        let tabs = Tabs {
            labels,
            active: if searching { usize::MAX } else { self.section },
            marks: (marks.tab_left, marks.tab_right),
            styles: (tokens.selected(), Style::new()),
            taps: tab_taps,
        };
        let hint_widget = {
            let (panel, rows, cursor, dim) = (panel_rc, rows, self.cursor.clone(), tokens.dim());
            ListenableBuilder::new(cursor.listenable(), move |_, _| {
                let at = cursor.cursor().unwrap_or(0);
                let hint = hint_of(s, &panel, rows.get(at).map(|i| &panel.rows[*i]), searching);
                Padding::new(
                    gutter,
                    Text::new(hint.to_string())
                        .style(dim.clone())
                        .wrap(TextWrap::Word),
                )
                .into()
            })
        };
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(blank())
            .child(Text::line(format!("{}{}", s.indent, s.config_title)).style(tokens.bold()))
            .child(Padding::new(
                gutter,
                Text::new(
                    panel
                        .notice
                        .as_ref()
                        .map_or_else(|| s.config_subtitle.to_string(), |n| notice_text(s, n)),
                )
                .style(tokens.dim())
                .wrap(TextWrap::Word),
            ))
            .child(blank())
            .child(Padding::new(EdgeInsets::symmetric(2, 0), tabs.widget()))
            .child(blank());
        if searching {
            let edit_keys = keys.clone();
            let field = TextField::new()
                .controller(self.query.clone())
                .focus_node(self.node.clone())
                .autofocus(true);
            let guarded = EditingKeys::new(
                move |controller, key, kcx| {
                    if !field_consumes(key) {
                        return false;
                    }
                    let effective = normalized_press(key);
                    if ctrl_c_combo().accepts_press(&effective) {
                        kcx.invoke(ConfigIntent(Act::Close));
                        return true;
                    }
                    if let Some(mv) = editing_move(&edit_keys, &effective) {
                        kcx.invoke(ConfigIntent(Act::Move(mv)));
                        return true;
                    }
                    if controller.text().is_empty()
                        && let Some(right) = editing_side(&edit_keys, &effective)
                    {
                        kcx.invoke(ConfigIntent(Act::Group(right)));
                        return true;
                    }
                    if pressed(&edit_keys, LIST_ACCEPT, &effective) {
                        kcx.invoke(ConfigIntent(Act::Accept));
                        return true;
                    }
                    if pressed(&edit_keys, LIST_CANCEL, &effective) {
                        kcx.invoke(ConfigIntent(Act::Close));
                        return true;
                    }
                    false
                },
                field,
            );
            column = column
                .child(
                    Row::new()
                        .child(Text::line(s.indent_search()))
                        .child(Expanded::new(1, guarded)),
                )
                .child(blank());
        }
        column.child(list).child(blank()).child(hint_widget).into()
    }
}

/// The footer for the row the cursor is on (`render.rs`: the hint names what Enter does).
fn hint_of(
    s: &Strings,
    _panel: &ConfigPanel,
    row: Option<&codex_tui_core::features::settings::Row>,
    searching: bool,
) -> &'static str {
    let kind = row.map(|row| &row.value);
    match (searching, kind) {
        (false, Some(Value::Toggle(_))) => s.config_hint_toggle,
        (false, Some(Value::Test)) => s.config_hint_test,
        (false, Some(Value::Choice(_) | Value::Configure)) => s.config_hint_open,
        (false, _) => s.config_hint_plain,
        (true, Some(Value::Toggle(_))) => s.config_search_hint_toggle,
        (true, Some(Value::Test)) => s.config_search_hint_test,
        (true, Some(Value::Choice(_) | Value::Configure)) => s.config_search_hint_open,
        (true, _) => s.config_search_hint_plain,
    }
}

impl Strings {
    /// The search line's lead: two blanks and the prompt.
    fn indent_search(&self) -> String {
        format!("{}{}", self.indent, self.config_search_line)
    }
}
