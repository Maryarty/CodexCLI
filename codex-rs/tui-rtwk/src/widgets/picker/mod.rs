//! The picker (the oracle's `ListSelectionView`): a title
//! and subtitle, tabs, a search line, the rows with arrows for what is
//! hidden, a footer note and hint. In Flutter it is the content of a
//! `showModalBottomSheet`: a `Column(min)` with a tab strip over a
//! `TabController`, a `TextField` over a `TextEditingController`, and a
//! `ListView` over a `ScrollController` with the cursor in a
//! `SelectionController`. It is props-driven (R14 allows props): the opener
//! hands it the `List` and a `Handler<Event>`; what the user picks goes back as
//! an `Event` with an id, the opener turns it into an intent (ADR-003: the
//! picker keeps no copy of app state, only the controllers: cursor, scroll,
//! tab and query).
//! The controllers are the only holders: the sheet has no window of its own
//! (no first row, no `top`), no index shadowing the tab controller's, and
//! reads the arrows and the page size from the list's position and viewport.
//! Keys route declaratively through `Shortcuts` + `Actions`
//! (`CallbackAction::enabled`) and, while searching, an `EditingKeys` layer
//! that raises intents via `KeyCx::invoke`; controller changes arrive via
//! `Listening::new`.
//! Oracle: `bottom_pane/list_selection_view.rs`.

use std::rc::Rc;

use rtwk::controls::{SelectionController, TabController};
use rtwk::editing::{EditingKeys, TextEditingController, TextField};
use rtwk::focus::{
    Actions, AnyIntent, CallbackAction, Focus, FocusNode, Intent, KeyCombo, Shortcuts,
};
use rtwk::foundation::{ListenableBuilder, Listening};
use rtwk::gestures::PointerEvent;
use rtwk::layout::{BoxWidget, Expanded, Row, SizedBox};
use rtwk::overlay::Dialog;
use rtwk::prelude::{KeyCode, Mods};
use rtwk::scroll::ListController;
use rtwk::style::{Attrs, Style};
use rtwk::text::Text;
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, impl_widget};

use crate::app::theme;
use crate::keymap::{combo_of, keymap, label, pressed};
use crate::widgets::session_list::page_rows;
use crate::widgets::tab_strip::Tabs;
use codex_tui_core::keymap::actions::{
    LIST_ACCEPT, LIST_CANCEL, LIST_JUMP_BOTTOM, LIST_JUMP_TOP, LIST_MOVE_DOWN, LIST_MOVE_LEFT,
    LIST_MOVE_RIGHT, LIST_MOVE_UP, LIST_PAGE_DOWN, LIST_PAGE_UP,
};
use codex_tui_core::keymap::{ActionId, Keymap, Stroke};

pub mod layout;
pub mod list;
mod pane;
mod rows;
mod side;
pub mod strings;

use self::list::{Browse, List, Role, Secondary, Span as Run, normalize_paste};
use self::pane::{Pane, Reserved};
use self::rows::{RowStyles, Rows, Words};

/// What the user did in the picker: the opener turns each into its intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The row with this id was accepted.
    Choose(String),
    /// The secondary action of the row with this id.
    Secondary(String),
    /// The toggle of the row with this id was flipped.
    Toggle(String),
    /// The orderable row with this id moves one place (`true`: down).
    Reorder(String, bool),
    /// Enter on a multi-select: the toggled-on rows are the answer.
    Confirm,
    /// Esc, or Enter with nothing to pick.
    Cancel,
    /// The tab with this id was moved to (a key, a tap): the opener may keep it for a refresh.
    Tab(String),
    /// A key of `Extras::hot` was pressed on its tab: its name.
    Hot(&'static str),
}

/// A key the opener reads on one tab before the list sees it (the oracle's
/// `handle_plugins_popup_key_event`: Ctrl-R and Ctrl-U on a marketplace tab).
#[derive(Clone, Debug, PartialEq)]
pub struct Hot {
    /// The id of the tab the key works on.
    pub tab: String,
    pub stroke: Stroke,
    pub name: &'static str,
}

/// What a tab brings of its own: the paragraphs under the title and the footer (the oracle's
/// `SelectionTab::header` and `tab_footer_hints`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabNote {
    pub header: Vec<Vec<Run>>,
    pub hint: Option<String>,
}

/// What a list asks of the picker beyond its rows (all of it optional).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extras {
    /// A key that flips the toggle of the row under the cursor, also while a query is typed
    /// (`search_toggle_key`); unless the list keymap binds it.
    pub toggle: Option<Stroke>,
    pub hot: Vec<Hot>,
    /// One per tab of the list, in its order; a tab without one keeps the list's own.
    pub notes: Vec<TabNote>,
    /// The result area keeps its row budget, the header and the footer the height of the
    /// tallest tab (`reserve_result_rows`): nothing jumps when a search or a tab changes.
    pub reserve: bool,
    /// A refreshed list keeps the cursor at its place in the tab, not on the row it was on
    /// (the oracle's `initial_selected_idx`).
    pub keep_position: bool,
}

/// The picker: the list as props, one callback for what the user does.
#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub list: Rc<List>,
    pub on_event: Handler<Event>,
    pub extras: Extras,
}

impl Picker {
    pub fn new(list: Rc<List>, on_event: Handler<Event>) -> Picker {
        Picker {
            list,
            on_event,
            extras: Extras::default(),
        }
    }

    pub fn extras(mut self, extras: Extras) -> Picker {
        self.extras = extras;
        self
    }
}

pub struct PickerState {
    /// Focus node shared between the dialog (`!searchable`) and the search `TextField`
    /// (`searchable`) so focus stays attached when a list switches between them.
    node: FocusNode,
    /// The id of the row that keeps the cursor when the list is next
    /// replaced (a reordered row).
    follow: Option<String>,
    query: TextEditingController,
    /// Last query text settled for, so caret moves without text edits do not re-settle.
    last_query: Rc<str>,
    /// The tabs' selection (`TabController`): the tab strip's taps and the
    /// arrow keys both set it, and the dialog follows through its own
    /// message. The only holder of the tab.
    tabs: Option<TabController>,
    /// The tab the rows and the query were last settled for: a move of the controller to
    /// another one is the user's (a fresh query, the opener told), one to this is a refresh's.
    shown_tab: usize,
    /// The highlighted item (an index into the tab's items).
    cursor: SelectionController<usize>,
    /// The scroll of the rows: asked to show the cursor row, read for the
    /// arrows and the size of a page.
    scroll: ListController,
    /// The rows the list showed when last heard from (a resize moves it).
    viewport: usize,
    tab_listening: Option<Listening>,
    scroll_listening: Option<Listening>,
    query_listening: Option<Listening>,
}

/// A key the list answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Top,
    Bottom,
    Accept,
    Cancel,
    Toggle,
    Secondary,
    Shortcut(char),
    /// A key the list takes and does nothing with (Space on a marked row).
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Act(Act),
    Query,
    /// The tab controller moved.
    Tab,
    /// A tap on this tab of the strip.
    TapTab(usize),
    Row(usize),
    /// The list's position moved: its window may have shrunk.
    Viewport,
    /// A hot key of the opener (`Extras::hot`).
    Hot(&'static str),
}

// ---- Declarative intents for `Shortcuts` + `Actions` + `EditingKeys` ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HotIntent(&'static str);
impl Intent for HotIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ListIntent(Act);
impl Intent for ListIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SideIntent(Act);
impl Intent for SideIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ToggleIntent;
impl Intent for ToggleIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SecondaryIntent;
impl Intent for SecondaryIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShortcutIntent(char);
impl Intent for ShortcutIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SwallowIntent;
impl Intent for SwallowIntent {}

impl StatefulWidget for Picker {
    type State = PickerState;

    fn create_state(&self) -> PickerState {
        PickerState {
            node: FocusNode::new(),
            follow: None,
            query: TextEditingController::new(""),
            last_query: Rc::from(""),
            tabs: None,
            shown_tab: 0,
            cursor: SelectionController::new(),
            scroll: ListController::new(),
            viewport: 0,
            tab_listening: None,
            scroll_listening: None,
            query_listening: None,
        }
    }
}

impl_widget!(stateful eq Picker);

/// The list actions that move the cursor, each with the act it means.
const MOVES: [(ActionId, Act); 6] = [
    (LIST_MOVE_UP, Act::Up),
    (LIST_MOVE_DOWN, Act::Down),
    (LIST_PAGE_UP, Act::PageUp),
    (LIST_PAGE_DOWN, Act::PageDown),
    (LIST_JUMP_TOP, Act::Top),
    (LIST_JUMP_BOTTOM, Act::Bottom),
];

/// Every list action: a key bound to one of them is not free for a row's
/// toggle (`keymap.action_for(key).is_none()`).
const LIST_ACTIONS: [ActionId; 10] = [
    LIST_MOVE_UP,
    LIST_MOVE_DOWN,
    LIST_MOVE_LEFT,
    LIST_MOVE_RIGHT,
    LIST_PAGE_UP,
    LIST_PAGE_DOWN,
    LIST_JUMP_TOP,
    LIST_JUMP_BOTTOM,
    LIST_ACCEPT,
    LIST_CANCEL,
];

/// Whether the user's list keys leave `stroke` free for a row's toggle
/// (`plugin_toggle_key_available`: no list action is bound to it).
pub fn list_key_free(keys: &Keymap, stroke: &Stroke) -> bool {
    !LIST_ACTIONS
        .iter()
        .any(|id| keys.singles(*id).contains(stroke))
}

/// The paragraphs under the title: the oracle's header `Paragraph` (runs in
/// their roles) or else the subtitle, dim (cyan for a note that points).
fn paragraphs(
    list: &List,
    tab: Option<&TabNote>,
    tokens: &theme::Tokens,
    banner: Option<Style>,
) -> Vec<Vec<(String, Style)>> {
    // The tab's own header replaces the list's.
    let header = tab
        .map(|note| &note.header)
        .filter(|header| !header.is_empty())
        .unwrap_or(&list.header);
    if !header.is_empty() {
        let styles = RowStyles::of_theme(tokens);
        return header
            .iter()
            .map(|runs| {
                runs.iter()
                    .map(|span| (span.text.clone(), styles.of_span(span)))
                    .collect()
            })
            .collect();
    }
    list.subtitle
        .iter()
        .map(|text| {
            let style = if let Some(plain) = &banner {
                plain.clone()
            } else if list.subtitle_role == Role::Info {
                tokens.info()
            } else {
                tokens.dim()
            };
            vec![(text.clone(), style)]
        })
        .collect()
}

/// The footer note as one text: its runs joined, else the plain note.
fn note_of(list: &List) -> Option<String> {
    if list.footer_note_spans.is_empty() {
        return list.footer_note.clone();
    }
    Some(
        list.footer_note_spans
            .iter()
            .map(|span| span.text.as_str())
            .collect(),
    )
}

/// The runs of the footer note in their styles (none: the note is plain text).
fn note_runs(list: &List, tokens: &theme::Tokens) -> Vec<(String, Style)> {
    let styles = RowStyles::of_theme(tokens);
    list.footer_note_spans
        .iter()
        .map(|span| (span.text.clone(), styles.of_span(span)))
        .collect()
}

/// The letters a text field edits or moves its caret with under Ctrl or Alt
/// (`TextField`: Ctrl+A, E, K, U, W, D, Y, Z; Alt+B, D, F).
const FIELD_CHORDS: &str = "aekuwdyzbf";

fn is_plain_text_combo(combo: &KeyCombo) -> bool {
    combo.code == KeyCode::Char
        && !combo.modifiers.contains(Mods::CTRL)
        && !combo.modifiers.contains(Mods::ALT)
}

fn ctrl_h_combo() -> KeyCombo {
    KeyCombo::char('h').modifiers(Mods::CTRL)
}

fn ctrl_backspace_combo() -> KeyCombo {
    KeyCombo::new(KeyCode::Backspace).modifiers(Mods::CTRL)
}

/// Appends `(combo, intent)` if `combo` is not already bound; a `ctrl+h` binding also binds
/// `ctrl+backspace` (the C0 control character terminals send for Ctrl-H).
fn push_combo(
    combos: &mut Vec<(KeyCombo, AnyIntent)>,
    combo: KeyCombo,
    intent: impl Into<AnyIntent>,
) {
    let intent = intent.into();
    if !combos.iter().any(|(existing, _)| *existing == combo) {
        combos.push((combo, intent.clone()));
    }
    if combo == ctrl_h_combo() {
        let c0 = ctrl_backspace_combo();
        if !combos.iter().any(|(existing, _)| *existing == c0) {
            combos.push((c0, intent));
        }
    }
}

/// The footer of a list that says what its keys are (`enter select · esc
/// back`): the first binding of accept and of cancel, as the keymap labels it;
/// an unbound action is left out.
fn standard_hint(keys: &Keymap, s: &strings::Strings) -> String {
    [(LIST_ACCEPT, s.hint_select), (LIST_CANCEL, s.hint_back)]
        .into_iter()
        .filter_map(|(id, word)| label(keys, id).map(|key| format!("{key} {word}")))
        .collect::<Vec<_>>()
        .join(s.hint_join)
}

/// The footer of a row with a second accept key (`SelectionSecondaryAction`'s
/// `footer_hint`): the written hint, or with an `accept` word the keys the
/// keymap names around it, an unbound action left out.
fn secondary_hint(keys: &Keymap, action: &Secondary, s: &strings::Strings) -> String {
    let Some(accept) = &action.accept else {
        return action.hint.clone();
    };
    [
        label(keys, LIST_ACCEPT).map(|key| (key, accept.as_str())),
        Some((action.key.to_string(), action.hint.as_str())),
        label(keys, LIST_CANCEL).map(|key| (key, s.hint_back)),
    ]
    .into_iter()
    .flatten()
    .map(|(key, word)| format!("{key} {word}"))
    .collect::<Vec<_>>()
    .join(s.hint_join)
}

/// Context needed by the search field's `EditingKeys` layer to intercept list/hot/toggle keys
/// before `TextField` sees them and raise intents via `KeyCx::invoke`.
struct SearchKeyRules {
    keys: Rc<Keymap>,
    hots: Vec<(Stroke, &'static str)>,
    extra_toggle: Option<Stroke>,
    has_side: bool,
    has_toggle: bool,
    marked: bool,
}

impl State for PickerState {
    type Widget = Picker;
    type Msg = Msg;

    fn init_state(&mut self, w: &Picker, cx: &mut Cx<'_, Self>) {
        if let Some(first) = w.list.first_tab() {
            let tabs = TabController::with_initial_index(w.list.tabs.len(), first);
            self.tab_listening = Some(Listening::new(cx, Rc::new(tabs.clone()), Msg::Tab));
            self.tabs = Some(tabs);
            self.shown_tab = first;
        }
        // A shorter window (a smaller terminal) keeps the cursor row in view:
        // Flutter's `Scrollable.ensureVisible` after a change of size.
        self.scroll_listening = Some(Listening::new(
            cx,
            Rc::new((*self.scroll).clone()),
            Msg::Viewport,
        ));
        self.query_listening = Some(Listening::new(cx, Rc::new(self.query.clone()), Msg::Query));
        self.settle(&w.list, None);
    }

    fn dispose(&mut self) {
        for listening in [
            self.tab_listening.take(),
            self.scroll_listening.take(),
            self.query_listening.take(),
        ]
        .into_iter()
        .flatten()
        {
            listening.cancel();
        }
        self.node.dispose();
        self.query.dispose();
        self.cursor.dispose();
        self.scroll.dispose();
        if let Some(tabs) = self.tabs.take() {
            tabs.dispose();
        }
    }

    fn did_update_widget(&mut self, old: &Picker, w: &Picker, _: &mut Cx<'_, Self>) {
        if old.list == w.list {
            return;
        }
        if self.follow_tabs(&old.list, &w.list) {
            // Another tab of the new list is the one shown: its own rows, the query kept.
            self.settle(&w.list, None);
            return;
        }
        if w.extras.keep_position {
            // `initial_selected_idx`: the refreshed rows keep the place the cursor was at.
            let before = self.cursor.cursor();
            self.settle(&w.list, before);
            return;
        }
        let query = self.query.text();
        let browse = self.browse(&w.list, &query);
        if let Some(id) = self.follow.take()
            && let Some(item) = browse.items().iter().position(|item| item.id == id)
        {
            // A moved row keeps the cursor.
            let visible = browse.visible();
            self.cursor.set_cursor(Some(item));
            if let Some(pos) = visible.iter().position(|v| *v == item) {
                self.scroll
                    .ensure_index_visible(browse.entry_of(&visible, pos));
            }
        } else if let Some(item) = self.kept(&old.list, &browse) {
            // The rows changed under the cursor (a refresh): the row with the
            // id that was highlighted keeps it, wherever it now is.
            let visible = browse.visible();
            self.cursor.set_cursor(Some(item));
            if let Some(pos) = visible.iter().position(|v| *v == item) {
                self.scroll
                    .ensure_index_visible(browse.entry_of(&visible, pos));
            }
        } else if old.list.items_of(self.tab()).len() != w.list.items_of(self.tab()).len() {
            // What was highlighted is gone: keep the place where it can be.
            let before = self.cursor.cursor();
            self.settle(&w.list, before);
        }
    }

    fn update(&mut self, msg: Msg, w: &Picker, cx: &mut Cx<'_, Self>) -> Rebuild {
        let list = w.list.clone();
        let list = &*list;
        match msg {
            Msg::Query => {
                if let Some(l) = &self.query_listening {
                    l.handled();
                }
                let now = self.query.text();
                if now == self.last_query {
                    return Rebuild::No;
                }
                self.last_query = now;
                let before = self.cursor.cursor();
                self.settle(list, before);
            }
            // The controller's index as it is now: a message sent before the list changed again
            // names a tab the list no longer has there.
            Msg::Tab => {
                if let Some(l) = &self.tab_listening {
                    l.handled();
                }
                let Some(tab) = self.tab() else {
                    return Rebuild::No;
                };
                if std::mem::replace(&mut self.shown_tab, tab) != tab {
                    // Another tab has its own rows and an empty search.
                    self.last_query = Rc::from("");
                    self.query.set_text("");
                    self.settle(list, None);
                    if let Some(tab) = list.tabs.get(tab) {
                        Self::send(w, cx, Event::Tab(tab.id.clone()));
                    }
                }
            }
            Msg::Hot(name) => {
                Self::send(w, cx, Event::Hot(name));
                return Rebuild::No;
            }
            Msg::TapTab(tab) => {
                if let Some(tabs) = &self.tabs {
                    tabs.set_index(tab);
                }
            }
            Msg::Row(item) => {
                self.cursor.set_cursor(Some(item));
                self.pick(list, w, cx);
            }
            Msg::Act(act) => self.act(act, list, w, cx),
            Msg::Viewport => {
                if let Some(l) = &self.scroll_listening {
                    l.handled();
                }
                let rows = page_rows(&self.scroll);
                if rows < std::mem::replace(&mut self.viewport, rows) {
                    self.show_cursor(list);
                }
                return Rebuild::No;
            }
        }
        Rebuild::Yes
    }

    fn build(&self, w: &Picker, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let list = (*w.list).clone();
        let tokens = theme::Tokens::of(cx);
        let s = strings::of(cx);
        let keys = keymap(cx);
        let tab_id = self
            .tab()
            .and_then(|tab| list.tabs.get(tab))
            .map(|tab| &tab.id);
        let active_hots: Vec<(Stroke, &'static str)> = w
            .extras
            .hot
            .iter()
            .filter(|hot| Some(&hot.tab) == tab_id)
            .map(|hot| (hot.stroke, hot.name))
            .collect();
        let query = self.query.text();
        let browse = self.browse(&list, &query);
        let visible = browse.visible();
        let selected = self
            .cursor
            .cursor()
            .and_then(|item| browse.items().get(item));

        let has_tabs = !list.tabs.is_empty();
        let query_empty = query.is_empty();
        let has_toggle = selected.is_some_and(|item| item.toggle.is_some());
        let marked =
            selected.is_some_and(|item| item.toggle.is_none() && !item.prefix_spans.is_empty());
        let ordering = list.ordering && !has_tabs && query_empty;
        let has_side = has_tabs || ordering;
        let secondary = selected.and_then(|item| item.secondary.as_ref().map(|a| a.key));

        let search = list.searchable.then(|| {
            self.search_line(
                &list,
                SearchKeyRules {
                    keys: keys.clone(),
                    hots: active_hots.clone(),
                    extra_toggle: w.extras.toggle,
                    has_side,
                    has_toggle,
                    marked,
                },
            )
        });
        let tabs = has_tabs.then(|| self.tab_strip(&list, &tokens, s, cx));
        // Nothing listed (a search without a match): no list under the controller, no arrows.
        let listed = !visible.is_empty();
        let rows = listed.then(|| {
            Rc::new(Rows {
                rows: Rc::new(browse.rows(&visible)),
                taps: Rc::new(
                    visible
                        .iter()
                        .map(|item| {
                            let item = *item;
                            cx.map(move |_: PointerEvent| Msg::Row(item))
                        })
                        .collect(),
                ),
                items: Rc::new(visible),
                selection: self.cursor.clone(),
                list: self.scroll.clone(),
                max_rows: list.max_rows(),
                styles: {
                    let mut styles = RowStyles::of_theme(&tokens);
                    if list.plain {
                        styles.description = Style::new().attrs(Attrs::DIM);
                    }
                    styles
                },
                single_line: list.single_line,
                name_width: list.name_column_width,
                hide_description_below: list.hide_description_below.map(usize::from),
                words: Words {
                    current: s.current,
                    disabled: s.disabled_mark,
                    reason_after: s.reason_after,
                    // A list that hides its description column when narrow shows
                    // a disabled row's reason bare (`combined_description`).
                    reason_alone: if list.hide_description_below.is_some() {
                        ""
                    } else {
                        s.reason_alone
                    },
                    reason_close: s.reason_close,
                    mark_on: if list.plain { "" } else { s.mark_on },
                    mark_off: if list.plain { "" } else { s.mark_off },
                    section_break: s.section_break,
                },
            })
        });
        let note = self.tab().and_then(|tab| w.extras.notes.get(tab));
        let hint = selected
            .and_then(|item| item.footer_hint.clone())
            .or_else(|| {
                let action = selected?.secondary.as_ref()?;
                Some(secondary_hint(&keys, action, s))
            })
            .or_else(|| note.and_then(|note| note.hint.clone()))
            .or_else(|| list.footer_hint.clone())
            .or_else(|| list.standard_hint.then(|| standard_hint(&keys, s)));
        // an actionable banner's header is drawn in the terminal's own foreground
        let banner = list.banner.then(|| {
            theme::terminal_colors(cx)
                .map_or_else(Style::new, |(fg, _)| theme::terminal_foreground(fg))
        });
        let title_style = match &banner {
            Some(ink) => tokens.bold().merge(ink),
            None => tokens.bold(),
        };
        let pane = Pane {
            surface: list.surface(),
            title: list.title.clone().map(|title| (title, title_style)),
            paragraphs: paragraphs(&list, note, &tokens, banner.clone()),
            tabs,
            search,
            rows,
            empty: (s.no_matches.to_string(), tokens.dim().attrs(Attrs::ITALIC)),
            above: self.arrow(true, s.more_above, tokens.accent(), listed),
            below: self.arrow(false, s.more_below, tokens.accent(), listed),
            side: list.side.clone().map(|side| (side, Style::new())),
            preview: list.preview_names().map(|names| names.join(s.preview_join)),
            note: note_of(&list),
            note_runs: note_runs(&list, &tokens),
            hint: hint.map(|hint| (hint, tokens.dim())),
            reserved: w.extras.reserve.then(|| Reserved {
                rows: list.max_rows(),
                headers: w
                    .extras
                    .notes
                    .iter()
                    .map(|note| {
                        paragraphs(&list, Some(note), &tokens, banner.clone())
                            .into_iter()
                            .map(|runs| runs.into_iter().map(|(text, _)| text).collect())
                            .collect()
                    })
                    .collect(),
                hints: w
                    .extras
                    .notes
                    .iter()
                    .filter_map(|note| note.hint.clone())
                    .chain(list.footer_hint.clone())
                    .collect(),
            }),
        };
        let dialog = Dialog::bare(BoxWidget::new().style(Style::new()).child(pane.view()));
        let focused: AnyWidget = if list.searchable {
            Focus::new(dialog).can_request_focus(false).into()
        } else {
            Focus::new(dialog)
                .focus_node(self.node.clone())
                .autofocus()
                .into()
        };

        let combos = build_shortcuts(
            &list,
            &browse,
            &keys,
            &active_hots,
            w.extras.toggle,
            query_empty,
            has_toggle,
            marked,
            secondary,
        );
        let shortcuts = Shortcuts::combos(combos, focused);
        Actions::new(shortcuts)
            .action(CallbackAction::new(cx.map(|HotIntent(name)| Msg::Hot(name))))
            .action(CallbackAction::new(cx.map(|ListIntent(act)| Msg::Act(act))))
            .action(
                CallbackAction::new(cx.map(|SideIntent(act)| Msg::Act(act))).enabled(has_side),
            )
            .action(
                CallbackAction::new(cx.map(|_: ToggleIntent| Msg::Act(Act::Toggle)))
                    .enabled(has_toggle),
            )
            .action(
                CallbackAction::new(cx.map(|_: SecondaryIntent| Msg::Act(Act::Secondary)))
                    .enabled(secondary.is_some()),
            )
            .action(
                CallbackAction::new(cx.map(|ShortcutIntent(ch)| Msg::Act(Act::Shortcut(ch))))
                    .enabled(!list.searchable),
            )
            .action(CallbackAction::new(
                cx.map(|_: SwallowIntent| Msg::Act(Act::Nothing)),
            ))
            .into()
    }
}

/// Builds the declarative `Shortcuts` table in precedence order.
#[allow(clippy::too_many_arguments)]
fn build_shortcuts(
    list: &List,
    browse: &Browse<'_>,
    keys: &Keymap,
    active_hots: &[(Stroke, &'static str)],
    extra_toggle: Option<Stroke>,
    query_empty: bool,
    has_toggle: bool,
    marked: bool,
    secondary: Option<char>,
) -> Vec<(KeyCombo, AnyIntent)> {
    let mut combos = Vec::new();
    // 1. Opener hot keys for the active tab come first.
    for &(stroke, name) in active_hots {
        if let Some(combo) = combo_of(&stroke) {
            push_combo(&mut combos, combo, HotIntent(name));
        }
    }
    // 2. Custom toggle key when no list action binds it.
    if let Some(stroke) = extra_toggle
        && list_key_free(keys, &stroke)
        && let Some(combo) = combo_of(&stroke)
    {
        if has_toggle {
            push_combo(&mut combos, combo, ToggleIntent);
        } else {
            push_combo(&mut combos, combo, SwallowIntent);
        }
    }
    // 3. Cursor moves and tab/reorder side moves (plain chars stay for search when searchable).
    for (id, act) in MOVES {
        for stroke in keys.singles(id) {
            if let Some(combo) = combo_of(&stroke)
                && (!list.searchable || !is_plain_text_combo(&combo))
            {
                push_combo(&mut combos, combo, ListIntent(act));
            }
        }
    }
    for (id, act) in [(LIST_MOVE_LEFT, Act::Left), (LIST_MOVE_RIGHT, Act::Right)] {
        for stroke in keys.singles(id) {
            if let Some(combo) = combo_of(&stroke)
                && (!list.searchable || !is_plain_text_combo(&combo))
            {
                push_combo(&mut combos, combo, SideIntent(act));
            }
        }
    }
    // 4. Space toggles (or is swallowed on a marked non-toggle row when query is empty), unless
    // bound to a list action.
    let space = KeyCombo::char(' ');
    let space_in_list = LIST_ACTIONS
        .iter()
        .any(|id| pressed(keys, *id, &space.press()));
    if !space_in_list {
        if has_toggle && (!list.searchable || query_empty) {
            push_combo(&mut combos, space, ToggleIntent);
        } else if marked && !has_toggle && list.searchable && query_empty {
            push_combo(&mut combos, space, SwallowIntent);
        }
    }
    // 5. Cancel and accept.
    for (id, act) in [(LIST_CANCEL, Act::Cancel), (LIST_ACCEPT, Act::Accept)] {
        for stroke in keys.singles(id) {
            if let Some(combo) = combo_of(&stroke) {
                push_combo(&mut combos, combo, ListIntent(act));
            }
        }
    }
    // 6. Non-searchable secondary action and row shortcuts.
    if !list.searchable {
        if let Some(ch) = secondary {
            push_combo(&mut combos, KeyCombo::char(ch), SecondaryIntent);
        }
        for item in browse.items() {
            if item.is_disabled() {
                continue;
            }
            if let Some(ch) = item.shortcut {
                push_combo(&mut combos, KeyCombo::char(ch), ShortcutIntent(ch));
            }
            if let Some(ch) = item.child_label {
                push_combo(&mut combos, KeyCombo::char(ch), ShortcutIntent(ch));
            }
        }
        if list.numbered {
            for ch in '1'..='9' {
                push_combo(&mut combos, KeyCombo::char(ch), ShortcutIntent(ch));
            }
        }
    }
    combos
}

impl PickerState {
    /// The tab the controller is on (none: the list has no tabs).
    fn tab(&self) -> Option<usize> {
        self.tabs.as_ref().map(TabController::index)
    }

    /// The tab controller after the list was replaced with another set of tabs (a refresh found
    /// the tab again under a new id, a marketplace was added): the length follows, and the tab
    /// the opener names to open on is the one shown, else the one the user was on, else the
    /// first. True when the shown tab is another one now.
    fn follow_tabs(&mut self, old: &List, new: &List) -> bool {
        let Some(tabs) = &self.tabs else { return false };
        let ids = |list: &List| {
            list.tabs
                .iter()
                .map(|tab| tab.id.clone())
                .collect::<Vec<_>>()
        };
        // The same tabs: the user's own place is the truth, the opener may lag a move behind.
        if new.tabs.is_empty() || ids(old) == ids(new) {
            return false;
        }
        let before = tabs.index();
        let find = |id: &str| new.tabs.iter().position(|tab| tab.id == id);
        let index = new
            .initial_tab
            .as_deref()
            .and_then(find)
            .or_else(|| old.tabs.get(before).and_then(|tab| find(&tab.id)))
            .unwrap_or(0);
        // The controller's own notification finds the tab already shown.
        self.shown_tab = index;
        tabs.set_length(new.tabs.len());
        tabs.set_index(index);
        index != before
            || old
                .tabs
                .get(before)
                .is_none_or(|tab| new.tabs.get(index).is_none_or(|now| now.id != tab.id))
    }

    fn browse<'a>(&self, list: &'a List, query: &'a str) -> Browse<'a> {
        Browse {
            list,
            tab: self.tab(),
            query,
        }
    }

    /// The index in the new rows of the row highlighted in `old`, matched by
    /// id (a keyed list in Flutter), when it moved.
    fn kept(&self, old: &List, browse: &Browse<'_>) -> Option<usize> {
        let at = self.cursor.cursor()?;
        let before = old
            .items_of(self.tab())
            .get(at)
            .filter(|item| !item.id.is_empty())?;
        let found = browse
            .items()
            .iter()
            .position(|item| item.id == before.id)?;
        (found != at).then_some(found)
    }

    /// The highlight after the rows changed (a query, a tab), the rows
    /// scrolled back to their start unless the cursor is further down.
    fn settle(&mut self, list: &List, previous: Option<usize>) {
        let query = self.query.text();
        let browse = self.browse(list, &query);
        let visible = browse.visible();
        let pos = browse.settle(&visible, previous, list.initial);
        self.cursor
            .set_cursor(pos.and_then(|pos| visible.get(pos).copied()));
        self.scroll.jump_to_index(0);
        if let Some(pos) = pos {
            self.scroll
                .ensure_index_visible(browse.entry_of(&visible, pos));
        }
    }

    /// Scrolls the least that shows the cursor row.
    fn show_cursor(&self, list: &List) {
        let query = self.query.text();
        let browse = self.browse(list, &query);
        let visible = browse.visible();
        let at = self
            .cursor
            .cursor()
            .and_then(|item| visible.iter().position(|v| *v == item));
        if let Some(pos) = at {
            self.scroll
                .ensure_index_visible(browse.entry_of(&visible, pos));
        }
    }

    fn act(&mut self, act: Act, list: &List, w: &Picker, cx: &mut Cx<'_, Self>) {
        let query = self.query.text();
        let browse = self.browse(list, &query);
        let visible = browse.visible();
        let at = self
            .cursor
            .cursor()
            .and_then(|item| visible.iter().position(|v| *v == item));
        // A page is the rows the list shows.
        let window = page_rows(&self.scroll);
        let to = match act {
            Act::Up => browse.step(&visible, at, false),
            Act::Down => browse.step(&visible, at, true),
            Act::PageUp => browse.page(&visible, at, false, window),
            Act::PageDown => browse.page(&visible, at, true, window),
            Act::Top => browse.jump(&visible, true),
            Act::Bottom => browse.jump(&visible, false),
            Act::Left | Act::Right => {
                if let Some(tabs) = &self.tabs {
                    let len = list.tabs.len();
                    let now = tabs.index();
                    let next = if act == Act::Right {
                        now + 1
                    } else {
                        now + len - 1
                    };
                    tabs.set_index(next % len);
                    return;
                }
                if list.ordering {
                    let down = act == Act::Right;
                    if let Some(id) = self.id(list).filter(|id| list.can_reorder(id, down)) {
                        // The moved row keeps the cursor when the rows return.
                        self.follow = Some(id.clone());
                        Self::send(w, cx, Event::Reorder(id, down));
                    }
                }
                return;
            }
            Act::Accept if list.multi => return Self::send(w, cx, Event::Confirm),
            Act::Accept => return self.accept(list, w, cx),
            Act::Cancel => return Self::send(w, cx, Event::Cancel),
            Act::Toggle => return self.toggle(list, w, cx),
            Act::Nothing => return,
            Act::Secondary => return self.secondary(list, w, cx),
            Act::Shortcut(key) => {
                if let Some(item) = browse.shortcut(key) {
                    self.cursor.set_cursor(Some(item));
                    // a sensitive row only takes the cursor: the accept key picks it
                    let sensitive = list
                        .items_of(self.tab())
                        .get(item)
                        .is_some_and(|row| row.explicit_confirm);
                    if !sensitive {
                        self.pick(list, w, cx);
                    }
                }
                return;
            }
        };
        if let Some(pos) = to {
            self.cursor.set_cursor(visible.get(pos).copied());
            self.scroll
                .ensure_index_visible(browse.entry_of(&visible, pos));
        }
    }

    fn id(&self, list: &List) -> Option<String> {
        self.cursor
            .cursor()
            .map(|item| list.id_of(self.tab(), item))
    }

    fn send(w: &Picker, cx: &mut Cx<'_, Self>, event: Event) {
        cx.emit(&w.on_event, event);
    }

    /// A click or a shortcut on a row: accepts it, and in a multi-select
    /// flips it (the choice is made by Enter).
    fn pick(&mut self, list: &List, w: &Picker, cx: &mut Cx<'_, Self>) {
        if list.multi {
            self.toggle(list, w, cx);
        } else {
            self.accept(list, w, cx);
        }
    }

    fn accept(&mut self, list: &List, w: &Picker, cx: &mut Cx<'_, Self>) {
        let Some(item) = self.cursor.cursor() else {
            // Nothing matches: the oracle takes it for a cancel.
            return Self::send(w, cx, Event::Cancel);
        };
        let disabled = list
            .items_of(self.tab())
            .get(item)
            .is_none_or(list::Item::is_disabled);
        if disabled {
            return;
        }
        Self::send(w, cx, Event::Choose(list.id_of(self.tab(), item)));
    }

    fn toggle(&mut self, list: &List, w: &Picker, cx: &mut Cx<'_, Self>) {
        if let Some(id) = self.id(list) {
            Self::send(w, cx, Event::Toggle(id));
        }
    }

    fn secondary(&mut self, list: &List, w: &Picker, cx: &mut Cx<'_, Self>) {
        if let Some(id) = self.id(list) {
            Self::send(w, cx, Event::Secondary(id));
        }
    }

    /// The search line: a `TextField` over the query controller, two cells in
    /// on both sides, wrapped in an `EditingKeys` layer that intercepts keys the
    /// picker owns before `TextField` edits with them.
    fn search_line(&self, list: &List, rules: SearchKeyRules) -> AnyWidget {
        let placeholder = list.search_placeholder.clone().unwrap_or_default();
        let query = self.query.clone();
        let field = TextField::new()
            .controller(self.query.clone())
            .placeholder(placeholder)
            .focus_node(self.node.clone())
            .autofocus(true)
            .on_paste(move |text| {
                // Whitespace folds to one blank; nothing left: ignored.
                if let Some(text) = normalize_paste(text) {
                    query.insert(&text);
                }
                true
            });
        let guarded = EditingKeys::new(
            move |controller, key, kcx| {
                // A terminal sends ctrl+h as Backspace (the C0 character).
                let c0;
                let effective = if key.code == KeyCode::Backspace && key.mods == Mods::CTRL {
                    c0 = ctrl_h_combo().press();
                    &c0
                } else {
                    key
                };
                let matches =
                    |stroke: &Stroke| combo_of(stroke).is_some_and(|c| c.accepts_press(effective));
                if let Some((_, name)) = rules.hots.iter().find(|(stroke, _)| matches(stroke)) {
                    kcx.invoke(HotIntent(name));
                    return true;
                }
                if rules.extra_toggle.as_ref().is_some_and(matches)
                    && !LIST_ACTIONS
                        .iter()
                        .any(|id| pressed(&rules.keys, *id, effective))
                {
                    if rules.has_toggle {
                        kcx.invoke(ToggleIntent);
                    }
                    return true;
                }
                let ctrl = effective.mods.contains(Mods::CTRL);
                let alt = effective.mods.contains(Mods::ALT);
                let letter = effective.text().and_then(|text| {
                    let mut chars = text.chars();
                    let first = chars.next()?;
                    chars.next().is_none().then_some(first)
                });
                let plain_text = effective.code == KeyCode::Char && !ctrl && !alt;
                if !plain_text {
                    if let Some((_, act)) = MOVES
                        .iter()
                        .find(|(id, _)| pressed(&rules.keys, *id, effective))
                    {
                        kcx.invoke(ListIntent(*act));
                        return true;
                    }
                    if rules.has_side {
                        if pressed(&rules.keys, LIST_MOVE_LEFT, effective) {
                            kcx.invoke(SideIntent(Act::Left));
                            return true;
                        }
                        if pressed(&rules.keys, LIST_MOVE_RIGHT, effective) {
                            kcx.invoke(SideIntent(Act::Right));
                            return true;
                        }
                    }
                }
                if effective.code == KeyCode::Backspace {
                    return false;
                }
                if effective.code == KeyCode::Char
                    && letter == Some(' ')
                    && effective.mods.is_empty()
                    && controller.text().is_empty()
                    && !LIST_ACTIONS
                        .iter()
                        .any(|id| pressed(&rules.keys, *id, effective))
                {
                    if rules.has_toggle {
                        kcx.invoke(ToggleIntent);
                        return true;
                    }
                    if rules.marked {
                        return true;
                    }
                }
                if pressed(&rules.keys, LIST_CANCEL, effective) {
                    kcx.invoke(ListIntent(Act::Cancel));
                    return true;
                }
                if pressed(&rules.keys, LIST_ACCEPT, effective) {
                    kcx.invoke(ListIntent(Act::Accept));
                    return true;
                }
                // The oracle's query takes plain characters and Backspace only: the text
                // field's own chords leave the search line as it is.
                if (ctrl || alt)
                    && letter.is_some_and(|c| FIELD_CHORDS.contains(c.to_ascii_lowercase()))
                {
                    return true;
                }
                false
            },
            field,
        );
        Row::new()
            .child(SizedBox::new(Some(2), None, None))
            .child(Expanded::new(1, guarded))
            .child(SizedBox::new(Some(2), None, None))
            .into()
    }

    /// The tab labels, the active one marked: the shared filled strip of whole
    /// tabs (`widgets/tab_strip.rs`, oracle `render_filled_tab_bar`) over the
    /// dialog's `TabController`; a tap on a tab sets it.
    fn tab_strip(
        &self,
        list: &List,
        tokens: &theme::Tokens,
        s: &'static strings::Strings,
        cx: &mut Cx<'_, Self>,
    ) -> AnyWidget {
        let Some(tabs) = &self.tabs else {
            return AnyWidget::default();
        };
        Tabs {
            labels: list.tabs.iter().map(|tab| tab.label.clone()).collect(),
            active: tabs.index(),
            marks: (s.tab_left, s.tab_right),
            // The oracle's unknown-palette fallback (`active_tab_style`): bold and
            // underlined on the terminal's own colours.
            styles: (
                Style::new().attrs(Attrs::BOLD | Attrs::UNDERLINE),
                tokens.dim(),
            ),
            taps: (0..list.tabs.len())
                .map(|tab| cx.map(move |_: PointerEvent| Msg::TapTab(tab)))
                .collect(),
        }
        .widget()
    }

    /// A row high, `glyph` while rows are scrolled out of view above (or
    /// below): the oracle's `↑` and `↓` of a picker, read from the list's
    /// position, so they follow its scroll.
    fn arrow(&self, above: bool, glyph: &'static str, style: Style, listed: bool) -> AnyWidget {
        let scroll = self.scroll.clone();
        let watched = Rc::new((*self.scroll).clone());
        SizedBox::new(
            None,
            Some(1),
            Some(
                ListenableBuilder::new(watched, move |_, _| {
                    let shown = listed
                        && scroll.try_position().is_ok_and(|at| {
                            if above {
                                at.pixels() > 0
                            } else {
                                at.pixels() < at.max_scroll_extent()
                            }
                        });
                    Text::line(if shown { glyph } else { "" })
                        .style(style.clone())
                        .into()
                })
                .into(),
            ),
        )
        .into()
    }
}
