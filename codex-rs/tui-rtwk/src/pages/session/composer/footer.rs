//! The composer's footer: what stands under the field while a search of the composer is open
//! (mod.rs: `ComposerFooter`). It is the page's footer slot, except while Ctrl+R's search or
//! Vim's `/` `?` query is typed: then that search's row takes its place, with the query as a field
//! that has the focus and gives it back when the search ends (oracle `chat_composer.rs`
//! `render_footer`: the vim query, else the history search line, else the hints).
//!
//! The row of Ctrl+R is the label, the query field (an `IntrinsicWidth` `TextField` on the
//! history's query controller: one source of the text, edited by the field's own keys), and the
//! words of where the search stands. Its keys (step, accept, cancel) are [`HistoryController`]'s.

mod strings;

use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::LayoutBuilder;
use rtwk::Rebuild;
use rtwk::State;
use rtwk::StatefulWidget;
use rtwk::StatelessWidget;
use rtwk::editing::EditingKeys;
use rtwk::editing::TextField;
use rtwk::focus::Actions;
use rtwk::focus::AnyIntent;
use rtwk::focus::Focus;
use rtwk::focus::FocusScope;
use rtwk::focus::KeyEventResult;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::IgnorePointer;
use rtwk::impl_widget;
use rtwk::layout::BoxConstraints;
use rtwk::layout::ConstrainedBox;
use rtwk::layout::Expanded;
use rtwk::layout::Flexible;
use rtwk::layout::IntrinsicWidth;
use rtwk::layout::Row;
use rtwk::layout::SizedBox;
use rtwk::style::Attrs;
use rtwk::style::Span;
use rtwk::style::Style;
use rtwk::text::TextOverflow;
use rtwk::text::segmenter_of;
use rtwk::widgets::Text;

use codex_tui_core::kit::history::SearchStatus;

use super::box_::TypingNote;
use super::draft::DraftController;
use super::edit_keys::GlobalKeys;
use super::history::HistoryController;
use super::vim::VimController;
use super::vim::VimSearchFooter;
use crate::app::theme::Tokens;
use crate::keymap::keymap;

/// Cells the footer's rows start in (oracle `FOOTER_INDENT_COLS`).
const INDENT: i32 = 2;

/// The footer under the composer: `slot` (the page's footer) unless a search row stands in its
/// place.
#[derive(Clone)]
pub struct ComposerFooter {
    pub history: HistoryController,
    pub vim: VimController,
    /// The draft the search's typing is noted on (the approvals wait for it).
    pub draft: DraftController,
    /// The composer's global keys (Ctrl+C clear, Vim toggle, Ctrl+V image) around the query of
    /// Ctrl+R: they hold wherever the draft's focus is. None: the search has no such keys.
    pub global: Option<GlobalKeys>,
    pub slot: AnyWidget,
}

impl_widget!(stateless ComposerFooter);

impl StatelessWidget for ComposerFooter {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        let (history, vim, slot) = (self.history.clone(), self.vim.clone(), self.slot.clone());
        let (draft, global) = (self.draft.clone(), self.global.clone());
        ListenableBuilder::new(Rc::new(history.clone()), move |_, _| {
            if history.searching() {
                return HistorySearchFooter {
                    history: history.clone(),
                    draft: draft.clone(),
                    global: global.clone(),
                }
                .into();
            }
            let (vim, slot, draft) = (vim.clone(), slot.clone(), draft.clone());
            ListenableBuilder::new(Rc::new(vim.clone()), move |_, _| match vim.searching() {
                Some(_) => VimSearchFooter {
                    vim: vim.clone(),
                    draft: draft.clone(),
                }
                .into(),
                None => slot.clone(),
            })
            .into()
        })
        .into()
    }
}

/// The composer's search row (Ctrl+R or Vim's `/` `?`) without the page footer's 2-cell left
/// indent, for an inline editor that already indents its input (async questions).
pub fn inline(
    history: HistoryController,
    vim: VimController,
    draft: DraftController,
) -> AnyWidget {
    ListenableBuilder::new(Rc::new(history.clone()), move |_, _| {
        if history.searching() {
            return HistorySearchRow {
                history: history.clone(),
                draft: draft.clone(),
                global: None,
                indent: 0,
            }
            .into();
        }
        let (vim, draft) = (vim.clone(), draft.clone());
        ListenableBuilder::new(Rc::new(vim.clone()), move |_, _| match vim.searching() {
            Some(_) => super::vim::search_row(vim.clone(), draft.clone(), 0),
            None => SizedBox::shrink().into(),
        })
        .into()
    })
    .into()
}

/// The row of Ctrl+R's search.
#[derive(Clone)]
pub struct HistorySearchFooter {
    pub history: HistoryController,
    pub draft: DraftController,
    pub global: Option<GlobalKeys>,
}

/// Equal when it is the same draft's search: the keys' field, relay and child are set by the row
/// itself.
impl PartialEq for HistorySearchFooter {
    fn eq(&self, other: &Self) -> bool {
        self.history == other.history
            && self.draft == other.draft
            && match (&self.global, &other.global) {
                (Some(a), Some(b)) => a.c == b.c && a.thread == b.thread,
                (None, None) => true,
                _ => false,
            }
    }
}

impl_widget!(stateless eq HistorySearchFooter);

impl StatelessWidget for HistorySearchFooter {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        HistorySearchRow {
            history: self.history.clone(),
            draft: self.draft.clone(),
            global: self.global.clone(),
            indent: INDENT,
        }
        .into()
    }
}

/// The row of Ctrl+R's search at `indent` cells in.
#[derive(Clone)]
struct HistorySearchRow {
    history: HistoryController,
    draft: DraftController,
    global: Option<GlobalKeys>,
    indent: i32,
}

impl PartialEq for HistorySearchRow {
    fn eq(&self, other: &Self) -> bool {
        self.history == other.history
            && self.draft == other.draft
            && self.indent == other.indent
            && match (&self.global, &other.global) {
                (Some(a), Some(b)) => a.c == b.c && a.thread == b.thread,
                (None, None) => true,
                _ => false,
            }
    }
}

impl_widget!(stateful eq HistorySearchRow);

/// Nothing to keep beyond the G43 relay: turns what the global keys raise into the page's `Actions`
/// (the same relay as the box's, row G43 of rtwk-gaps.md: it goes when `KeyCx::invoke` lands).
struct SearchRow {
    tell: Option<Rc<dyn Fn(AnyIntent)>>,
}

impl StatefulWidget for HistorySearchRow {
    type State = SearchRow;

    fn create_state(&self) -> SearchRow {
        SearchRow { tell: None }
    }
}

impl State for SearchRow {
    type Widget = HistorySearchRow;
    type Msg = AnyIntent;

    fn init_state(&mut self, _: &HistorySearchRow, cx: &mut Cx<'_, Self>) {
        self.tell = Some(cx.local_sender());
    }

    fn update(
        &mut self,
        intent: AnyIntent,
        _: &HistorySearchRow,
        cx: &mut Cx<'_, Self>,
    ) -> Rebuild {
        Actions::maybe_invoke(cx, &intent);
        Rebuild::No
    }

    fn build(&self, w: &HistorySearchRow, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (table, tokens, km) = (strings::of(cx), Tokens::of(cx), keymap(cx));
        let (history, draft, indent) = (w.history.clone(), w.draft.clone(), w.indent);
        let tell = self.tell.clone().unwrap_or_else(|| Rc::new(|_| {}));
        let global = w.global.clone();
        ListenableBuilder::new(Rc::new(w.history.clone()), move |_, _| {
            let dim = tokens.dim().attrs(Attrs::DIM);
            let info = tokens.info();
            let pasted = history.clone();
            let field = TextField::new()
                .controller(history.query().clone())
                .focus_node(history.field().clone())
                .style(info.clone())
                .focused_style(info)
                .key_hints(false)
                .autofocus(true)
                .on_paste(move |text| {
                    pasted.paste(text);
                    true
                });
            let keys = history.clone();
            let km = km.clone();
            let field = EditingKeys::new(move |_, key, _| keys.search_key(&km, key), field)
                .controller(history.query().clone());
            let field = TypingNote {
                draft: draft.clone(),
                text: history.query().clone(),
                child: field.into(),
            };
            let field: AnyWidget = match global.clone() {
                Some(mut global) => {
                    global.field = history.query().clone();
                    global.tell = tell.clone();
                    global.child = field.into();
                    global.into()
                }
                None => field.into(),
            };
            // the search owns every key while it is open: what neither its field nor its own keys
            // take goes no further, to no shortcut of the page
            let field: AnyWidget = Focus::new(field)
                .skip_traversal(true)
                .can_request_focus(false)
                .on_key_event(|_, _| KeyEventResult::Handled)
                .into();
            let field: AnyWidget = IgnorePointer::new().child(field).into();
            let status = status(table, history.status(), &tokens, &dim);
            let label = table.label;
            // The label and the query keep a cell each however narrow the row: the label is
            // cut first, the query takes what the label leaves (a pasted page of text stays
            // in the row with its caret), the words after it get the rest.
            let words = LayoutBuilder::new(move |cx, constraints| {
                let width = i32::try_from(segmenter_of(cx).width(label)).unwrap_or(i32::MAX);
                let label_width = width.min(constraints.max_width.saturating_sub(1).max(0));
                Row::new()
                    .child(ConstrainedBox::new(
                        BoxConstraints::new(0, label_width, 1, 1),
                        Text::line(label)
                            .style(dim.clone())
                            .overflow(TextOverflow::Clip),
                    ))
                    .child(ConstrainedBox::new(
                        BoxConstraints::new(0, constraints.max_width - label_width, 1, 1),
                        IntrinsicWidth::new(field.clone()),
                    ))
                    .child(Flexible::new(1, status.clone()))
                    .into()
            });
            let mut line = Row::new();
            if indent > 0 {
                line = line.child(SizedBox::new(Some(indent), None, None));
            }
            let line = line.child(Expanded::new(1, words));
            FocusScope::new(SizedBox::new(None, Some(1), Some(line.into()))).into()
        })
        .into()
    }
}

/// The words after the query. The field measures a cell for its caret, which stands for the
/// first blank of each.
fn status(
    table: &'static strings::Strings,
    status: SearchStatus,
    tokens: &Tokens,
    dim: &Style,
) -> AnyWidget {
    let after_caret = |s: &'static str| s.strip_prefix(' ').unwrap_or(s);
    let spans = match status {
        SearchStatus::Idle => Vec::new(),
        SearchStatus::Searching => vec![Span::styled(after_caret(table.searching), dim.clone())],
        SearchStatus::Match => vec![
            Span::styled(after_caret(table.gap), dim.clone()),
            Span::styled(table.accept_key, tokens.bold()),
            Span::styled(table.accept, dim.clone()),
            Span::styled(table.between, dim.clone()),
            Span::styled(table.cancel_key, tokens.bold()),
            Span::styled(table.cancel, dim.clone()),
        ],
        SearchStatus::NoMatch => vec![Span::styled(after_caret(table.no_match), tokens.error())],
    };
    Text::rich_line(spans).overflow(TextOverflow::Clip).into()
}
