//! The `/status` card as a cell of the transcript (oracle `status/card.rs`
//! `StatusHistoryCell::content_lines`, under the `/status` the user typed):
//! the codex title, the usage link, then labelled rows.
//!
//! Flutter: a stateless widget over a `LayoutBuilder`: the width gives a
//! `Plan` (`plan.rs`), which draws the widgets, and gives the texts for the
//! selection and the copy picker.

use std::rc::Rc;

use rtwk::provider::{read, select};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::segmenter_of;
use rtwk::{AnyWidget, Cx, LayoutBuilder, StatelessWidget, impl_widget};

use codex_tui_core::features::FeatureStates;
use codex_tui_core::format::format_tokens_compact;
use codex_tui_core::screens::status::{Account, Figure, StatusSnapshot, UsageInterest};

use super::super::text::{Part, Room};
use super::plan::{Facts, plan};
use super::strings::{self, Strings};
use super::{facts, limits, usage};
use crate::app::theme::Tokens;
use crate::widgets::interest::Interest;

#[derive(Clone, Debug, PartialEq)]
pub struct StatusCell {
    pub snapshot: Rc<StatusSnapshot>,
    /// The limits are being read again: the rows that wait for them say so.
    pub refreshing: bool,
}

impl_widget!(stateless eq StatusCell);

impl StatelessWidget for StatusCell {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let look = Look {
            s: strings::of(cx),
            faint: tokens.dim().attrs(Attrs::DIM),
            accent: tokens.accent(),
            bold: tokens.bold(),
        };
        let snapshot = self.snapshot.clone();
        let refreshing = self.refreshing;
        // what this card holds of the thread's usage, by the number of the `/status` that made it
        let number = snapshot.number;
        let held = select::<FeatureStates, Option<Option<Figure>>, _>(cx, move |features| {
            features.thread_usage.card_figure(number)
        });
        let sheet = LayoutBuilder::new(move |cx, constraints| -> AnyWidget {
            let width = i32::max(constraints.max_width, 0);
            let facts = Facts {
                snapshot: &snapshot,
                refreshing,
                held: held.as_ref().map(Option::as_ref),
                look: &look,
                seg: segmenter_of(cx),
            };
            plan(width, &facts).widget()
        });
        // the card shows the usage of its thread: the feature asks for it for as long as it is drawn
        Interest::new(UsageInterest::Card(number), sheet).into()
    }
}

/// The words and the styles one build reads.
#[derive(Clone)]
pub(super) struct Look {
    pub(super) s: &'static Strings,
    /// Oracle `.dim()`.
    pub(super) faint: Style,
    /// The oracle's accent colour and the magenta of the typed command.
    pub(super) accent: Style,
    pub(super) bold: Style,
}

/// What a row's value is: spans of text, or a usage window.
pub(super) enum Value {
    Spans(Vec<Span>),
    Window {
        percent_left: i32,
        reset: Option<String>,
        details: Option<String>,
    },
}

pub(super) enum Entry {
    Row {
        label: String,
        value: Value,
    },
    Blank,
    /// A label the column is made wide enough for, with no row of its own (the oracle's
    /// `push_label` of what a figure will show).
    Reserve(String),
}

impl Look {
    /// The words with no styles: what a plan is read as text with.
    fn plain(s: &'static Strings) -> Look {
        Look {
            s,
            faint: Style::default(),
            accent: Style::default(),
            bold: Style::default(),
        }
    }
}

impl StatusCell {
    /// The status card's plain contents before terminal wrapping, for the copy picker.
    pub(crate) fn export_text<S: 'static>(
        snapshot: &StatusSnapshot,
        refreshing: bool,
        cx: &mut Cx<'_, S>,
    ) -> String {
        let figure = read::<FeatureStates, _>(cx)
            .thread_usage
            .card_figure(snapshot.number);
        let seg = segmenter_of(cx);
        let facts = Facts {
            snapshot,
            refreshing,
            held: figure.as_ref().map(Option::as_ref),
            look: &Look::plain(strings::of(cx)),
            seg,
        };
        plan(i32::MAX, &facts).copy_text(seg)
    }

    /// The status card's text nodes at the mounted width.
    pub(crate) fn texts(
        snapshot: &StatusSnapshot,
        refreshing: bool,
        held: Option<Option<&Figure>>,
        strings: &'static Strings,
        room: Room,
    ) -> Vec<Part> {
        let facts = Facts {
            snapshot,
            refreshing,
            held,
            look: &Look::plain(strings),
            seg: room.segmenter,
        };
        plan(room.width, &facts).texts()
    }
}

fn plain(text: impl Into<String>) -> Value {
    Value::Spans(vec![Span::new(text.into())])
}

/// The rows of the card in the oracle's order.
pub(super) fn entries(
    snapshot: &StatusSnapshot,
    refreshing: bool,
    held: Option<Option<&Figure>>,
    look: &Look,
) -> Vec<Entry> {
    let s = look.s;
    let row = |label: &str, value: Value| Entry::Row {
        label: label.to_string(),
        value,
    };
    let mut entries = Vec::new();
    if let Some(remote) = &snapshot.remote {
        let value = if remote.local_daemon {
            plain(s.server_local)
        } else {
            Value::Spans(vec![
                Span::new(remote.address.clone()),
                Span::styled(
                    s.parenthesised(&remote.version).to_string(),
                    look.faint.clone(),
                ),
            ])
        };
        entries.push(row(s.server, value));
        entries.push(Entry::Blank);
    }
    let mut model = vec![Span::new(
        snapshot
            .model
            .as_deref()
            .unwrap_or(s.model_loading)
            .to_owned(),
    )];
    let details = snapshot
        .reasoning
        .as_ref()
        .map(|reasoning| facts::model_details(s, reasoning))
        .unwrap_or_default();
    if !details.is_empty() {
        model.push(Span::styled(
            s.parenthesised(&details.join(s.details_separator))
                .to_string(),
            look.faint.clone(),
        ));
    }
    entries.push(row(s.model, Value::Spans(model)));
    if let Some(provider) = &snapshot.provider {
        entries.push(row(s.model_provider, plain(provider.clone())));
    }
    let home = snapshot.home.as_deref();
    entries.push(row(
        s.directory,
        plain(facts::directory(&snapshot.directory, home)),
    ));
    entries.push(row(
        s.permissions,
        plain(facts::permissions(s, &snapshot.permissions)),
    ));
    let agents = facts::agents(&snapshot.directory, home, &snapshot.agents);
    entries.push(row(
        s.agents,
        plain(if agents.is_empty() {
            s.agents_none.to_string()
        } else {
            agents.join(s.details_separator)
        }),
    ));
    if let Some(account) = &snapshot.account {
        entries.push(row(s.account, plain(facts::account(s, account))));
        if let Account::ChatGpt {
            workspace: Some(workspace),
            ..
        } = account
        {
            entries.push(row(s.workspace, plain(workspace.clone())));
        }
    }
    if let Some(name) = snapshot
        .thread_name
        .as_deref()
        .filter(|name| !name.is_empty())
    {
        entries.push(row(s.thread_name, plain(name)));
    }
    if let Some(mode) = &snapshot.collaboration_mode {
        entries.push(row(s.collaboration_mode, plain(mode.clone())));
    }
    if let Some(session) = &snapshot.session_id {
        entries.push(row(s.session, plain(session.clone())));
        // the `Forked from` row needs the session's own id to stand beside
        if let Some(forked) = &snapshot.forked_from {
            entries.push(row(s.forked_from, plain(forked.clone())));
        }
    }
    entries.push(Entry::Blank);
    // the token counters are hidden for ChatGPT subscribers
    if !matches!(snapshot.account, Some(Account::ChatGpt { .. })) {
        let tokens = &snapshot.tokens;
        entries.push(row(
            s.token_usage,
            Value::Spans(vec![
                Span::new(
                    s.tokens_head(&format_tokens_compact(tokens.blended_total()))
                        .to_string(),
                ),
                Span::styled(
                    s.tokens_detail(
                        &format_tokens_compact((tokens.input - tokens.cached_input).max(0)),
                        &format_tokens_compact(tokens.output),
                    )
                    .to_string(),
                    look.faint.clone(),
                ),
            ]),
        ));
    }
    if let Some(context) = &snapshot.context {
        entries.push(row(
            s.context_window,
            Value::Spans(vec![
                Span::new(s.context_head(context.percent_left).to_string()),
                Span::styled(
                    s.context_detail(
                        &format_tokens_compact(context.used),
                        &format_tokens_compact(context.window),
                    )
                    .to_string(),
                    look.faint.clone(),
                ),
            ]),
        ));
    }
    entries.extend(limits::entries(snapshot, refreshing, look));
    entries.extend(usage::entries(snapshot, held, look));
    entries
}
