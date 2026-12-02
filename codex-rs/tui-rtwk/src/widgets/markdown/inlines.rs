//! What the oracle's Markdown renderer does with inline content that rtwk's `MarkdownView` does
//! not (markdown_render.rs `soft_break`, `push_link`, `pop_link`;
//! markdown_render/local_links.rs):
//!
//! - a line break of the source is a line break of the screen, not a space (`soft_break`
//!   pushes a new line); in a table cell it stays a space;
//! - a link to a local file reads its label and then the path, relative to the session's
//!   directory and in code style: `the lib (src/lib.rs:12:3)`; a link with no label text reads
//!   the path alone;
//! - a line break straight after such a link stays inline when the next text starts with a
//!   colon, so `[a](/x/a.rs:3)` over `: why` reads `a (a.rs:3): why`;
//! - an ordered list is numbered `1.` whatever delimiter its source has (`1)`);
//! - a URL written in the text reads with its character references decoded (`a&amp;b` is
//!   `a&b`), in its label and in its target.
//!
//! Flutter: `MarkdownBody(builders: {'a': LocalFileLink(cwd)}, softLineBreak: true)`. rtwk-rich
//! takes no element builders, so the parsed tree is rewritten before the view shows it
//! (`cells/citation.rs` does the same for directives): the view lays out, wraps and styles the
//! result as it does any text. Reference links resolve first, so a definition that points at a
//! local file reads as one.

use std::sync::Arc;

use rtwk::render::{TextMode, string_width};
use rtwk_rich::markdown::{
    Block, Definitions, MdBlock, MdCodeBlock, MdInline, MdList, MdListItem, MdTable, MdText,
    decode_entity, resolve_references,
};

use codex_tui_core::data::links::{LinkDisplay, web_destination};
use codex_tui_core::threads::local_links;

use crate::widgets::measure::Measure;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LocalMode {
    /// Local path-like links become code spans only (for text/copy models).
    Plain,
    /// Previewable local path-like links keep a clickable link node over their code span.
    Interactive,
    /// Document reader (`hide_reader_link_destination`): web and previewable local links hide
    /// their destination when they have a visible label, and show their destination otherwise.
    Reader,
}

/// `blocks` as the oracle reads them: references resolved, local links and line breaks
/// rewritten (module doc), local file paths relative to `cwd`.
pub(super) fn rewritten(
    blocks: &[Block],
    definitions: &Definitions,
    cwd: Option<&str>,
) -> Vec<Block> {
    rewrite(blocks, definitions, cwd, LocalMode::Plain)
}

/// `rewritten` with clickable link targets preserved on previewable local file links.
pub(super) fn rewritten_interactive(
    blocks: &[Block],
    definitions: &Definitions,
    cwd: Option<&str>,
) -> Vec<Block> {
    rewrite(blocks, definitions, cwd, LocalMode::Interactive)
}

/// `rewritten` for the document reader: hides destinations for web and local file links that
/// carry a visible label, and falls back to the visible destination when the label is empty or
/// invisible.
pub(super) fn rewritten_reader(
    blocks: &[Block],
    definitions: &Definitions,
    cwd: Option<&str>,
) -> Vec<Block> {
    rewrite(blocks, definitions, cwd, LocalMode::Reader)
}

fn rewrite(
    blocks: &[Block],
    definitions: &Definitions,
    cwd: Option<&str>,
    mode: LocalMode,
) -> Vec<Block> {
    resolve_references(blocks, definitions)
        .iter()
        .map(|block| self::block(block, cwd, mode))
        .collect()
}

fn block(block: &Block, cwd: Option<&str>, mode: LocalMode) -> Block {
    match &**block {
        MdBlock::Paragraph(children) => {
            Arc::new(MdBlock::Paragraph(inlines(children, cwd, true, mode)))
        }
        MdBlock::Heading { level, children } => Arc::new(MdBlock::Heading {
            level: *level,
            children: inlines(children, cwd, true, mode),
        }),
        MdBlock::BlockQuote(children) => Arc::new(MdBlock::BlockQuote(blocks(children, cwd, mode))),
        MdBlock::List(list) => Arc::new(MdBlock::List(MdList {
            items: list
                .items
                .iter()
                .map(|item| {
                    Arc::new(MdListItem {
                        children: blocks(&item.children, cwd, mode),
                        checked: item.checked,
                    })
                })
                .collect(),
            // The oracle numbers every ordered list `1.`, whatever delimiter the source has.
            marker: if list.start.is_some() {
                '.'
            } else {
                list.marker
            },
            ..list.clone()
        })),
        MdBlock::Table(table) => {
            let cells = |cells: &[Vec<MdInline>]| -> Vec<Vec<MdInline>> {
                cells
                    .iter()
                    .map(|cell| inlines(cell, cwd, false, mode))
                    .collect()
            };
            Arc::new(MdBlock::Table(MdTable {
                align: table.align.clone(),
                header: cells(&table.header),
                rows: table.rows.iter().map(|row| cells(row)).collect(),
            }))
        }
        MdBlock::CodeBlock(code) if !code.fenced => {
            let mut indented = String::with_capacity(code.code.len() + 16);
            for line in code.code.split_inclusive('\n') {
                if !line.trim_end_matches(['\r', '\n']).is_empty() {
                    indented.push_str("    ");
                }
                indented.push_str(line);
            }
            Arc::new(MdBlock::CodeBlock(MdCodeBlock {
                code: indented,
                info: code.info.clone(),
                fenced: false,
            }))
        }
        // a fenced code block, a rule, an HTML block, and a block of an extension the app does not
        // turn on (alerts)
        _ => Arc::clone(block),
    }
}

fn blocks(blocks: &[Block], cwd: Option<&str>, mode: LocalMode) -> Vec<Block> {
    blocks.iter().map(|b| block(b, cwd, mode)).collect()
}

/// `list` rewritten; `flow` is false inside a table cell, where a line break stays a space.
fn inlines(list: &[MdInline], cwd: Option<&str>, flow: bool, mode: LocalMode) -> Vec<MdInline> {
    let mut out = Vec::with_capacity(list.len());
    // The last node written was a local link's path: `line_ends_with_local_link_target`.
    let mut after_link = false;
    for (index, node) in list.iter().enumerate() {
        let mut linked = false;
        match node {
            MdInline::SoftBreak if flow && after_link && colon_follows(list.get(index + 1)) => {}
            MdInline::Link {
                destination,
                children,
                title,
            } if mode == LocalMode::Reader => {
                let (nodes, ended_local) = reader_link(destination, children, title, cwd, flow);
                out.extend(nodes);
                linked = flow && ended_local;
            }
            MdInline::Link {
                destination,
                children,
                ..
            } if local_links::is_local_path_like(destination) => {
                out.extend(local_link(
                    destination,
                    children,
                    cwd,
                    mode == LocalMode::Interactive,
                ));
                linked = flow;
            }
            _ => out.push(inline(node, cwd, flow, mode)),
        }
        after_link = linked;
    }
    out
}

/// Whether the text `node` starts, after its blanks, with a colon.
fn colon_follows(node: Option<&MdInline>) -> bool {
    matches!(node, Some(MdInline::Text(text)) if text.trim_start().starts_with(':'))
}

fn inline(node: &MdInline, cwd: Option<&str>, flow: bool, mode: LocalMode) -> MdInline {
    let children =
        |children: &[MdInline]| -> Arc<[MdInline]> { inlines(children, cwd, flow, mode).into() };
    match node {
        MdInline::Emphasis(c) => MdInline::Emphasis(children(c)),
        MdInline::Strong(c) => MdInline::Strong(children(c)),
        MdInline::Strikethrough(c) => MdInline::Strikethrough(children(c)),
        // A URL written in the text is a link of its own text; its character references stay
        // undecoded in rtwk's parse, the oracle decodes them before it finds the URL.
        MdInline::Link {
            destination,
            children: c,
            title,
        } if matches!(&c[..], [MdInline::Text(text)] if **text == **destination) => {
            let decoded: Arc<str> = decoded(destination).into();
            MdInline::Link {
                destination: Arc::clone(&decoded),
                children: Arc::from([MdInline::Text(MdText::new(decoded))]),
                title: title.clone(),
            }
        }
        MdInline::Link {
            destination,
            children: c,
            title,
        } => MdInline::Link {
            destination: Arc::clone(destination),
            children: children(c),
            title: title.clone(),
        },
        other => other.clone(),
    }
}

/// `text` with its character references (`&amp;`, `&#x41;`) replaced by what they stand for.
fn decoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|end| {
            *end <= 32
                && rest[1..*end]
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '#')
        });
        match end.and_then(|end| decode_entity(&rest[..=end]).map(|c| (c, end))) {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A local link as nodes: `label (path)` where the label has visible text, `path` alone where
/// not. The label's line breaks are spaces (`push_local_link_label_break`).
fn local_link(
    destination: &str,
    label: &[MdInline],
    cwd: Option<&str>,
    link_files: bool,
) -> Vec<MdInline> {
    let display = local_links::display(destination, cwd);
    let path = MdInline::code(&display);
    let target = if link_files && local_links::is_previewable_file(destination) {
        MdInline::Link {
            destination: Arc::from(destination),
            children: Arc::from([path]),
            title: None,
        }
    } else {
        path
    };
    if !has_visible_label(label, None) {
        return vec![target];
    }
    let mut out = inlines(
        label,
        cwd,
        false,
        if link_files {
            LocalMode::Interactive
        } else {
            LocalMode::Plain
        },
    );
    spaced(&mut out);
    out.extend([MdInline::text(" ("), target, MdInline::text(")")]);
    out
}

/// A link inside the document reader (`hide_reader_link_destination`): web and previewable local
/// links hide their destination when they carry a visible label, and keep a visible destination
/// when their label is empty, blank, or zero-width.
fn reader_link(
    destination: &Arc<str>,
    label: &[MdInline],
    title: &Option<Arc<str>>,
    cwd: Option<&str>,
    flow: bool,
) -> (Vec<MdInline>, bool) {
    let decoded_dest: Arc<str> = if matches!(label, [MdInline::Text(text)] if **text == **destination)
    {
        decoded(destination).into()
    } else {
        Arc::clone(destination)
    };
    let is_file = local_links::is_previewable_file(&decoded_dest);
    let is_web = web_destination(&decoded_dest).is_some();
    if is_file || is_web {
        if has_visible_label(label, None) {
            let children: Arc<[MdInline]> = if matches!(label, [MdInline::Text(text)] if **text == **destination)
            {
                Arc::from([MdInline::Text(MdText::new(Arc::clone(&decoded_dest)))])
            } else {
                inlines(label, cwd, flow, LocalMode::Reader).into()
            };
            return (
                vec![MdInline::Link {
                    destination: decoded_dest,
                    children,
                    title: title.clone(),
                }],
                false,
            );
        }
        let visible = if is_file {
            MdInline::code(&local_links::display(&decoded_dest, cwd))
        } else {
            MdInline::Text(MdText::new(Arc::clone(&decoded_dest)))
        };
        return (
            vec![MdInline::Link {
                destination: decoded_dest,
                children: Arc::from([visible]),
                title: title.clone(),
            }],
            is_file,
        );
    }
    if local_links::is_local_path_like(&decoded_dest) {
        return (local_link(&decoded_dest, label, cwd, false), true);
    }
    let children: Arc<[MdInline]> = inlines(label, cwd, flow, LocalMode::Reader).into();
    (
        expand_link_destination(
            &decoded_dest,
            &children,
            title,
            LinkDisplay::WithDestination,
            None,
        ),
        false,
    )
}

/// Expands link destinations on chat Markdown blocks so `MarkdownView` can run with
/// `LinkDestinations::Hidden` without appending raw `file://` suffixes onto already-formatted
/// local file links.
pub(super) fn with_link_destinations(
    blocks: &[Block],
    display: LinkDisplay,
    seg: Measure,
) -> Vec<Block> {
    blocks
        .iter()
        .map(|block| link_block(block, display, seg))
        .collect()
}

/// Whether `blocks` contain any `mailto:` link (or a Mermaid fence mentioning `mailto:`), which
/// needs explicit `http`/`https`-only `hyperlink_schemes` so `mailto:` is not turned into an OSC 8
/// hyperlink while all other documents reuse `MarkdownView`'s zero-alloc default.
pub(super) fn contains_mailto(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match &**block {
        MdBlock::Paragraph(c) | MdBlock::Heading { children: c, .. } => inlines_have_mailto(c),
        MdBlock::BlockQuote(c) | MdBlock::Alert { children: c, .. } => contains_mailto(c),
        MdBlock::List(list) => list
            .items
            .iter()
            .any(|item| contains_mailto(&item.children)),
        MdBlock::Table(table) => {
            table.header.iter().any(|c| inlines_have_mailto(c))
                || table.rows.iter().flatten().any(|c| inlines_have_mailto(c))
        }
        MdBlock::CodeBlock(code) => {
            code.fenced
                && code.info.trim().eq_ignore_ascii_case("mermaid")
                && code.code.to_ascii_lowercase().contains("mailto:")
        }
        _ => false,
    })
}

fn inlines_have_mailto(list: &[MdInline]) -> bool {
    list.iter().any(|node| match node {
        MdInline::Link {
            destination,
            children,
            ..
        } => {
            destination
                .get(..7)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("mailto:"))
                || inlines_have_mailto(children)
        }
        MdInline::Emphasis(c)
        | MdInline::Strong(c)
        | MdInline::Strikethrough(c)
        | MdInline::Reference { children: c, .. } => inlines_have_mailto(c),
        _ => false,
    })
}

fn link_block(block: &Block, display: LinkDisplay, seg: Measure) -> Block {
    match &**block {
        MdBlock::Paragraph(children) => {
            Arc::new(MdBlock::Paragraph(link_inlines(children, display, seg)))
        }
        MdBlock::Heading { level, children } => Arc::new(MdBlock::Heading {
            level: *level,
            children: link_inlines(children, display, seg),
        }),
        MdBlock::BlockQuote(children) => Arc::new(MdBlock::BlockQuote(with_link_destinations(
            children, display, seg,
        ))),
        MdBlock::List(list) => Arc::new(MdBlock::List(MdList {
            items: list
                .items
                .iter()
                .map(|item| {
                    Arc::new(MdListItem {
                        children: with_link_destinations(&item.children, display, seg),
                        checked: item.checked,
                    })
                })
                .collect(),
            ..list.clone()
        })),
        MdBlock::Table(table) => {
            let cells = |cells: &[Vec<MdInline>]| -> Vec<Vec<MdInline>> {
                cells
                    .iter()
                    .map(|cell| link_inlines(cell, display, seg))
                    .collect()
            };
            Arc::new(MdBlock::Table(MdTable {
                align: table.align.clone(),
                header: cells(&table.header),
                rows: table.rows.iter().map(|row| cells(row)).collect(),
            }))
        }
        _ => Arc::clone(block),
    }
}

fn link_inlines(list: &[MdInline], display: LinkDisplay, seg: Measure) -> Vec<MdInline> {
    let mut out = Vec::with_capacity(list.len());
    for node in list {
        match node {
            MdInline::Emphasis(c) => {
                out.push(MdInline::Emphasis(link_inlines(c, display, seg).into()));
            }
            MdInline::Strong(c) => {
                out.push(MdInline::Strong(link_inlines(c, display, seg).into()));
            }
            MdInline::Strikethrough(c) => {
                out.push(MdInline::Strikethrough(
                    link_inlines(c, display, seg).into(),
                ));
            }
            MdInline::Link {
                destination,
                children,
                title,
            } => {
                // Local path-like links already carry their formatted code span as their label.
                if local_links::is_local_path_like(destination) {
                    out.push(node.clone());
                } else {
                    let children: Arc<[MdInline]> = link_inlines(children, display, seg).into();
                    out.extend(expand_link_destination(
                        destination,
                        &children,
                        title,
                        display,
                        Some(seg),
                    ));
                }
            }
            other => out.push(other.clone()),
        }
    }
    out
}

fn expand_link_destination(
    destination: &Arc<str>,
    children: &Arc<[MdInline]>,
    title: &Option<Arc<str>>,
    display: LinkDisplay,
    seg: Option<Measure>,
) -> Vec<MdInline> {
    if destination.is_empty() {
        return vec![MdInline::Link {
            destination: Arc::clone(destination),
            children: Arc::clone(children),
            title: title.clone(),
        }];
    }
    let visible = has_visible_label(children, seg);
    let is_web = web_destination(destination).is_some();
    if !visible {
        return vec![MdInline::Link {
            destination: Arc::clone(destination),
            children: Arc::from([MdInline::Text(MdText::new(Arc::clone(destination)))]),
            title: title.clone(),
        }];
    }
    if display == LinkDisplay::LabelOnly && is_web {
        return vec![MdInline::Link {
            destination: Arc::clone(destination),
            children: Arc::clone(children),
            title: title.clone(),
        }];
    }
    let label = plain(children);
    let trimmed = label.trim();
    if trimmed == destination.as_ref() || destination.strip_prefix("mailto:") == Some(trimmed) {
        return vec![MdInline::Link {
            destination: Arc::clone(destination),
            children: Arc::clone(children),
            title: title.clone(),
        }];
    }
    vec![
        MdInline::Link {
            destination: Arc::clone(destination),
            children: Arc::clone(children),
            title: title.clone(),
        },
        MdInline::text(" ("),
        MdInline::Link {
            destination: Arc::clone(destination),
            children: Arc::from([MdInline::Text(MdText::new(Arc::clone(destination)))]),
            title: title.clone(),
        },
        MdInline::text(")"),
    ]
}

/// Whether `nodes` have at least one visible non-whitespace character (oracle `has_visible_label`:
/// excludes empty, whitespace-only, and zero-width labels such as `\u{200d}`).
fn has_visible_label(nodes: &[MdInline], seg: Option<Measure>) -> bool {
    let text = plain(nodes);
    if text.trim().is_empty() {
        return false;
    }
    match seg {
        Some(seg) => seg.width(&text) > 0,
        None => string_width(&text, TextMode::Graphemes, 1) > 0,
    }
}

/// A hard or soft break in a label becomes a single space (`SoftBreaks::Line` would otherwise
/// split the label across lines).
fn spaced(nodes: &mut [MdInline]) {
    for node in nodes {
        match node {
            MdInline::HardBreak | MdInline::SoftBreak => *node = MdInline::text(" "),
            MdInline::Emphasis(children)
            | MdInline::Strong(children)
            | MdInline::Strikethrough(children) => {
                let mut copy = children.to_vec();
                spaced(&mut copy);
                *children = copy.into();
            }
            _ => {}
        }
    }
}

/// The text `nodes` read as: what the oracle tests for "a label with text in it".
fn plain(nodes: &[MdInline]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            MdInline::Text(text) => out.push_str(text),
            MdInline::Code(text) => out.push_str(text),
            MdInline::Emphasis(children)
            | MdInline::Strong(children)
            | MdInline::Strikethrough(children) => out.push_str(&plain(children)),
            MdInline::Link { children, .. } => out.push_str(&plain(children)),
            MdInline::Image { .. } => out.push_str(&node.alt()),
            MdInline::Reference { children, .. } => out.push_str(&plain(children)),
            MdInline::SoftBreak | MdInline::HardBreak => out.push(' '),
            // the oracle reads a formula as the text it was written as, so a label of only a
            // formula (`[$\alpha$](src/lib.rs)`) has text in it and is no bare path
            MdInline::Math { source, .. } => out.push_str(source),
            // footnote references belong to an extension the app does not turn on
            _ => {}
        }
    }
    out
}
