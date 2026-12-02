//! An assistant message as a `MarkdownView` that reads its directives
//! (oracle markdown_render/inline_directives.rs): `:codex-file-citation{path=…}`
//! shows as the file's name in the transcript's code style, and
//! `:codex-followup[label]{prompt=…}` as its label (inline Markdown) with the
//! prompt never drawn. A message still streaming shows what
//! `threads::stream_preview` lets through.
//!
//! Flutter: `MarkdownBody(inlineSyntaxes: [FileCitationSyntax()])`. rtwk-rich
//! takes no inline syntax, so the document is parsed here with the directives
//! masked (the oracle masks them too, so their punctuation cannot change how
//! the Markdown around them parses), and the node that stands for a directive
//! becomes a code node before the view shows the tree. Where the parser put a
//! directive in code, a link's text or destination, a reference definition or
//! HTML, the source text is put back: those stay literal.

use std::borrow::Cow;
use std::sync::Arc;

use rtwk::gestures::ExcludeSelection;
use rtwk::layout::{
    Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisSize, Padding, Row, SizedBox,
    Visibility,
};
use rtwk::provider::Provider;
use rtwk::style::Style;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, State, StatefulWidget, impl_widget};
use rtwk_rich::markdown::{
    Block, Definitions, ListSpacing, MarkdownStream, MarkdownTheme, MarkdownView, MathDelimiters,
    MdBlock, MdCodeBlock, MdHtmlBlock, MdInline, MdList, MdListItem, MdTable,
};

use codex_tui_core::app::facts::{Rendering, TuiSettings};
use codex_tui_core::threads::citations::{Directive, directives, label};
use codex_tui_core::threads::{inline_vis, stream_preview};

use crate::widgets::markdown::{empty_stream, prepared, prepared_interactive, stream as parse};

use super::markdown::{LiveTableSource, plain_lists, preferred};
use super::strings::Strings;

/// Private-use characters around a directive's number: letters to the
/// Markdown parser, so flanking and escapes around them are as around text.
const OPEN: char = '\u{E000}';
const CLOSE: char = '\u{E001}';

/// `source` as the transcript shows an assistant message, `live` while it
/// streams: inline visualizations read as their note, table-holding Markdown
/// fences lifted, directives read against the session `cwd`.
pub fn view(source: &str, live: bool, cwd: Option<&str>, strings: &Strings) -> MarkdownView {
    view_with(source, live, cwd, strings, Rendering::default())
}

/// The Markdown of a message in `theme`, drawn under the user's `tui.rendering` preferences:
/// the widget reads them where it is built, so a change of the setting redraws it.
///
/// Flutter: a `Consumer<RenderingPrefs>` around the `MarkdownBody`.
pub fn cited(
    source: &str,
    live: bool,
    cwd: Option<&str>,
    strings: &'static Strings,
    theme: MarkdownTheme,
) -> AnyWidget {
    Cited {
        source: source.to_owned(),
        live,
        cwd: cwd.map(str::to_owned),
        strings,
        theme,
        filled: None,
    }
    .into()
}

/// `cited` with the top-level block `filled.block` drawn apart, filled: the copy mode's target
/// (oracle: every cell of the block's rows is the selection's). The widget draws the message's
/// rows whole, `filled.bullet` in front of the first, for the fill reaches the gutter too.
pub fn cited_filled(
    source: &str,
    live: bool,
    cwd: Option<&str>,
    strings: &'static Strings,
    theme: MarkdownTheme,
    filled: Filled,
) -> AnyWidget {
    Cited {
        source: source.to_owned(),
        live,
        cwd: cwd.map(str::to_owned),
        strings,
        theme,
        filled: Some(filled),
    }
    .into()
}

/// The block of a message that is drawn filled, and the message's bullet.
#[derive(Clone, PartialEq)]
pub struct Filled {
    pub block: usize,
    pub bullet: String,
    pub bullet_style: Style,
}

#[derive(Clone)]
struct Cited {
    filled: Option<Filled>,
    source: String,
    live: bool,
    cwd: Option<String>,
    strings: &'static Strings,
    theme: MarkdownTheme,
}

// a strings table is a `'static` constant: the same table is the same address
impl PartialEq for Cited {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
            && self.live == other.live
            && self.cwd == other.cwd
            && std::ptr::eq(self.strings, other.strings)
            && self.theme == other.theme
            && self.filled == other.filled
    }
}

#[derive(Default)]
struct CitedState {
    live: Option<LiveMarkdown>,
    rendering: Rendering,
    view: Option<MarkdownView>,
}

impl CitedState {
    fn sync(&mut self, widget: &Cited, rendering: Rendering) {
        self.rendering = rendering;
        let cwd = widget.cwd.as_deref();
        let view = if widget.live {
            let stream = self.live.get_or_insert_with(LiveMarkdown::default);
            render(
                stream_preview::visible(&widget.source),
                cwd,
                widget.strings,
                rendering,
                Some(stream),
                true,
            )
        } else {
            self.live = None;
            render(&widget.source, cwd, widget.strings, rendering, None, true)
        };
        self.view = Some(view);
    }
}

impl StatefulWidget for Cited {
    type State = CitedState;

    fn create_state(&self) -> CitedState {
        CitedState::default()
    }
}

impl_widget!(stateful eq Cited);

impl State for CitedState {
    type Widget = Cited;
    type Msg = ();

    fn did_change_dependencies(&mut self, widget: &Cited, cx: &mut Cx<'_, Self>) {
        // a tree with no app above it (a widget on its own) has the config's defaults
        let rendering = Provider::<TuiSettings>::maybe_of(cx, true)
            .map_or_else(Rendering::default, |settings| settings.rendering);
        if self.view.is_none() || self.rendering != rendering {
            self.sync(widget, rendering);
        }
    }

    fn did_update_widget(&mut self, old: &Cited, widget: &Cited, _cx: &mut Cx<'_, Self>) {
        if self.view.is_none()
            || old.source != widget.source
            || old.live != widget.live
            || old.cwd != widget.cwd
            || !std::ptr::eq(old.strings, widget.strings)
        {
            self.sync(widget, self.rendering);
        }
    }

    fn build(&self, widget: &Cited, _cx: &mut Cx<'_, Self>) -> AnyWidget {
        let Some(view) = self.view.clone() else {
            return AnyWidget::default();
        };
        if let Some(filled) = &widget.filled
            && let Some(blocks) = view.blocks.clone()
            && filled.block < blocks.len()
        {
            return filled_rows(&widget.theme, filled, &blocks, &view.definitions);
        }
        let spacing = if widget.live {
            ListSpacing::Compact
        } else {
            ListSpacing::Uniform
        };
        crate::widgets::markdown::themed(view, widget.theme.clone())
            .list_spacing(spacing)
            .into()
    }
}

/// The message as its rows: the blocks before the filled one, the filled one in a box of the
/// full width, the blocks after; the blank row between two blocks of a document is one
/// `SizedBox` between them, so the rows are those of the whole view. A prompt's body is cut the
/// same way (its mark is the bullet).
pub fn filled_rows(
    theme: &MarkdownTheme,
    filled: &Filled,
    blocks: &[Block],
    definitions: &Definitions,
) -> AnyWidget {
    let at = filled.block;
    let mut column = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch);
    let mut first = true;
    for (range, fill) in [
        (0..at, false),
        (at..at + 1, true),
        (at + 1..blocks.len(), false),
    ] {
        if range.is_empty() {
            continue;
        }
        if !first {
            column = column.child(SizedBox::new(None, Some(1), None));
        }
        let part = crate::widgets::markdown::themed(
            MarkdownView::blocks(blocks[range].to_vec(), definitions.clone()),
            theme.clone(),
        );
        // the bullet again, kept as room and not painted, in the rows after the first
        let bullet = Text::line(filled.bullet.trim_end().to_owned()).style(filled.bullet_style.clone());
        let gutter: AnyWidget = if first {
            bullet.into()
        } else {
            Visibility::new(false, bullet)
                .maintain_state(true)
                .maintain_size(true)
                .into()
        };
        let row = Row::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .spacing(1)
            .overflow_intended(true)
            .child(ExcludeSelection::new(gutter))
            .child(Expanded::new(
                1,
                Padding::new(EdgeInsets::only(0, 0, 1, 0), part),
            ));
        column = column.child(if fill {
            crate::pages::session::transcript::copy::reversed(row)
        } else {
            row.into()
        });
        first = false;
    }
    column.into()
}

#[derive(Default)]
struct LiveMarkdown {
    tables: LiveTableSource,
    parser: LiveParser,
}

/// The parser input is the visible text after source rewrites and directive masking, parsed as
/// the oracle reads Markdown (`widgets::markdown::extensions`: math as the preference says).
struct LiveParser {
    source: String,
    math: bool,
    stream: MarkdownStream,
    prepared: Option<PreparedBlocks>,
}

impl Default for LiveParser {
    fn default() -> Self {
        LiveParser {
            source: String::new(),
            math: true,
            stream: empty_stream(true),
            prepared: None,
        }
    }
}

struct PreparedBlocks {
    cwd: Option<String>,
    lists: bool,
    interactive: bool,
    definitions: Definitions,
    settled: Vec<Block>,
}

impl LiveParser {
    fn update(&mut self, source: &str, math: bool) {
        let source = crate::widgets::markdown::safe_math_source(source, math);
        match source.strip_prefix(self.source.as_str()) {
            Some(delta) if math == self.math => {
                self.stream.add(delta);
                self.source.push_str(delta);
            }
            _ => {
                // A completed fence, a directive, a corrected message or a changed preference
                // can replace old input.
                self.source.clear();
                self.source.push_str(&source);
                self.math = math;
                self.stream = parse(&source, math);
                self.prepared = None;
            }
        }
    }

    fn plain_view(
        &mut self,
        source: &str,
        cwd: Option<&str>,
        lists: bool,
        math: bool,
        interactive: bool,
    ) -> MarkdownView {
        self.update(source, math);
        let settled = self.stream.settled();
        let definitions = self.stream.definitions().clone();
        let blocks = self.stream.blocks();
        let cache = self.prepared.get_or_insert_with(|| PreparedBlocks {
            cwd: cwd.map(str::to_owned),
            lists,
            interactive,
            definitions: definitions.clone(),
            settled: Vec::new(),
        });
        if cache.definitions != definitions
            || cache.cwd.as_deref() != cwd
            || cache.lists != lists
            || cache.interactive != interactive
        {
            // A new reference definition can change an earlier, already parsed block.
            cache.definitions = definitions.clone();
            cache.cwd = cwd.map(str::to_owned);
            cache.lists = lists;
            cache.interactive = interactive;
            cache.settled.clear();
        }
        let before = cache.settled.len();
        cache.settled.extend(prepare(
            &blocks[before..settled],
            &definitions,
            cwd,
            lists,
            interactive,
        ));
        let mut drawn = Vec::with_capacity(blocks.len());
        drawn.extend(cache.settled.iter().cloned());
        drawn.extend(prepare(
            &blocks[settled..],
            &definitions,
            cwd,
            lists,
            interactive,
        ));
        MarkdownView::blocks(drawn, definitions)
    }
}

fn prepare(
    blocks: &[Block],
    definitions: &Definitions,
    cwd: Option<&str>,
    lists: bool,
    interactive: bool,
) -> Vec<Block> {
    let apply = |blocks: &[Block]| {
        if interactive {
            prepared_interactive(blocks, definitions, cwd)
        } else {
            prepared(blocks, definitions, cwd)
        }
    };
    if lists {
        apply(blocks)
    } else {
        apply(&plain_lists(blocks))
    }
}

/// `view` under the user's `tui.rendering` preferences: a disabled table or list renderer keeps
/// its source text (`mermaid` is applied where `widgets::markdown` builds the view); with `math`
/// off a formula is not read: its dollars stay text.
pub fn view_with(
    source: &str,
    live: bool,
    cwd: Option<&str>,
    strings: &Strings,
    rendering: Rendering,
) -> MarkdownView {
    let source = if live {
        stream_preview::visible(source)
    } else {
        source
    };
    render(source, cwd, strings, rendering, None, false)
}

fn render(
    source: &str,
    cwd: Option<&str>,
    strings: &Strings,
    rendering: Rendering,
    live: Option<&mut LiveMarkdown>,
    interactive: bool,
) -> MarkdownView {
    let source = inline_vis::rewrite(source, strings.visualization_unavailable);
    if let Some(live) = live {
        let lifted = live.tables.prepare(&source, rendering.tables);
        render_prepared(lifted, cwd, rendering, Some(&mut live.parser), interactive)
    } else {
        render_prepared(
            &preferred(&source, rendering),
            cwd,
            rendering,
            None,
            interactive,
        )
    }
}

fn render_prepared(
    lifted: &str,
    cwd: Option<&str>,
    rendering: Rendering,
    live: Option<&mut LiveParser>,
    interactive: bool,
) -> MarkdownView {
    let found = directives(lifted);
    // The marker characters are the app's: text that holds them is shown as it is.
    if found.is_empty() || lifted.contains([OPEN, CLOSE]) {
        if let Some(live) = live {
            return live.plain_view(lifted, cwd, rendering.lists, rendering.math, interactive);
        }
        let mut stream = parse(lifted, rendering.math);
        let definitions = stream.definitions().clone();
        return MarkdownView::blocks(
            prepare(
                stream.blocks(),
                &definitions,
                cwd,
                rendering.lists,
                interactive,
            ),
            definitions,
        );
    }
    let found: Vec<Directive> = found
        .into_iter()
        .filter(|directive| !in_html(&lifted[..directive.range().start]))
        .collect();
    let mut masked = String::with_capacity(lifted.len());
    let mut end = 0;
    for (index, directive) in found.iter().enumerate() {
        masked.push_str(&lifted[end..directive.range().start]);
        masked.push_str(&format!("{OPEN}{index}{CLOSE}"));
        end = directive.range().end;
    }
    masked.push_str(&lifted[end..]);
    let directives = Directives {
        source: lifted,
        found: &found,
        cwd,
        math: rendering.math,
    };
    let mut cold;
    let stream = if let Some(live) = live {
        live.update(&masked, rendering.math);
        // Directive substitutions depend on their current source, even if masking preserved the
        // parser input. Keep parser state, but project all the nodes again.
        live.prepared = None;
        &mut live.stream
    } else {
        cold = parse(&masked, rendering.math);
        &mut cold
    };
    let blocks: Vec<_> = stream
        .blocks()
        .iter()
        .map(|block| Arc::new(directives.block(block)))
        .collect();
    let definitions: Definitions = stream
        .definitions()
        .iter()
        .map(|(key, definition)| {
            let mut definition = definition.clone();
            definition.destination = directives.restore(&definition.destination).into_owned();
            definition.title = definition
                .title
                .map(|title| directives.restore(&title).into_owned());
            (key.clone(), definition)
        })
        .collect();
    MarkdownView::blocks(
        prepare(&blocks, &definitions, cwd, rendering.lists, interactive),
        definitions,
    )
}

/// The blocks the cell draws for `source` (what `view_with` hands the view: the directives read,
/// the user's `rendering` applied, the links and headings rewritten as the oracle reads them).
/// A heading carries its `#` marker as drawn text; `transcript::markdown_text` writes its own,
/// so a text model over these blocks (find, the select mode and copy of a message that is not
/// mounted, a cell that wraps this body) takes the marker off the heading first.
pub fn blocks_of(
    source: &str,
    live: bool,
    cwd: Option<&str>,
    strings: &Strings,
    rendering: Rendering,
) -> Vec<Block> {
    view_with(source, live, cwd, strings, rendering)
        .blocks
        .map(|blocks| blocks.to_vec())
        .unwrap_or_default()
}

/// The inline nodes of a follow-up's label: its own Markdown, the first
/// paragraph's inlines; a label that parses to anything else is its text. `math` is the
/// `tui.rendering.math` preference, as for the message around the label.
fn label_inlines(label: &str, math: bool) -> Vec<MdInline> {
    let mut stream = parse(label, math);
    match stream.blocks() {
        [block] => match block.as_ref() {
            MdBlock::Paragraph(inlines) => inlines.clone(),
            _ => vec![MdInline::text(label)],
        },
        _ => vec![MdInline::text(label)],
    }
}

/// Whether the text before a directive leaves an HTML tag or comment open
/// (`<span title='` and `<!-- `): raw HTML is literal.
fn in_html(before: &str) -> bool {
    let Some(open) = before.rfind('<') else {
        return false;
    };
    if before[..open]
        .bytes()
        .rev()
        .take_while(|b| *b == b'\\')
        .count()
        % 2
        == 1
    {
        return false;
    }
    let tail = &before[open..];
    if tail.contains("\n\n") || tail.contains('`') {
        return false;
    }
    if let Some(comment) = tail.strip_prefix("<!--") {
        return !comment.contains("-->");
    }
    tail[1..]
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
        && !tail.contains('>')
}

/// The text of a formula (`source` with markers) that holds a directive: its delimiters as
/// rendered (`\[` and `\(` as the brackets they escape) and the source between them.
fn unmath(source: &str, delimiters: MathDelimiters) -> String {
    let (open, close) = match delimiters {
        MathDelimiters::Dollar => ("$", "$"),
        MathDelimiters::DoubleDollar => ("$$", "$$"),
        MathDelimiters::Paren => ("(", ")"),
        MathDelimiters::Bracket => ("[", "]"),
        _ => (delimiters.open(), delimiters.close()),
    };
    format!("{open}{source}{close}")
}

struct Directives<'a> {
    source: &'a str,
    found: &'a [Directive],
    cwd: Option<&'a str>,
    /// The `tui.rendering.math` preference: a follow-up's label is read with it too.
    math: bool,
}

impl Directives<'_> {
    /// `text` with every marker replaced by its directive's source.
    fn restore<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if !text.contains(OPEN) {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find(OPEN) {
            out.push_str(&rest[..start]);
            let after = &rest[start + OPEN.len_utf8()..];
            match self.marker(after) {
                Some((directive, length)) => {
                    out.push_str(&self.source[directive.range().clone()]);
                    rest = &after[length..];
                }
                None => {
                    out.push(OPEN);
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        Cow::Owned(out)
    }

    /// The directive a marker names, and the length of its digits and closing
    /// character; `text` follows the opening character.
    fn marker(&self, text: &str) -> Option<(&Directive, usize)> {
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        let index: usize = text[..digits].parse().ok()?;
        text[digits..].starts_with(CLOSE).then_some(())?;
        Some((self.found.get(index)?, digits + CLOSE.len_utf8()))
    }

    fn block(&self, block: &MdBlock) -> MdBlock {
        match block {
            MdBlock::Paragraph(inlines) => MdBlock::Paragraph(self.inlines(inlines, true)),
            MdBlock::Heading { level, children } => MdBlock::Heading {
                level: *level,
                children: self.inlines(children, true),
            },
            MdBlock::CodeBlock(code) => MdBlock::CodeBlock(MdCodeBlock {
                code: self.restore(&code.code).into_owned(),
                info: self.restore(&code.info).into_owned(),
                fenced: code.fenced,
            }),
            MdBlock::ThematicBreak => MdBlock::ThematicBreak,
            MdBlock::BlockQuote(blocks) => MdBlock::BlockQuote(self.blocks(blocks)),
            MdBlock::List(list) => MdBlock::List(MdList {
                items: list
                    .items
                    .iter()
                    .map(|item| {
                        Arc::new(MdListItem {
                            children: self.blocks(&item.children),
                            checked: item.checked,
                        })
                    })
                    .collect(),
                ..list.clone()
            }),
            MdBlock::Table(table) => {
                let cells = |cells: &[Vec<MdInline>]| -> Vec<Vec<MdInline>> {
                    cells.iter().map(|cell| self.inlines(cell, true)).collect()
                };
                MdBlock::Table(MdTable {
                    align: table.align.clone(),
                    header: cells(&table.header),
                    rows: table.rows.iter().map(|row| cells(row)).collect(),
                })
            }
            MdBlock::Html(html) => {
                MdBlock::Html(MdHtmlBlock::new(self.restore(&html.html).into_owned()))
            }
            // a block of an extension the app does not turn on (alerts)
            other => other.clone(),
        }
    }

    fn blocks(&self, blocks: &[Arc<MdBlock>]) -> Vec<Arc<MdBlock>> {
        blocks
            .iter()
            .map(|block| Arc::new(self.block(block)))
            .collect()
    }

    /// `inlines` with each marker a code node (`read`) or its source (inside
    /// code, a link or an image: literal). Texts side by side are one text
    /// first, so a marker never splits across them.
    fn inlines(&self, inlines: &[MdInline], read: bool) -> Vec<MdInline> {
        let mut out = Vec::with_capacity(inlines.len());
        let mut text = String::new();
        for inline in inlines {
            match inline {
                MdInline::Text(piece) => {
                    text.push_str(piece);
                    continue;
                }
                // a directive splits the text the oracle reads math in: a formula with a marker
                // in it is not one, its delimiters are the text they were typed as
                MdInline::Math { source, delimiters } if source.contains(OPEN) => {
                    text.push_str(&unmath(source, *delimiters));
                    continue;
                }
                _ => {}
            }
            self.flush(&mut text, &mut out, read);
            out.push(self.inline(inline, read));
        }
        self.flush(&mut text, &mut out, read);
        out
    }

    fn flush(&self, text: &mut String, out: &mut Vec<MdInline>, read: bool) {
        if text.is_empty() {
            return;
        }
        let mut rest = text.as_str();
        while read && let Some(start) = rest.find(OPEN) {
            let after = &rest[start + OPEN.len_utf8()..];
            let Some((directive, length)) = self.marker(after) else {
                break;
            };
            if start > 0 {
                out.push(MdInline::text(&rest[..start]));
            }
            match directive {
                Directive::Citation(citation) => {
                    out.push(MdInline::code(&label(&citation.path, self.cwd)));
                }
                // The label is Markdown of its own, parsed apart from the text around it (the
                // oracle keeps an unmatched `[` as a sentinel so a label cannot open a block).
                Directive::Followup(followup) => {
                    out.extend(label_inlines(&followup.label, self.math));
                }
            }
            rest = &after[length..];
        }
        if !rest.is_empty() {
            out.push(MdInline::text(&self.restore(rest)));
        }
        text.clear();
    }

    fn inline(&self, inline: &MdInline, read: bool) -> MdInline {
        let nodes = |children: &[MdInline], read: bool| -> Arc<[MdInline]> {
            self.inlines(children, read).into()
        };
        match inline {
            MdInline::Text(text) => MdInline::text(&self.restore(text)),
            MdInline::Code(code) => MdInline::code(&self.restore(code)),
            MdInline::Emphasis(children) => MdInline::Emphasis(nodes(children, read)),
            MdInline::Strong(children) => MdInline::Strong(nodes(children, read)),
            MdInline::Strikethrough(children) => MdInline::Strikethrough(nodes(children, read)),
            MdInline::Link {
                destination,
                children,
                title,
            } => MdInline::Link {
                destination: self.restore(destination).as_ref().into(),
                children: nodes(children, false),
                title: title
                    .as_deref()
                    .map(|title| self.restore(title).as_ref().into()),
            },
            MdInline::Image {
                source,
                children,
                title,
            } => MdInline::Image {
                source: self.restore(source).as_ref().into(),
                children: nodes(children, false),
                title: title
                    .as_deref()
                    .map(|title| self.restore(title).as_ref().into()),
            },
            MdInline::Reference {
                label,
                children,
                kind,
                image,
            } => MdInline::Reference {
                label: self.restore(label).as_ref().into(),
                children: nodes(children, false),
                kind: *kind,
                image: *image,
            },
            MdInline::SoftBreak => MdInline::SoftBreak,
            MdInline::HardBreak => MdInline::HardBreak,
            // footnote references belong to an extension the app does not turn on; a formula
            // without a marker stays one (`inlines` reads the one with a marker as text)
            other => other.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::strings::EN;
    use super::{
        LiveMarkdown, MarkdownView, MdBlock, MdInline, Rendering, render, stream_preview, view_with,
    };
    use std::sync::Arc;

    fn cached(
        stream: &mut LiveMarkdown,
        source: &str,
        cwd: Option<&str>,
        rendering: Rendering,
    ) -> MarkdownView {
        render(
            stream_preview::visible(source),
            cwd,
            &EN,
            rendering,
            Some(stream),
            false,
        )
    }

    #[test]
    fn live_markdown_matches_cold_parse_when_sources_change() {
        let chunks = [
            "# Report\n\n",
            "See [source][key].\n\n",
            "~~~md\n| Name | Value |\n",
            "| ---- | ----- |\n",
            "| alpha | beta |\n",
            "~~~\n\n",
            "> A late quote\n\n",
            "~~~mermaid\ngraph TD\n",
            "    A --> B\n",
            "~~~\n\n",
            "- :codex-file-citation{",
            "path=\"Résumé ✨.xlsx\"}\n\n",
            "[key]: /tmp/project/src/lib.rs:2\n\n",
            "<!-- :codex-file-citation{path=\"hidden.md\"} -->\n\n",
            "::codex-inline-vis{",
            "data=example}\n\n",
            ":codex-file-citation{path=\"Named\n",
            "report.md\"}\n\n",
            ":codex-followup[Show **more**]{prompt=",
            "\"secret\"}\n",
        ];
        let mut source = String::new();
        let mut stream = LiveMarkdown::default();
        let mut rendering = Rendering::default();
        let mut compare = |source: &str, cwd, rendering| {
            let live = cached(&mut stream, source, cwd, rendering);
            let cold = view_with(source, true, cwd, &EN, rendering);
            assert_eq!(live.blocks, cold.blocks);
            assert_eq!(live.definitions, cold.definitions);
        };
        for chunk in chunks {
            source.push_str(chunk);
            compare(&source, Some("/tmp/project"), rendering);
        }
        rendering.tables = false;
        rendering.lists = false;
        compare(&source, Some("/tmp"), rendering);
        compare("Replaced answer\n\n- [x] Check", None, rendering);
    }

    /// The oracle reads a follow-up's label with the renderer that reads the message: its math
    /// setting applies to the label too (`markdown_render/preferences.rs`).
    #[test]
    fn a_followup_label_reads_math_as_the_preference_says() {
        let source = ":codex-followup[Why $\\alpha$?]{prompt=\"p\"}\n";
        let has_math = |math: bool| {
            let rendering = Rendering {
                math,
                ..Rendering::default()
            };
            let blocks = view_with(source, false, None, &EN, rendering)
                .blocks
                .unwrap_or_default();
            blocks.iter().any(|block| {
                matches!(&**block, MdBlock::Paragraph(inlines)
                    if inlines.iter().any(|inline| matches!(inline, MdInline::Math { .. })))
            })
        };
        assert!(has_math(true));
        assert!(!has_math(false));
    }

    #[test]
    fn live_markdown_reuses_settled_preparation_until_a_reference_changes() {
        let mut stream = LiveMarkdown::default();
        let rendering = Rendering::default();
        let prefix = "See [source][key].\n\n";
        let first = cached(&mut stream, prefix, None, rendering)
            .blocks
            .unwrap_or_default();
        let appended = [prefix, "next paragraph\n\n"].concat();
        let second = cached(&mut stream, &appended, None, rendering)
            .blocks
            .unwrap_or_default();
        assert!(Arc::ptr_eq(&first[0], &second[0]));
        let defined = [appended.as_str(), "[key]: https://example.com\n"].concat();
        let third = cached(&mut stream, &defined, None, rendering)
            .blocks
            .unwrap_or_default();
        assert!(!Arc::ptr_eq(&second[0], &third[0]));
        assert_eq!(
            Some(third),
            view_with(&defined, true, None, &EN, rendering).blocks
        );
    }

    #[test]
    fn cited_draws_mermaid_diagram_and_copies_its_fence_source() {
        use codex_tui_core::app::facts::TuiSettings;
        use rtwk::gestures::{SelectionArea, SelectionAreaController};
        use rtwk::provider::Provider;
        use rtwk_rich::markdown::MarkdownTheme;

        let body = "flowchart LR\nA[Request] --> B[Reply]";
        let source = "```mermaid\nflowchart LR\nA[Request] --> B[Reply]\n```";
        let selection = SelectionAreaController::new();
        let mut t = rtwk_test::Tester::with(rtwk_test::Options::new().size(60, 14));
        t.pump_widget(
            SelectionArea::new(super::cited(
                source,
                false,
                None,
                &EN,
                MarkdownTheme::default(),
            ))
            .controller(selection.clone())
            .copy_on_release(false),
        );
        let screen = t.screen();
        assert!(
            screen.contains("Request") && screen.contains("Reply"),
            "{screen}"
        );
        assert!(screen.contains('┌'), "{screen}");
        assert!(!screen.contains("flowchart LR"), "{screen}");
        selection.select_all();
        t.pump();
        assert_eq!(selection.text(), body);

        let settings = TuiSettings {
            rendering: Rendering {
                mermaid: false,
                ..Rendering::default()
            },
            ..TuiSettings::default()
        };
        let mut off = rtwk_test::Tester::with(rtwk_test::Options::new().size(60, 14));
        off.pump_widget(Provider::value(settings).child(super::cited(
            source,
            false,
            None,
            &EN,
            MarkdownTheme::default(),
        )));
        let off_screen = off.screen();
        assert!(off_screen.contains("flowchart LR"), "{off_screen}");
        assert!(
            off_screen.contains("A[Request] --> B[Reply]"),
            "{off_screen}"
        );
        assert!(!off_screen.contains('┌'), "{off_screen}");
    }
}
