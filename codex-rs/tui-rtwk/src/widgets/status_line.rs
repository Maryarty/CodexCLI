//! The configurable status line: items (the oracle's `StatusLineItem` ids, in
//! the order the config gives) joined by ` · `, each in the colour of its
//! accent when the colours are on and in the secondary style when off. One
//! widget for the footer's line and, later, the terminal title setting.
//! Oracle: `bottom_pane/status_line_style.rs` (`status_line_from_segments`,
//! `StatusLineAccent::for_item`, `fallback_color`).

use rtwk::controls::KeyHintsBar;
use rtwk::focus::KeyCombo;
use rtwk::layout::{
    BoxConstraints, ConstrainedBox, EdgeInsets, Expanded, MainAxisSize, Padding, Row,
};
use rtwk::style::{Attrs, Color, Span, Style};
use rtwk::text::TextOverflow;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, LayoutBuilder};

use crate::app::theme::Tokens;
use crate::widgets::adaptive_row::{Adaptive, Give};

/// `STATUS_LINE_SEPARATOR`.
pub const SEPARATOR: &str = " \u{b7} ";

/// The colour family of an item (`StatusLineAccent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Accent {
    Model,
    Path,
    Branch,
    State,
    Usage,
    Limit,
    Metadata,
    Mode,
    Thread,
    Progress,
}

impl Accent {
    /// `StatusLineAccent::for_item`, by the id the config writes.
    fn of(id: &str) -> Self {
        match id {
            "model"
            | "model-name"
            | "model-with-reasoning"
            | "provider"
            | "model-provider"
            | "reasoning" => Self::Model,
            "current-dir" | "project-name" | "project" | "project-root" => Self::Path,
            "git-branch" | "pull-request-number" | "branch-changes" => Self::Branch,
            "run-state" | "status" => Self::State,
            "context-remaining"
            | "context-used"
            | "context-usage"
            | "context-window-size"
            | "used-tokens"
            | "total-input-tokens"
            | "total-output-tokens"
            | "thread-credits"
            | "estimated-thread-cost" => Self::Usage,
            "five-hour-limit" | "weekly-limit" => Self::Limit,
            "codex-version" | "hostname" | "thread-id" | "session-id" | "profile" => Self::Metadata,
            "fast-mode" | "daybreak" | "raw-output" | "permissions" | "approval-mode"
            | "approval" => Self::Mode,
            "thread-name" | "thread-title" | "workspace-headline" => Self::Thread,
            "task-progress" => Self::Progress,
            _ => Self::Metadata,
        }
    }

    /// `fallback_color` (cyan, green, magenta) as the theme's own colours.
    fn style(self, tokens: &Tokens) -> Style {
        match self {
            Self::Model | Self::State | Self::Metadata | Self::Mode => tokens.info(),
            Self::Path | Self::Usage | Self::Progress => tokens.success(),
            Self::Branch | Self::Limit | Self::Thread => tokens.accent(),
        }
    }
}

/// The style of the item `id` (`status_line_from_segments`): its accent with
/// the colours on, the secondary style (`secondary_text_style`) without; the
/// pull request number is underlined as a link.
pub fn item_style(id: &str, colors: bool, tokens: &Tokens) -> Style {
    let style = if colors {
        Accent::of(id).style(tokens)
    } else {
        tokens.dim()
    };
    if id == "pull-request-number" {
        style.attrs(Attrs::UNDERLINE)
    } else {
        style
    }
}

/// The colour of the thread `id` (`thread_color`): the accent of the theme's palette at its slot.
pub fn thread_color<S>(cx: &mut rtwk::Cx<'_, S>, id: Option<&str>) -> Option<Color> {
    let theme = rtwk::style::Theme::of(cx);
    crate::app::theme::ThreadPalette::of(&theme).color(id?)
}

/// The spans of the line of `items` (id and text, in order), empty when there
/// are none (`status_line_from_segments` returns `None`). Control characters
/// are dropped from the texts; with the colours on, `thread` is the colour of the
/// thread's name and title.
pub fn status_spans<I, S>(
    items: I,
    colors: bool,
    tokens: &Tokens,
    thread: Option<Color>,
    link: impl Fn(&str) -> Option<String>,
) -> Vec<Span>
where
    I: IntoIterator<Item = (S, String)>,
    S: AsRef<str>,
{
    let mut spans = Vec::new();
    for (id, text) in items {
        if !spans.is_empty() {
            spans.push(Span::styled(SEPARATOR, tokens.dim()));
        }
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        // the thread's own colour on its name (`thread_color`), with the colours on
        let style = match thread {
            Some(color) if colors && matches!(id.as_ref(), "thread-name" | "thread-title") => {
                item_style(id.as_ref(), colors, tokens).fg(color)
            }
            _ => item_style(id.as_ref(), colors, tokens),
        };
        // the pull request number opens its page (`status_line_hyperlink`)
        let style = match link(id.as_ref()) {
            Some(url) => style.link(url),
            None => style,
        };
        spans.push(Span::styled(text, style));
    }
    spans
}

/// The line of `items`, or `None` when there are none, three rows at most
/// (the title setup's preview; the footer's own rows follow the room left,
/// `footer::StatusRows`).
pub fn status_line<I, S>(items: I, colors: bool, tokens: &Tokens) -> Option<AnyWidget>
where
    I: IntoIterator<Item = (S, String)>,
    S: AsRef<str>,
{
    let spans = status_spans(items, colors, tokens, None, |_| None);
    (!spans.is_empty()).then(|| {
        Text::rich(spans)
            .max_lines(Some(3))
            .overflow(TextOverflow::Ellipsis)
            .into()
    })
}

/// What `warning_notice` is made of: the texts (the screen's string table)
/// and the styles.
pub struct Notice<'a> {
    pub badge: &'a str,
    pub singular: &'a str,
    pub plural: &'a str,
    pub key: &'a str,
    pub view: &'a str,
    pub accent: Style,
    pub secondary: Style,
    pub key_style: Style,
}

/// Builds the three warning-badge spellings (full, compact, count-only) as `KeyHintsBar` + `Row`
/// widgets so `Adaptive` picks the widest fit by intrinsic width without hand cell measurement.
/// `key_combo` is the keymap combo name pressed on click (e.g. from `keymap::names`), while
/// `key_label` is the displayed key text.
#[allow(clippy::too_many_arguments)]
pub fn warning_forms(
    badge: &str,
    full_label: String,
    count_label: String,
    key_combo: Option<&str>,
    key_label: &str,
    view: &str,
    accent: Style,
    secondary: Style,
    key_style: Style,
) -> [AnyWidget; 3] {
    let combo = key_combo.filter(|name| KeyCombo::parse(name).is_ok());
    let sep = || Text::rich_line(vec![Span::styled(SEPARATOR, secondary.clone())]);
    let badge_text = |text: String| -> AnyWidget {
        if let (Some(trimmed), Some(combo)) = (badge.strip_suffix(' '), combo) {
            let trimmed = trimmed.to_owned();
            KeyHintsBar::from_pairs([(combo.to_owned(), text)])
                .key_label(move |_| trimmed.clone())
                .key_style(secondary.clone())
                .hint_style(accent.clone())
                .pressable(true)
                .into()
        } else {
            Text::rich_line(vec![
                Span::styled(badge.to_owned(), secondary.clone()),
                Span::styled(text, accent.clone()),
            ])
            .into()
        }
    };
    let key_view: AnyWidget = if let (Some(trimmed), Some(combo)) = (view.strip_prefix(' '), combo)
    {
        let label = key_label.to_owned();
        KeyHintsBar::from_pairs([(combo.to_owned(), trimmed.to_owned())])
            .key_label(move |_| label.clone())
            .key_style(key_style.clone())
            .hint_style(secondary.clone())
            .pressable(true)
            .into()
    } else {
        Text::rich_line(vec![
            Span::styled(key_label.to_owned(), key_style.clone()),
            Span::styled(view.to_owned(), secondary.clone()),
        ])
        .into()
    };
    let key_only: AnyWidget = if let Some(combo) = combo {
        let label = key_label.to_owned();
        KeyHintsBar::from_pairs([(combo.to_owned(), "")])
            .show_unhinted(true)
            .key_label(move |_| label.clone())
            .key_style(key_style)
            .pressable(true)
            .into()
    } else {
        Text::rich_line(vec![Span::styled(key_label.to_owned(), key_style)]).into()
    };
    let only = badge_text(count_label);
    let full: AnyWidget = Row::new()
        .main_axis_size(MainAxisSize::Min)
        .child(badge_text(full_label))
        .child(sep())
        .child(key_view)
        .into();
    let compact: AnyWidget = Row::new()
        .main_axis_size(MainAxisSize::Min)
        .child(only.clone())
        .child(sep())
        .child(key_only)
        .into();
    [full, compact, only]
}

impl Notice<'static> {
    /// The three spellings of `warning_labels` (full, compact, count) built via [`warning_forms`]
    /// with a trailing 1-cell margin for right-edge placement.
    fn forms(&self, count: usize) -> [AnyWidget; 3] {
        let word = if count == 1 {
            self.singular
        } else {
            self.plural
        };
        let [full, compact, only] = warning_forms(
            self.badge,
            format!("{count} {word}"),
            count.to_string(),
            Some(self.key),
            self.key,
            self.view,
            self.accent.clone(),
            self.secondary.clone(),
            self.key_style.clone(),
        );
        let pad = |form: AnyWidget| -> AnyWidget {
            Padding::new(EdgeInsets::only(0, 0, 1, 0), form).into()
        };
        [pad(full), pad(compact), pad(only)]
    }
}

/// `footer` with the oracle's warning notice at its right (`warning_notice_layout`):
/// half the width (at least 14) of what is left after the clear cell at the
/// edge is its budget; the full label, else the compact one, else the count;
/// none when not even the count fits.
pub fn with_warning_notice(footer: AnyWidget, count: usize, notice: Notice<'static>) -> AnyWidget {
    if count == 0 {
        return footer;
    }
    let adaptive: AnyWidget = Adaptive::new(notice.forms(count), Give::default()).into();
    LayoutBuilder::new(move |_, constraints| {
        let available = (constraints.max_width - 1).max(0);
        if available == 0 {
            return footer.clone();
        }
        let budget = (available / 2).max(14).min(available);
        let right = ConstrainedBox::new(BoxConstraints::new(0, budget + 1, 0, 1), adaptive.clone());
        Row::new()
            .child(Expanded::new(1, footer.clone()))
            .child(right)
            .into()
    })
    .into()
}
