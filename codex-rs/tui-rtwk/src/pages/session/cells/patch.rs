// cell: Item::Patch(_)
//! The patch cell (oracle `diff_render.rs` `render_changes_block`, history_cell
//! `PatchHistoryCell` and `PatchApplyFailureCell`): a summary header, one block
//! per file and its numbered lines. Flutter: a `Column` of `Row`s, each diff
//! line a fixed gutter `Text` beside an `Expanded` text that wraps between
//! graphemes (`TextWrap::Grapheme`, the oracle's hard wrap); the hunks come
//! from rtwk-rich's `Diff::parse`, the colours from the syntax highlighter.
//! The cell discloses (transcript_view/layout.rs `activity_layout`): compact,
//! three changed lines a file, until it is tapped or the transcript is
//! detailed (a `StatefulWidget` holding `expanded`, like an `ExpansionTile`).

use std::borrow::Cow;
use std::sync::Arc;

use rtwk::layout::{
    BoxConstraints, ColoredBox, Column, ConstrainedBox, CrossAxisAlignment, EdgeInsets, Expanded,
    MainAxisSize, Padding, Row, SizedBox, UNBOUNDED,
};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::TextWrap;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};
use rtwk_rich::diff::{Diff, DiffLineKind};
use rtwk_rich::highlight::{Highlighter, Language, SyntaxTheme, language_named};

use codex_tui_core::threads::{PatchActivity, PatchChange, PatchKind, ToolStatus};

use crate::app::theme::Tokens;

use super::dispatch::{CellEnv, Place, below};
use super::strings::Strings;
use super::text::{Env, Part};
use codex_tui_core::threads::Item;

/// oracle activity_preview.rs `DETAIL_PREVIEW_LINES`.
const PREVIEW_LINES: usize = 3;

/// One patch item of the transcript.
#[derive(Clone, PartialEq)]
pub struct PatchCell {
    pub activity: Arc<PatchActivity>,
    pub cwd: Option<String>,
    /// The detailed transcript shows every line and no control.
    pub detailed: bool,
}

struct HighlightedLine {
    number: usize,
    kind: DiffLineKind,
    text: String,
    spans: Vec<Span>,
}

struct CachedChange {
    gutter: usize,
    hunks: Vec<Vec<HighlightedLine>>,
}

struct CachedPatch {
    activity: Arc<PatchActivity>,
    syntax: SyntaxTheme,
    changes: Vec<CachedChange>,
}

#[derive(Default)]
pub struct PatchCellState {
    expanded: bool,
    cache: Option<CachedPatch>,
}

impl PatchCellState {
    fn sync(&mut self, activity: &Arc<PatchActivity>, syntax: SyntaxTheme) {
        if self.cache.as_ref().is_some_and(|c| {
            (Arc::ptr_eq(&c.activity, activity) || c.activity == *activity) && c.syntax == syntax
        }) {
            return;
        }
        let changes = if activity.recorded_failure() || activity.changes.is_empty() {
            Vec::new()
        } else {
            activity
                .changes
                .iter()
                .map(|change| highlight_change(change, &syntax))
                .collect()
        };
        self.cache = Some(CachedPatch {
            activity: activity.clone(),
            syntax,
            changes,
        });
    }
}

impl StatefulWidget for PatchCell {
    type State = PatchCellState;

    fn create_state(&self) -> PatchCellState {
        PatchCellState::default()
    }
}

impl State for PatchCellState {
    type Widget = PatchCell;
    type Msg = bool;

    fn did_change_dependencies(&mut self, widget: &PatchCell, cx: &mut Cx<'_, Self>) {
        let syntax = SyntaxTheme::of(cx);
        self.sync(&widget.activity, syntax);
    }

    fn did_update_widget(&mut self, old: &PatchCell, widget: &PatchCell, cx: &mut Cx<'_, Self>) {
        if !Arc::ptr_eq(&old.activity, &widget.activity) && old.activity != widget.activity {
            let syntax = self
                .cache
                .as_ref()
                .map_or_else(|| SyntaxTheme::of(cx), |c| c.syntax.clone());
            self.sync(&widget.activity, syntax);
        }
    }

    fn update(&mut self, expanded: bool, _: &PatchCell, _: &mut Cx<'_, Self>) -> Rebuild {
        self.expanded = expanded;
        Rebuild::Yes
    }

    fn build(&self, widget: &PatchCell, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let strings = super::strings::of(cx);
        let activity = &widget.activity;
        let expanded = widget.detailed || super::disclosure::expanded(cx, self.expanded);
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch);
        let has_changes = !activity.recorded_failure() && !activity.changes.is_empty();
        if has_changes {
            let cached = self
                .cache
                .as_ref()
                .map(|c| c.changes.as_slice())
                .unwrap_or(&[]);
            let summary = patch_cached(
                activity,
                cached,
                &tokens,
                strings,
                widget.cwd.as_deref(),
                (!expanded).then_some(PREVIEW_LINES),
            );
            column = column.child(if widget.detailed {
                summary
            } else {
                let label = if expanded {
                    strings.hide_details
                } else {
                    strings.show_details
                };
                super::disclosure::disclosing(
                    cx,
                    summary,
                    label,
                    tokens.dim().attrs(Attrs::DIM),
                    expanded,
                )
            });
        }
        if activity.status == ToolStatus::Failed {
            // oracle tool_lifecycle.rs: a failed item adds a failure cell; the
            // wire item carries no stderr.
            if has_changes {
                column = column.child(Text::new(strings.gap));
            }
            column = column
                .child(failure_title(&tokens, strings))
                .child(Text::rich(vec![
                    Span::styled(strings.file_branch, tokens.dim()),
                    Span::styled(strings.error_unavailable, tokens.dim().attrs(Attrs::DIM)),
                ]));
        }
        column.into()
    }
}

impl_widget!(stateful eq PatchCell);

fn failure_title(tokens: &Tokens, strings: &Strings) -> Text {
    Text::new(strings.patch_failed).style(tokens.accent().attrs(Attrs::BOLD))
}

/// The styles one patch cell paints with.
pub struct PatchStyles<'a> {
    pub tokens: &'a Tokens,
    pub syntax: &'a SyntaxTheme,
    pub strings: &'a Strings,
    /// The session's working directory: paths below it are shown relative.
    pub cwd: Option<&'a str>,
}

/// The summary block; `preview` keeps that many screen rows a file and leaves
/// the context out (oracle `create_diff_preview_with_links`).
pub fn patch(
    activity: &PatchActivity,
    styles: &PatchStyles<'_>,
    preview: Option<usize>,
) -> AnyWidget {
    let cached: Vec<CachedChange> = activity
        .changes
        .iter()
        .map(|change| highlight_change(change, styles.syntax))
        .collect();
    patch_cached(
        activity,
        &cached,
        styles.tokens,
        styles.strings,
        styles.cwd,
        preview,
    )
}

fn patch_cached(
    activity: &PatchActivity,
    cached: &[CachedChange],
    tokens: &Tokens,
    strings: &Strings,
    cwd: Option<&str>,
    preview: Option<usize>,
) -> AnyWidget {
    let mut column = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch);
    let counts: Vec<_> = activity.changes.iter().map(PatchChange::counts).collect();
    column = column.child(Text::rich(header_spans(
        activity,
        &counts,
        cwd,
        strings,
        Some(tokens),
    )));
    let single = activity.changes.len() == 1;
    for (index, (change, highlighted)) in activity.changes.iter().zip(cached).enumerate() {
        if index > 0 {
            column = column.child(SizedBox::new(None, Some(1), None));
        }
        if !single {
            column = column.child(Text::rich(file_spans(
                change,
                counts[index],
                cwd,
                strings,
                Some(tokens),
            )));
        }
        let lines = render_change_lines(highlighted, tokens, strings, preview.is_some());
        match preview {
            // The oracle stops at `limit` screen rows a file, a wrapped line
            // counting for each row it takes (`lines.truncate(limit)` after
            // wrapping): a column under a maximum height whose clip is meant.
            Some(limit) => {
                let mut rows = Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .overflow_intended(true);
                for line in lines {
                    rows = rows.child(line);
                }
                column = column.child(ConstrainedBox::new(
                    BoxConstraints::new(0, UNBOUNDED, 0, limit as i32),
                    rows,
                ));
            }
            None => {
                for line in lines {
                    column = column.child(line);
                }
            }
        }
    }
    column.into()
}

fn header_spans(
    activity: &PatchActivity,
    counts: &[(usize, usize)],
    cwd: Option<&str>,
    strings: &Strings,
    tokens: Option<&Tokens>,
) -> Vec<Span> {
    let mut header = vec![Span::styled(
        strings.bullet,
        tokens.map(Tokens::dim).unwrap_or_default(),
    )];
    if let [change] = activity.changes.as_slice() {
        let verb = match change.kind {
            PatchKind::Add => strings.added,
            PatchKind::Delete => strings.deleted,
            PatchKind::Update { .. } => strings.edited,
        };
        header.push(Span::styled(
            verb,
            tokens.map(Tokens::bold).unwrap_or_default(),
        ));
        header.push(Span::new(strings.gap));
        header.extend(path_spans(change, cwd, strings));
        header.push(Span::new(strings.gap));
        header.extend(count_spans(counts[0], strings, tokens));
    } else {
        let (added, removed) = counts
            .iter()
            .fold((0, 0), |(a, r), (added, removed)| (a + added, r + removed));
        let noun = if activity.changes.len() == 1 {
            strings.file
        } else {
            strings.files
        };
        header.push(Span::styled(
            strings.edited,
            tokens.map(Tokens::bold).unwrap_or_default(),
        ));
        header.push(Span::new(strings.gap));
        header.push(Span::new(activity.changes.len().to_string()));
        header.push(Span::new(strings.gap));
        header.push(Span::new(noun));
        header.push(Span::new(strings.gap));
        header.extend(count_spans((added, removed), strings, tokens));
    }
    header
}

fn file_spans(
    change: &PatchChange,
    counts: (usize, usize),
    cwd: Option<&str>,
    strings: &Strings,
    tokens: Option<&Tokens>,
) -> Vec<Span> {
    let mut row = vec![Span::styled(
        strings.file_branch,
        tokens.map(Tokens::dim).unwrap_or_default(),
    )];
    row.extend(path_spans(change, cwd, strings));
    row.push(Span::new(strings.gap));
    row.extend(count_spans(counts, strings, tokens));
    row
}

fn path_spans(change: &PatchChange, cwd: Option<&str>, strings: &Strings) -> Vec<Span> {
    let mut spans = vec![Span::new(display_path(&change.path, cwd))];
    if let PatchKind::Update {
        move_path: Some(to),
    } = &change.kind
    {
        spans.push(Span::new(strings.moved_to));
        spans.push(Span::new(display_path(to, cwd)));
    }
    spans
}

/// oracle `display_path_for`: a path below the working directory relative to
/// it, any other as it came.
fn display_path(path: &str, cwd: Option<&str>) -> String {
    cwd.and_then(|cwd| path.strip_prefix(cwd))
        .and_then(|rest| rest.strip_prefix(['/', '\\']))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(path)
        .to_owned()
}

/// oracle `render_line_count_summary`: `(+a -r)`, the numbers green and red.
fn count_spans(
    (added, removed): (usize, usize),
    strings: &Strings,
    tokens: Option<&Tokens>,
) -> Vec<Span> {
    let added_style = tokens.map(Tokens::success).unwrap_or_default();
    let removed_style = tokens.map(Tokens::error).unwrap_or_default();
    vec![
        Span::new(strings.count_open),
        Span::styled(strings.plus, added_style.clone()),
        Span::styled(added.to_string(), added_style),
        Span::new(strings.gap),
        Span::styled(strings.minus, removed_style.clone()),
        Span::styled(removed.to_string(), removed_style),
        Span::new(strings.count_close),
    ]
}

/// oracle diff_render.rs `TAB_REPLACEMENT`: a tab in a diff line is four blanks (the
/// content rule, so the lexer's offsets and the painted text agree).
const TAB_REPLACEMENT: &str = "    ";

fn expand_tabs(text: &str) -> Cow<'_, str> {
    if text.contains('\t') {
        Cow::Owned(text.replace('\t', TAB_REPLACEMENT))
    } else {
        Cow::Borrowed(text)
    }
}

/// One numbered line in the oracle's order: number, sign, text.
struct Numbered<'a> {
    number: usize,
    kind: DiffLineKind,
    text: Cow<'a, str>,
}

/// File extension to syntax language (oracle `render/highlight.rs` `find_syntax` aliases):
/// CUDA and C++ module extensions map to C++.
fn language_for_extension(extension: &str) -> &'static Language {
    let lower = extension.to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "csharp" | "c-sharp" => "c#",
        "cu" | "cuh" | "cppm" | "cxxm" | "ixx" => "cpp",
        "golang" => "go",
        "python3" => "python",
        "shell" => "bash",
        _ => extension,
    };
    language_named(mapped)
}

fn highlight_change(change: &PatchChange, syntax: &SyntaxTheme) -> CachedChange {
    let path = match &change.kind {
        PatchKind::Update {
            move_path: Some(to),
        } => to.as_str(),
        _ => change.path.as_str(),
    };
    let language = path
        .rsplit_once('.')
        .map(|(_, extension)| language_for_extension(extension));
    with_numbered_hunks(change, |hunks| {
        let widest = hunks
            .iter()
            .flatten()
            .map(|line| line.number)
            .max()
            .unwrap_or_default();
        let gutter = widest.max(1).to_string().len();
        let cached_hunks = hunks
            .iter()
            .map(|hunk| {
                let source: String = hunk
                    .iter()
                    .map(|line| line.text.as_ref())
                    .collect::<Vec<_>>()
                    .join("\n");
                let lexer = language.map(|language| Highlighter::new(language, &source));
                hunk.iter()
                    .enumerate()
                    .map(|(row, line)| {
                        let spans = lexer
                            .as_ref()
                            .map(|lexer| {
                                syntax
                                    .spans(line.text.as_ref(), lexer.tokens(row))
                                    .into_iter()
                                    .map(|span| Span::styled(span.text, span.style))
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        HighlightedLine {
                            number: line.number,
                            kind: line.kind,
                            text: line.text.to_string(),
                            spans,
                        }
                    })
                    .collect()
            })
            .collect();
        CachedChange {
            gutter,
            hunks: cached_hunks,
        }
    })
}

fn render_change_lines(
    change: &CachedChange,
    tokens: &Tokens,
    strings: &Strings,
    changed_only: bool,
) -> Vec<AnyWidget> {
    let gutter = change.gutter;
    let mut out = Vec::new();
    for (index, hunk) in change.hunks.iter().enumerate() {
        if index > 0 {
            let left = (strings.diff_indent.len() + gutter + 1) as i32;
            out.push(
                Padding::new(
                    EdgeInsets::only(left, 0, 0, 0),
                    Text::new(strings.hunk_gap).style(tokens.dim()),
                )
                .into(),
            );
        }
        for line in hunk {
            // The preview leaves the context out (diff_render.rs
            // `render_change_with_preview`), after it measured and
            // highlighted the whole hunk.
            if changed_only && line.kind == DiffLineKind::Context {
                continue;
            }
            let sign = line_sign(line.kind, strings);
            let sign_style = match line.kind {
                DiffLineKind::Added => tokens.success(),
                DiffLineKind::Removed => tokens.error(),
                DiffLineKind::Context => Style::new(),
            };
            let body = if !line.spans.is_empty() {
                line.spans.clone()
            } else {
                vec![Span::styled(line.text.clone(), sign_style.clone())]
            };
            let row_widget: AnyWidget = Row::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(Text::line(strings.diff_indent))
                .child(Text::line(format!("{:>gutter$}", line.number)).style(tokens.dim()))
                .child(Text::rich_line(vec![
                    Span::new(strings.gap),
                    Span::styled(sign, sign_style),
                ]))
                .child(Expanded::new(1, Text::rich(body).wrap(TextWrap::Grapheme)))
                .into();
            // oracle `style_line_bg_for`: the whole row, indent to the right edge, is tinted.
            out.push(match line.kind {
                DiffLineKind::Added => ColoredBox::new(tokens.diff_line(true), row_widget).into(),
                DiffLineKind::Removed => {
                    ColoredBox::new(tokens.diff_line(false), row_widget).into()
                }
                DiffLineKind::Context => row_widget,
            });
        }
    }
    out
}

fn with_numbered_hunks<R>(change: &PatchChange, read: impl FnOnce(&[Vec<Numbered<'_>>]) -> R) -> R {
    let mut hunks: Vec<Vec<Numbered<'_>>> = Vec::new();
    let parsed;
    match change.kind {
        PatchKind::Add | PatchKind::Delete => {
            let kind = if change.kind == PatchKind::Add {
                DiffLineKind::Added
            } else {
                DiffLineKind::Removed
            };
            hunks.push(
                change
                    .diff
                    .lines()
                    .enumerate()
                    .map(|(index, text)| Numbered {
                        number: index + 1,
                        kind,
                        text: expand_tabs(text),
                    })
                    .collect(),
            );
        }
        PatchKind::Update { .. } => {
            parsed = Diff::parse(&change.diff);
            for file in &parsed.files {
                for hunk in &file.hunks {
                    hunks.push(
                        hunk.lines
                            .iter()
                            .map(|line| Numbered {
                                number: match line.kind {
                                    DiffLineKind::Removed => line.old_number,
                                    _ => line.new_number,
                                }
                                .unwrap_or_default(),
                                kind: line.kind,
                                text: expand_tabs(line.text.as_str()),
                            })
                            .collect(),
                    );
                }
            }
        }
    }
    read(&hunks)
}

fn line_sign(kind: DiffLineKind, strings: &Strings) -> &'static str {
    match kind {
        DiffLineKind::Added => strings.plus,
        DiffLineKind::Removed => strings.minus,
        DiffLineKind::Context => strings.gap,
    }
}

/// Every text node of the full diff, in the virtual list's selection order.
pub(super) fn texts(
    activity: &PatchActivity,
    cwd: Option<&str>,
    env: &Env<'_>,
    inline: bool,
) -> Vec<Part> {
    let strings = env.cells;
    let recorded_failure = activity.recorded_failure();
    let changes = if recorded_failure {
        &[]
    } else {
        activity.changes.as_slice()
    };
    let span_text = |spans: Vec<Span>| {
        Part::text(
            spans
                .into_iter()
                .map(|span| span.text.to_string())
                .collect::<String>(),
        )
    };
    let mut parts = Vec::new();
    if !changes.is_empty() {
        let counts: Vec<_> = changes.iter().map(PatchChange::counts).collect();
        parts.push(span_text(header_spans(
            activity, &counts, cwd, strings, None,
        )));
        if !env.detailed && !env.expanded {
            // The remaining nodes are clipped by painted rows per file. The
            // summary is a selectable prefix at every width.
            return parts;
        }
        for (index, change) in changes.iter().enumerate() {
            if changes.len() > 1 {
                parts.push(span_text(file_spans(
                    change,
                    counts[index],
                    cwd,
                    strings,
                    None,
                )));
            }
            with_numbered_hunks(change, |hunks| {
                let widest = hunks
                    .iter()
                    .flatten()
                    .map(|line| line.number)
                    .max()
                    .unwrap_or_default();
                let gutter = widest.max(1).to_string().len();
                for (index, hunk) in hunks.iter().enumerate() {
                    if index != 0 {
                        parts.push(Part::text(strings.hunk_gap));
                    }
                    for line in hunk {
                        parts.extend([
                            Part::text(strings.diff_indent),
                            Part::text(format!("{:>gutter$}", line.number)),
                            Part::text(format!("{}{}", strings.gap, line_sign(line.kind, strings))),
                            Part::text(line.text.as_ref()),
                        ]);
                    }
                }
            });
        }
        if !env.detailed {
            parts.extend(super::disclosure::parts(strings.hide_details));
        }
    }
    if activity.status == ToolStatus::Failed {
        if !changes.is_empty() {
            parts.push(Part::text(strings.gap));
        }
        parts.push(Part::text(strings.patch_failed));
        if !recorded_failure || !inline {
            parts.push(Part::text(format!(
                "{}{}",
                strings.file_branch, strings.error_unavailable
            )));
        }
    }
    parts
}

/// A file edit.
/// The cell of `item` when it is this file's (`cell_list!`).
pub fn view(item: &Item, env: &CellEnv<'_>, place: &Place) -> AnyWidget {
    let Item::Patch(activity) = item else {
        return AnyWidget::default();
    };
    if activity.recorded_failure() && place.inline_room.is_some() {
        return below(place.separator, failure_title(env.tokens, env.cells).into());
    }
    below(
        place.separator,
        PatchCell {
            activity: activity.clone(),
            cwd: env.cwd.map(str::to_owned),
            detailed: env.detailed,
        }
        .into(),
    )
}
