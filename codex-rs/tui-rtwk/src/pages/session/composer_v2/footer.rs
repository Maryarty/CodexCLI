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
use rtwk::StatelessWidget;
use rtwk::editing::EditingKeys;
use rtwk::editing::TextField;
use rtwk::focus::FocusScope;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::IgnorePointer;
use rtwk::impl_widget;
use rtwk::layout::Flexible;
use rtwk::layout::IntrinsicWidth;
use rtwk::layout::Row;
use rtwk::layout::SizedBox;
use rtwk::style::Attrs;
use rtwk::style::Span;
use rtwk::style::Style;
use rtwk::text::TextOverflow;
use rtwk::widgets::Text;

use codex_tui_core::kit::history::SearchStatus;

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
    pub slot: AnyWidget,
}

impl_widget!(stateless ComposerFooter);

impl StatelessWidget for ComposerFooter {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        let (history, vim, slot) = (self.history.clone(), self.vim.clone(), self.slot.clone());
        ListenableBuilder::new(Rc::new(history.clone()), move |_, _| {
            if history.searching() {
                return HistorySearchFooter {
                    history: history.clone(),
                }
                .into();
            }
            let (vim, slot) = (vim.clone(), slot.clone());
            ListenableBuilder::new(Rc::new(vim.clone()), move |_, _| match vim.searching() {
                Some(_) => VimSearchFooter { vim: vim.clone() }.into(),
                None => slot.clone(),
            })
            .into()
        })
        .into()
    }
}

/// The row of Ctrl+R's search.
#[derive(Clone)]
pub struct HistorySearchFooter {
    pub history: HistoryController,
}

impl_widget!(stateless HistorySearchFooter);

impl StatelessWidget for HistorySearchFooter {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (table, tokens, km) = (strings::of(cx), Tokens::of(cx), keymap(cx));
        let history = self.history.clone();
        ListenableBuilder::new(Rc::new(self.history.clone()), move |_, _| {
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
            let field = IgnorePointer::new().child(IntrinsicWidth::new(field));
            let line = Row::new()
                .child(SizedBox::new(Some(INDENT), None, None))
                .child(
                    Text::line(table.label)
                        .style(dim.clone())
                        .overflow(TextOverflow::Clip),
                )
                .child(field)
                .child(Flexible::new(
                    1,
                    status(table, history.status(), &tokens, &dim),
                ));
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
