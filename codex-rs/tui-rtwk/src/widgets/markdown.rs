//! The Markdown of the transcript as the oracle draws it. rtwk's `MarkdownView` differs from
//! the oracle's renderer in a few places the oracle's tests pin; the parsed tree is rewritten
//! before the view shows it (rtwk-rich takes no element builders):
//!
//! - headings keep their source markers: `## Title` is drawn with its two hashes in the
//!   heading's own style (markdown_render.rs `start_heading`; G73 in rtwk-gaps.md);
//! - line breaks, local file links and references to them: `inlines.rs`;
//! - TeX math (`$..$`, `$$..$$`, `\(..\)`, `\[..\]`) parses as a formula and the view draws it as
//!   Unicode (rtwk-math), unless the user's `tui.rendering.math` is off: every parse here takes
//!   the preference (`math`), and a widget that parses where it is built reads it
//!   (`math_preference`); `math.rs` is the text of a formula for the readers that do not mount
//!   the view;
//! - ```` ```mermaid ```` fences are drawn natively by `MarkdownView::mermaid` (rtwk-rich feature
//!   `mermaid`, fallback included, `CopyMode::Source` so selection copies the fence source),
//!   unless the user's `tui.rendering.mermaid` is off (`mermaid_preference`), in which case a
//!   declining fence builder keeps the plain code block;
//! - a web link's destination follows the host's terminal fact (`Markdown`); only a web
//!   address is a hyperlink (`http`, `https`: the oracle's `web_destination`).
//!
//! Flutter: `MarkdownBody(builders: {'h1': HeadingWithMarker(), 'a': LocalFileLink(cwd)})` under
//! a `Theme` that knows how links show. The view lays out, wraps and styles each rewritten
//! node as it does any text.

mod inlines;
pub(crate) mod math;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::rc::Rc;

use rtwk::gestures::CopyMode;
use rtwk::provider::Provider;
use rtwk::style::{Theme, ThemeData};
use rtwk::text::TextWrap;
use rtwk::{AnyWidget, Cx, Handler, State, StatefulWidget, Str, impl_widget};
use rtwk_rich::markdown::{
    Block, Definitions, Fence, FenceBuilders, LinkDestinations, ListIndent, ListSpacing,
    MarkdownLinkTap, MarkdownStream, MarkdownTheme, MarkdownView, MdExtensions, MermaidLinks,
    MermaidOptions, SoftBreaks, TableOverflow,
};

use codex_tui_core::app::facts::{Rendering, TuiSettings};
use codex_tui_core::data::links::LinkDisplay;

/// The Markdown extensions the oracle reads beyond rtwk's default: `HTML_BLOCKS` always (raw
/// HTML blocks keep their indentation verbatim), plus with `math` (the `tui.rendering.math`
/// preference) TeX math in dollars (`$..$`, `$$..$$`), brackets (`\(..\)`, `\[..\]`), and
/// multiline math blocks (`MATH_BLOCKS`), the forms of the oracle's `markdown_render/math.rs`.
/// Alerts and footnotes stay off: the oracle reads neither.
pub fn extensions(math: bool) -> MdExtensions {
    if math {
        MdExtensions::HTML_BLOCKS
            | MdExtensions::MATH
            | MdExtensions::MATH_BRACKETS
            | MdExtensions::MATH_BLOCKS
    } else {
        MdExtensions::HTML_BLOCKS
    }
}

/// A stream with no text yet that parses as the oracle reads Markdown (`extensions`).
pub fn empty_stream(math: bool) -> MarkdownStream {
    MarkdownStream::with_extensions(extensions(math))
}

/// Neutralizes multiline `$$` delimiters that `rtwk-rich`'s `MATH_BLOCKS` would otherwise leave
/// dangling as fresh openers (oversized `$$` blocks dropped past `MAX_SOURCE`, `$$` blocks whose
/// body embeds `$$` inside inline code, and closers of prose-prefixed `$$` openers).
pub(crate) fn safe_math_source(source: &str, math: bool) -> Cow<'_, str> {
    if !math || !source.contains("$$") {
        return Cow::Borrowed(source);
    }
    struct OpenDollar {
        start: usize,
        bytes: usize,
        backtick: Option<usize>,
        false_close: bool,
    }
    fn ends_unescaped_double_dollar(s: &str) -> bool {
        s.trim_end_matches([' ', '\t'])
            .strip_suffix("$$")
            .is_some_and(|before| before.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 0)
    }
    fn advance_backticks(s: &str, backtick: &mut Option<usize>) {
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                let start = i;
                while i < bytes.len() && bytes[i] == b'`' {
                    i += 1;
                }
                let run = i - start;
                match *backtick {
                    None => *backtick = Some(run),
                    Some(open) if open == run => *backtick = None,
                    Some(_) => {}
                }
            } else {
                i += 1;
            }
        }
    }
    fn has_unpaired_trailing_double_dollar(s: &str) -> bool {
        let trimmed = s.trim_end_matches([' ', '\t']);
        let Some(before) = trimmed.strip_suffix("$$") else {
            return false;
        };
        if before.is_empty()
            || before.ends_with('$')
            || before.bytes().rev().take_while(|&b| b == b'\\').count() % 2 != 0
        {
            return false;
        }
        let mut backtick = None;
        advance_backticks(before, &mut backtick);
        backtick.is_none() && !before.contains("$$")
    }

    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    let mut escape = vec![false; lines.len()];
    let mut fence: Option<(u8, usize)> = None;
    let mut open_dollar: Option<OpenDollar> = None;
    let mut rejected_prose: Option<usize> = None;
    let mut any = false;
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let lead = trimmed.bytes().take_while(|&b| b == b' ').count();
        let rest = &trimmed[lead..];
        if let Some((ch, len)) = fence {
            if lead <= 3 {
                let run = rest.bytes().take_while(|&b| b == ch).count();
                if run >= len && rest[run..].bytes().all(|b| b == b' ' || b == b'\t') {
                    fence = None;
                }
            }
            continue;
        }
        if let Some(mut open) = open_dollar.take() {
            let standalone_close = lead <= 3
                && rest
                    .strip_prefix("$$")
                    .is_some_and(|after| after.bytes().all(|b| b == b' ' || b == b'\t'));
            if standalone_close && open.backtick.is_none() {
                if open.bytes > rtwk_math::MAX_SOURCE || open.false_close {
                    escape[open.start] = true;
                    escape[i] = true;
                    any = true;
                }
                continue;
            }
            advance_backticks(rest, &mut open.backtick);
            if ends_unescaped_double_dollar(rest) {
                if open.backtick.is_some() {
                    open.false_close = true;
                } else {
                    if open.bytes > rtwk_math::MAX_SOURCE || open.false_close {
                        escape[open.start] = true;
                        any = true;
                    }
                    continue;
                }
            }
            open.bytes += trimmed.len() + 1;
            open_dollar = Some(open);
            continue;
        }
        if lead <= 3 {
            if let Some(ch @ (b'`' | b'~')) = rest.as_bytes().first().copied() {
                let run = rest.bytes().take_while(|&b| b == ch).count();
                if run >= 3 && (ch == b'~' || !rest[run..].contains('`')) {
                    fence = Some((ch, run));
                    rejected_prose = None;
                    continue;
                }
            }
            if let Some(after) = rest.strip_prefix("$$")
                && !after.starts_with('$')
                && !after.contains("$$")
            {
                let only_ws = after.bytes().all(|b| b == b' ' || b == b'\t');
                if only_ws && rejected_prose.is_some_and(|bytes| bytes <= rtwk_math::MAX_SOURCE) {
                    escape[i] = true;
                    any = true;
                    rejected_prose = None;
                    continue;
                }
                rejected_prose = None;
                let mut backtick = None;
                advance_backticks(after, &mut backtick);
                open_dollar = Some(OpenDollar {
                    start: i,
                    bytes: after.len() + 1,
                    backtick,
                    false_close: false,
                });
                continue;
            }
        }
        if let Some(bytes) = rejected_prose {
            let next = bytes + trimmed.len() + 1;
            rejected_prose = (next <= rtwk_math::MAX_SOURCE).then_some(next);
        } else if has_unpaired_trailing_double_dollar(rest) {
            rejected_prose = Some(0);
        }
    }
    if let Some(open) = open_dollar
        && open.bytes > rtwk_math::MAX_SOURCE
    {
        escape[open.start] = true;
        any = true;
    }
    if !any {
        return Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len() + 8);
    for (i, line) in lines.iter().enumerate() {
        if escape[i] {
            let lead = line.bytes().take_while(|&b| b == b' ').count();
            out.push_str(&line[..lead]);
            if let Some(rest) = line[lead..].strip_prefix("$$") {
                out.push_str("\\$\\$");
                out.push_str(rest);
            } else {
                out.push_str(&line[lead..]);
            }
        } else {
            out.push_str(line);
        }
    }
    Cow::Owned(out)
}

/// A stream that starts with `text`, parsed as the oracle reads Markdown (`extensions`).
pub fn stream(text: &str, math: bool) -> MarkdownStream {
    let text = safe_math_source(text, math);
    let mut stream = empty_stream(math);
    stream.add(&text);
    stream
}

/// A reader's optional activation handler for the links it draws.
#[derive(Clone, PartialEq)]
pub(crate) struct LinkTaps(pub Handler<MarkdownLinkTap>);

/// Whether the user's `tui.rendering.math` draws formulas as Unicode, read where `cx` is built so
/// that a change of the setting redraws the widget. A tree with no app above it (a widget on its
/// own) has the config's default.
///
/// Flutter: `context.select<TuiSettings, bool>((s) => s.rendering.math)`.
pub fn math_preference<S>(cx: &mut Cx<'_, S>) -> bool {
    Provider::<TuiSettings>::maybe_of(cx, true).map_or_else(
        || Rendering::default().math,
        |settings| settings.rendering.math,
    )
}

/// Whether the user's `tui.rendering.mermaid` draws Mermaid fences as diagrams, read where `cx`
/// is built so that a change of the setting redraws the widget. A tree with no app above it (a
/// widget on its own) has the config's default.
///
/// Flutter: `context.select<TuiSettings, bool>((s) => s.rendering.mermaid)`.
pub fn mermaid_preference<S>(cx: &mut Cx<'_, S>) -> bool {
    Provider::<TuiSettings>::maybe_of(cx, true).map_or_else(
        || Rendering::default().mermaid,
        |settings| settings.rendering.mermaid,
    )
}

/// A `MarkdownView` of `source` as the oracle draws it, local file links shown as written;
/// formulas are drawn as the preference `math` says.
pub fn view(source: &str, math: bool) -> MarkdownView {
    view_in(source, None, math)
}

/// `view` with local file links shown relative to the session directory `cwd`.
pub fn view_in(source: &str, cwd: Option<&str>, math: bool) -> MarkdownView {
    let mut stream = stream(source, math);
    let blocks = stream.blocks().to_vec();
    let definitions = stream.definitions().clone();
    MarkdownView::blocks(prepared_interactive(&blocks, &definitions, cwd), definitions)
}

/// `view_in` for the document reader (`hide_reader_link_destination`): web and previewable local
/// links hide their destination when labelled, and keep a visible destination when empty or
/// invisible.
pub fn reader_view(source: &str, cwd: Option<&str>, math: bool) -> MarkdownView {
    let mut stream = stream(source, math);
    let blocks = stream.blocks().to_vec();
    let definitions = stream.definitions().clone();
    MarkdownView::blocks(
        inlines::rewritten_reader(&blocks, &definitions, cwd),
        definitions,
    )
}

/// `blocks` as the view takes them: rewritten as the oracle reads them (`inlines.rs`).
pub fn prepared(blocks: &[Block], definitions: &Definitions, cwd: Option<&str>) -> Vec<Block> {
    inlines::rewritten(blocks, definitions, cwd)
}

/// `prepared` with clickable link targets retained on previewable local file links.
pub fn prepared_interactive(
    blocks: &[Block],
    definitions: &Definitions,
    cwd: Option<&str>,
) -> Vec<Block> {
    inlines::rewritten_interactive(blocks, definitions, cwd)
}

/// `view` in `theme`. A web link's destination is written after its label as the oracle
/// writes it for a terminal not known to show hyperlinks (`label (https://example.com)`),
/// and not at all for one that does: the label alone is then the hyperlink
/// (`LinkDestinations::Auto`). The host says which (`cells::Model::link_display`).
pub fn themed(view: MarkdownView, theme: MarkdownTheme) -> Markdown {
    Markdown {
        content: Content::View(view),
        theme,
        reader: false,
        list_spacing: ListSpacing::Uniform,
    }
}

/// `view` in `theme` for the document reader (destinations already shaped by [`reader_view`]).
pub fn reader(view: MarkdownView, theme: MarkdownTheme) -> Markdown {
    Markdown {
        content: Content::View(view),
        theme,
        reader: true,
        list_spacing: ListSpacing::Uniform,
    }
}

/// `themed` over the Markdown `text`, parsed where the widget is built: the user's
/// `tui.rendering.math` is read there (`math_preference`), so a caller with no `Cx` of its own
/// (a cell, a prompt, a question) draws formulas as the preference says.
pub fn source(text: impl Into<String>, theme: MarkdownTheme) -> Markdown {
    Markdown {
        content: Content::Source(text.into()),
        theme,
        reader: false,
        list_spacing: ListSpacing::Uniform,
    }
}

/// A [`MarkdownView`] in a theme, its link display from the app's terminal fact.
#[derive(Clone)]
pub struct Markdown {
    content: Content,
    theme: MarkdownTheme,
    reader: bool,
    list_spacing: ListSpacing,
}

impl Markdown {
    /// Sets how list items are spaced (`ListSpacing::Compact` while streaming,
    /// `ListSpacing::Uniform` once completed or interrupted).
    #[must_use]
    pub fn list_spacing(mut self, spacing: ListSpacing) -> Self {
        self.list_spacing = spacing;
        self
    }
}

/// What a [`Markdown`] draws: a view parsed by the caller, or the text to parse at build.
#[derive(Clone)]
enum Content {
    View(MarkdownView),
    Source(String),
}

/// What a build of a [`Markdown`] over source text parsed: the same text under the same
/// preference parses to the same view, so a rebuild of a mounted widget (its parent rebuilt, a
/// theme or a link fact changed) takes it again instead of parsing a long prompt once more.
struct TextParse {
    text: String,
    math: bool,
    view: MarkdownView,
}

/// The link-shaped [`MarkdownView`] of a parsed block slice: reused across rebuilds for as long
/// as the source `Rc<[Block]>`, definitions, and [`LinkDisplay`] stay the same, so
/// `MarkdownViewState` keeps its `Rc::ptr_eq` snapshot cache instead of deep-cloning the AST in
/// `build()`.
struct ShapedBlocks {
    source: Rc<[Block]>,
    definitions: Definitions,
    link_display: LinkDisplay,
    view: MarkdownView,
}

/// `data` with the oracle's Markdown list bullets and task-box glyphs.
fn with_markdown_glyphs(data: &ThemeData) -> Rc<ThemeData> {
    let mut themed = data.clone();
    themed.glyphs = themed.glyphs.copy_with(|g| {
        g.bullet = Str::Static("•");
        g.task_pending = Str::Static("•");
        g.checkbox_off = Str::Static("☐");
        g.checkbox_on = Str::Static("☑");
        g.checkbox_brackets = (Str::Static(""), Str::Static(""));
    });
    Rc::new(themed)
}

#[doc(hidden)]
#[derive(Default)]
pub struct MarkdownState {
    math: bool,
    mermaid: bool,
    link_display: LinkDisplay,
    parsed: Option<TextParse>,
    shaped: Option<ShapedBlocks>,
    plain_mermaid: Option<FenceBuilders>,
    parent_theme: Option<Rc<ThemeData>>,
    theme_data: Option<Rc<ThemeData>>,
}

impl MarkdownState {
    /// Parses `text` under `math` and shapes link destinations for `link_display` when any input
    /// changed.
    fn sync(&mut self, widget: &Markdown, math: bool, link_display: LinkDisplay) {
        self.math = math;
        self.link_display = link_display;
        match &widget.content {
            Content::View(parsed) => {
                self.parsed = None;
                if widget.reader {
                    self.shaped = None;
                } else if let Some(blocks) = parsed.blocks.as_ref() {
                    self.shape_blocks(blocks, &parsed.definitions, link_display);
                } else {
                    self.shaped = None;
                }
            }
            Content::Source(text) => {
                let parsed = self.view_of(text, math);
                if widget.reader {
                    self.shaped = None;
                } else if let Some(blocks) = parsed.blocks.as_ref() {
                    self.shape_blocks(blocks, &parsed.definitions, link_display);
                } else {
                    self.shaped = None;
                }
            }
        }
    }

    fn sync_theme(&mut self, parent: Rc<ThemeData>) {
        if self
            .parent_theme
            .as_ref()
            .is_some_and(|held| Rc::ptr_eq(held, &parent) || **held == *parent)
        {
            return;
        }
        self.theme_data = Some(with_markdown_glyphs(&parent));
        self.parent_theme = Some(parent);
    }

    fn shape_blocks(
        &mut self,
        blocks: &Rc<[Block]>,
        definitions: &Definitions,
        link_display: LinkDisplay,
    ) {
        if let Some(last) = &self.shaped
            && last.link_display == link_display
            && Rc::ptr_eq(&last.source, blocks)
            && last.definitions == *definitions
        {
            return;
        }
        let view = MarkdownView::blocks(
            inlines::with_link_destinations(blocks, link_display),
            definitions.clone(),
        );
        self.shaped = Some(ShapedBlocks {
            source: Rc::clone(blocks),
            definitions: definitions.clone(),
            link_display,
            view,
        });
    }

    /// The view of `text` under the math preference `math`, parsed once for as long as both stay.
    fn view_of(&mut self, text: &str, math: bool) -> MarkdownView {
        if let Some(last) = &self.parsed
            && last.math == math
            && last.text == text
        {
            return last.view.clone();
        }
        let view = view(text, math);
        self.parsed = Some(TextParse {
            text: text.to_string(),
            math,
            view: view.clone(),
        });
        view
    }
}

impl StatefulWidget for Markdown {
    type State = MarkdownState;

    fn create_state(&self) -> MarkdownState {
        MarkdownState {
            mermaid: Rendering::default().mermaid,
            ..MarkdownState::default()
        }
    }
}

impl_widget!(stateful Markdown);

impl State for MarkdownState {
    type Widget = Markdown;
    type Msg = ();

    fn did_change_dependencies(&mut self, widget: &Markdown, cx: &mut Cx<'_, Self>) {
        let math = math_preference(cx);
        let mermaid = mermaid_preference(cx);
        let link_display = crate::app::theme::Tokens::link_display(cx);
        let theme = Theme::of(cx);
        self.mermaid = mermaid;
        if !mermaid && self.plain_mermaid.is_none() {
            self.plain_mermaid =
                Some(FenceBuilders::new().with(&["mermaid"], |_: &Fence<'_>| None));
        }
        self.sync_theme(theme);
        self.sync(widget, math, link_display);
    }

    fn did_update_widget(&mut self, _old: &Markdown, widget: &Markdown, _cx: &mut Cx<'_, Self>) {
        self.sync(widget, self.math, self.link_display);
    }

    fn build(&self, widget: &Markdown, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let link_display = crate::app::theme::Tokens::link_display(cx);
        let mermaid_links = if widget.reader {
            MermaidLinks::Hidden
        } else {
            match link_display {
                LinkDisplay::WithDestination => MermaidLinks::Suffix,
                LinkDisplay::LabelOnly => MermaidLinks::Auto,
            }
        };
        // Only a web address is a hyperlink, as the oracle's `web_destination` has it: a
        // `mailto:` link shows its destination and is no hyperlink.
        let schemes = BTreeSet::from(["http".to_string(), "https".to_string()]);
        let (parsed, destinations) = if let Some(shaped) = &self.shaped
            && shaped.link_display == link_display
        {
            (shaped.view.clone(), LinkDestinations::Hidden)
        } else {
            let parsed = match &widget.content {
                Content::View(parsed) => parsed.clone(),
                Content::Source(_) => match &self.parsed {
                    Some(cached) => cached.view.clone(),
                    None => return AnyWidget::default(),
                },
            };
            if !widget.reader
                && let Some(blocks) = parsed.blocks.as_ref()
            {
                (
                    MarkdownView::blocks(
                        inlines::with_link_destinations(blocks, link_display),
                        parsed.definitions.clone(),
                    ),
                    LinkDestinations::Hidden,
                )
            } else {
                let destinations = if widget.reader {
                    LinkDestinations::Hidden
                } else {
                    match link_display {
                        LinkDisplay::WithDestination => LinkDestinations::Suffix,
                        LinkDisplay::LabelOnly => LinkDestinations::Auto,
                    }
                };
                (parsed, destinations)
            }
        };
        let markdown = parsed
            .theme(widget.theme.clone())
            .hyperlink_schemes(schemes)
            .link_destinations(destinations)
            .table_overflow(TableOverflow::Records)
            .code_wrap(TextWrap::None)
            .block_source_markers(true)
            .list_indent(ListIndent::Columns(4))
            .list_spacing(widget.list_spacing)
            .soft_breaks(SoftBreaks::Line)
            .mermaid(
                MermaidOptions::new()
                    .copy(CopyMode::Source)
                    .link_destinations(mermaid_links),
            );
        let markdown = if self.mermaid {
            markdown
        } else if let Some(plain) = &self.plain_mermaid {
            markdown.fence_builders(plain.clone())
        } else {
            markdown
        };
        let child: AnyWidget = if let Some(taps) = Provider::<LinkTaps>::maybe_of(cx, true) {
            markdown.on_link_tap(taps.0.clone()).into()
        } else {
            markdown.into()
        };
        if let Some(theme_data) = &self.theme_data {
            Theme::new(theme_data.clone(), child).into()
        } else {
            child
        }
    }
}

#[cfg(test)]
mod tests {
    use codex_tui_core::app::facts::{Rendering, TuiSettings};
    use rtwk::provider::Provider;
    use rtwk_rich::markdown::MarkdownTheme;

    use super::{MarkdownState, source, view};

    fn rows_of(widget: impl Into<rtwk::AnyWidget>) -> Vec<String> {
        let mut t = rtwk_test::Tester::with(rtwk_test::Options::new().size(30, 12));
        t.pump_widget(widget);
        t.screen()
            .lines()
            .map(|line| line.trim_end().to_string())
            .filter(|line| !line.is_empty())
            .collect()
    }

    fn rows(text: &str) -> Vec<String> {
        rows_of(source(text, MarkdownTheme::default()))
    }

    /// `text` as a `source` widget draws it under the user's `tui.rendering.math`.
    fn rows_with_math(text: &str, math: bool) -> Vec<String> {
        let settings = TuiSettings {
            rendering: Rendering {
                math,
                ..Rendering::default()
            },
            ..TuiSettings::default()
        };
        rows_of(Provider::value(settings).child(source(text, MarkdownTheme::default())))
    }

    /// The preference decides where the widget is built: a formula is Unicode with it on (or no
    /// app above) and stays its source with it off, in the parse the view takes and in the
    /// widget that parses at build.
    #[test]
    fn the_math_preference_decides_what_a_formula_draws_as() {
        assert_eq!(rows_with_math("see $\\alpha$", true), ["see α"]);
        assert_eq!(rows_with_math("see $\\alpha$", false), ["see $\\alpha$"]);
        assert_eq!(
            rows_of(source("see $\\alpha$", MarkdownTheme::default())),
            ["see α"]
        );
        assert_eq!(rows_of(view("see $\\alpha$", true)), ["see α"]);
        assert_eq!(rows_of(view("see $\\alpha$", false)), ["see $\\alpha$"]);
    }

    /// A rebuild of a mounted widget takes the parse of the same text under the same preference
    /// (the blocks are the same allocation); a new text or a new preference parses again.
    #[test]
    fn a_rebuild_takes_the_parse_of_the_same_text_and_a_change_parses_again() {
        use std::rc::Rc;

        let mut state = MarkdownState::default();
        let blocks = |view: rtwk_rich::markdown::MarkdownView| view.blocks.expect("parsed blocks");
        let first = blocks(state.view_of("see $\\alpha$", true));
        let again = blocks(state.view_of("see $\\alpha$", true));
        assert!(Rc::ptr_eq(&first, &again));
        let other_text = blocks(state.view_of("see $\\beta$", true));
        assert!(!Rc::ptr_eq(&first, &other_text));
        let other_math = blocks(state.view_of("see $\\beta$", false));
        assert!(!Rc::ptr_eq(&other_text, &other_math));
        let kept = blocks(state.view_of("see $\\beta$", false));
        assert!(Rc::ptr_eq(&other_math, &kept));
    }

    /// A widget replaced by one of the same type over another text draws the other text, and a
    /// change of the preference under it draws the formula the other way.
    #[test]
    fn a_mounted_source_widget_follows_its_text_and_the_preference() {
        let mut t = rtwk_test::Tester::with(rtwk_test::Options::new().size(30, 12));
        let settings = |math: bool| TuiSettings {
            rendering: Rendering {
                math,
                ..Rendering::default()
            },
            ..TuiSettings::default()
        };
        let drawn = |t: &rtwk_test::Tester| -> Vec<String> {
            t.screen()
                .lines()
                .map(|line| line.trim_end().to_string())
                .filter(|line| !line.is_empty())
                .collect()
        };
        let mount = |t: &mut rtwk_test::Tester, text: &str, math: bool| {
            t.pump_widget(
                Provider::value(settings(math)).child(source(text, MarkdownTheme::default())),
            );
        };
        mount(&mut t, "see $\\alpha$", true);
        assert_eq!(drawn(&t), ["see α"]);
        mount(&mut t, "see $\\beta$", true);
        assert_eq!(drawn(&t), ["see β"]);
        mount(&mut t, "see $\\beta$", false);
        assert_eq!(drawn(&t), ["see $\\beta$"]);
    }

    /// A local link whose label is only a formula has text in it: the oracle reads the formula as
    /// the text it was written as, so the label shows (as the formula) before the path.
    #[test]
    fn a_local_link_labelled_by_a_formula_shows_the_label_and_the_path() {
        assert_eq!(
            rows("[$\\alpha$](/repo/src/lib.rs)"),
            ["α (/repo/src/lib.rs)"]
        );
        assert_eq!(rows("[ ](/repo/src/lib.rs)"), ["/repo/src/lib.rs"]);
    }

    #[test]
    fn a_heading_keeps_its_hashes_at_every_level() {
        let drawn = rows("# One\n\n###### Six");
        assert_eq!(drawn, ["# One", "###### Six"]);
    }

    #[test]
    fn headings_in_a_list_item_and_a_quote_keep_their_hashes() {
        let drawn = rows("- ## Item head\n\n> ### Quoted head");
        assert!(
            drawn.iter().any(|row| row.ends_with("## Item head")),
            "{drawn:?}"
        );
        assert!(
            drawn.iter().any(|row| row.ends_with("### Quoted head")),
            "{drawn:?}"
        );
    }

    #[test]
    fn a_heading_wraps_with_its_marker_in_the_first_row() {
        let drawn = rows("## a heading long enough to wrap");
        assert!(drawn[0].starts_with("## "), "{drawn:?}");
        assert!(drawn.len() > 1, "{drawn:?}");
    }

    #[test]
    fn the_mermaid_preference_decides_what_a_diagram_draws_as() {
        let fence = "```mermaid\nflowchart LR\nA[Start] --> B[End]\n```";
        let render = |mermaid: bool| {
            let settings = TuiSettings {
                rendering: Rendering {
                    mermaid,
                    ..Rendering::default()
                },
                ..TuiSettings::default()
            };
            let mut t = rtwk_test::Tester::with(rtwk_test::Options::new().size(60, 14));
            t.pump_widget(Provider::value(settings).child(source(fence, MarkdownTheme::default())));
            t.screen()
        };
        let drawn = render(true);
        assert!(drawn.contains("Start") && drawn.contains("End"), "{drawn}");
        assert!(drawn.contains('┌'), "diagram borders drawn:\n{drawn}");
        assert!(!drawn.contains("flowchart LR"), "{drawn}");

        let off = render(false);
        assert!(off.contains("flowchart LR"), "{off}");
        assert!(off.contains("A[Start] --> B[End]"), "{off}");
        assert!(!off.contains('┌'), "{off}");
    }

    #[test]
    fn a_selection_over_a_mermaid_diagram_copies_its_fence_source() {
        use rtwk::gestures::{SelectionArea, SelectionAreaController};

        let body = "flowchart LR\nA[Start] --> B[End]";
        let fence = "```mermaid\nflowchart LR\nA[Start] --> B[End]\n```";
        let selection = SelectionAreaController::new();
        let mut t = rtwk_test::Tester::with(rtwk_test::Options::new().size(60, 14));
        t.pump_widget(
            SelectionArea::new(source(fence, MarkdownTheme::default()))
                .controller(selection.clone())
                .copy_on_release(false),
        );
        let screen = t.screen();
        assert!(screen.contains('┌'), "{screen}");
        assert!(!screen.contains("flowchart LR"), "{screen}");
        selection.select_all();
        t.pump();
        assert_eq!(selection.text(), body);
    }

    #[test]
    fn shaped_blocks_cache_reuses_allocation_until_input_or_link_display_changes() {
        use std::rc::Rc;

        use codex_tui_core::data::links::LinkDisplay;

        use super::{reader, themed};

        let mut state = MarkdownState::default();
        let first_view = view("see [docs](https://example.com)", true);
        let first_widget = themed(first_view.clone(), MarkdownTheme::default());
        state.sync(&first_widget, true, LinkDisplay::WithDestination);
        let first_blocks = state
            .shaped
            .as_ref()
            .and_then(|shaped| shaped.view.blocks.clone())
            .expect("shaped blocks");

        // Re-syncing the same Rc<[Block]> and LinkDisplay keeps the exact shaped allocation.
        state.sync(&first_widget, true, LinkDisplay::WithDestination);
        let same_blocks = state
            .shaped
            .as_ref()
            .and_then(|shaped| shaped.view.blocks.clone())
            .expect("shaped blocks");
        assert!(Rc::ptr_eq(&first_blocks, &same_blocks));

        // Flipping LinkDisplay reshapes.
        state.sync(&first_widget, true, LinkDisplay::LabelOnly);
        let label_only = state
            .shaped
            .as_ref()
            .and_then(|shaped| shaped.view.blocks.clone())
            .expect("shaped blocks");
        assert!(!Rc::ptr_eq(&first_blocks, &label_only));

        // A new source allocation reshapes.
        let second_widget = themed(
            view("see [docs](https://example.com)", true),
            MarkdownTheme::default(),
        );
        state.sync(&second_widget, true, LinkDisplay::LabelOnly);
        let second_blocks = state
            .shaped
            .as_ref()
            .and_then(|shaped| shaped.view.blocks.clone())
            .expect("shaped blocks");
        assert!(!Rc::ptr_eq(&label_only, &second_blocks));

        // Source text caches both the parse and the shaped blocks across syncs.
        let src = source("see [docs](https://example.com)", MarkdownTheme::default());
        state.sync(&src, true, LinkDisplay::WithDestination);
        let src_first = state
            .shaped
            .as_ref()
            .and_then(|shaped| shaped.view.blocks.clone())
            .expect("shaped blocks");
        state.sync(&src, true, LinkDisplay::WithDestination);
        let src_again = state
            .shaped
            .as_ref()
            .and_then(|shaped| shaped.view.blocks.clone())
            .expect("shaped blocks");
        assert!(Rc::ptr_eq(&src_first, &src_again));

        // Reader mode bypasses shaping.
        let reader_widget = reader(first_view, MarkdownTheme::default());
        state.sync(&reader_widget, true, LinkDisplay::WithDestination);
        assert!(state.shaped.is_none());
    }
}
