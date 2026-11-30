//! The strings of the composer's footer rows: a table per locale, read through `of(cx)`; `EN` is
//! the oracle's text byte for byte (`chat_composer/history_search.rs`,
//! `history_search_footer_line`). Nothing else in this directory holds user-visible text (the
//! rules test `adr010_no_user_visible_literal_outside_the_string_tables`).

use rtwk::l10n::DependCx;

use crate::l10n::Tables;
use crate::l10n::lang;

/// The strings of the footer while Ctrl+R's search is open: the label before the query, the
/// words after it by where the search stands, and the two keys of a match with their words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strings {
    pub label: &'static str,
    pub searching: &'static str,
    pub no_match: &'static str,
    pub gap: &'static str,
    pub accept_key: &'static str,
    pub accept: &'static str,
    pub between: &'static str,
    pub cancel_key: &'static str,
    pub cancel: &'static str,
}

/// English: the oracle's text.
pub const EN: Strings = Strings {
    label: "reverse-i-search: ",
    searching: "  searching",
    no_match: "  no match",
    gap: "  ",
    accept_key: "enter",
    accept: " accept",
    between: " \u{b7} ",
    cancel_key: "esc",
    cancel: " cancel",
};

static TABLES: Tables<Strings> = Tables::english(&EN);

/// The table of the locale below `cx`.
pub fn of(cx: &mut impl DependCx) -> &'static Strings {
    TABLES.pick(lang(cx))
}
