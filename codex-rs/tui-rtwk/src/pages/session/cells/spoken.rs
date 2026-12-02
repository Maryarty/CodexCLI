//! A spoken answer of the assistant (oracle `AgentMarkdownCell::new_spoken`): the Markdown of
//! the message in the frame of an assistant message, and the words of it that read as paths of
//! the workspace (`src/lib.rs:42`) underlined and linked when the host finds the file there
//! (`spoken_artifacts.rs`). A word that is already a link stays what it is.
//!
//! Flutter: resolve workspace file paths directly in the parsed Markdown `Block` AST via
//! `features::link_spoken`, then render natively with `MarkdownView` (no `LayoutBuilder` line
//! flattening).

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use rtwk::provider::Provider;
use rtwk::style::Span;
use rtwk::{AnyWidget, Cx, State, StatefulWidget, impl_widget};
use rtwk_rich::markdown::{
    Block, Definitions, LinkDestinations, MarkdownTheme, MarkdownView, MdBlock, MdInline, MdList,
    MdListItem, MdTable, MdText, TableOverflow,
};

use codex_tui_core::app::facts::{Rendering, TuiSettings};
use codex_tui_core::data::links::{LinkDisplay, web_destination};

use super::agent::{Look, framed};
use super::citation;
use super::strings::Strings;
use crate::app::theme::Tokens;
use crate::widgets::markdown::LinkTaps;

/// The message `text` of a spoken answer, `cwd` the session's directory (what its paths and
/// file directives are read against).
pub(super) fn message(text: &str, cwd: Option<&str>, look: &Look<'_>) -> AnyWidget {
    framed(
        SpokenBody {
            text: text.to_owned(),
            cwd: cwd.map(str::to_owned),
            theme: look.markdown.clone(),
            cells: look.cells,
        }
        .into(),
        look,
    )
}

#[derive(Clone, PartialEq)]
struct SpokenBody {
    text: String,
    cwd: Option<String>,
    theme: MarkdownTheme,
    cells: &'static Strings,
}

struct ParsedSpoken {
    text: String,
    cwd: Option<String>,
    cells: &'static Strings,
    rendering: Rendering,
    blocks: Rc<[Block]>,
    definitions: Definitions,
    leaves: Vec<Vec<Span>>,
}

#[derive(Default)]
struct SpokenBodyState {
    parsed: Option<ParsedSpoken>,
}

impl SpokenBodyState {
    fn sync(&mut self, w: &SpokenBody, rendering: Rendering) {
        if self.parsed.as_ref().is_some_and(|p| {
            p.rendering == rendering
                && p.text == w.text
                && p.cwd == w.cwd
                && p.cells == w.cells
        }) {
            return;
        }
        let view = citation::view_with(&w.text, false, w.cwd.as_deref(), w.cells, rendering);
        let blocks: Rc<[Block]> = view.blocks.unwrap_or_default();
        let definitions = view.definitions;
        let mut leaves = Vec::new();
        collect_text_leaves(&blocks, &mut leaves);
        self.parsed = Some(ParsedSpoken {
            text: w.text.clone(),
            cwd: w.cwd.clone(),
            cells: w.cells,
            rendering,
            blocks,
            definitions,
            leaves,
        });
    }
}

impl StatefulWidget for SpokenBody {
    type State = SpokenBodyState;

    fn create_state(&self) -> SpokenBodyState {
        SpokenBodyState::default()
    }
}

impl_widget!(stateful eq SpokenBody);

impl State for SpokenBodyState {
    type Widget = SpokenBody;
    type Msg = ();

    fn did_change_dependencies(&mut self, w: &SpokenBody, cx: &mut Cx<'_, Self>) {
        let rendering = Provider::<TuiSettings>::maybe_of(cx, true)
            .map_or_else(Rendering::default, |settings| settings.rendering);
        self.sync(w, rendering);
    }

    fn did_update_widget(&mut self, _old: &SpokenBody, w: &SpokenBody, _cx: &mut Cx<'_, Self>) {
        let rendering = self
            .parsed
            .as_ref()
            .map_or_else(Rendering::default, |p| p.rendering);
        self.sync(w, rendering);
    }

    fn build(&self, w: &SpokenBody, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let Some(parsed) = &self.parsed else {
            return AnyWidget::default();
        };
        let link_display = Tokens::link_display(cx);
        let taps = Provider::<LinkTaps>::maybe_of(cx, true).map(|t| t.0.clone());
        let blocks = parsed.blocks.clone();
        let definitions = parsed.definitions.clone();
        let theme = w.theme.clone();
        crate::features::link_spoken(cx, w.cwd.as_deref(), parsed.leaves.clone(), move |linked| {
            let mut cursor = linked.into_iter();
            let patched = patch_blocks(&blocks, &mut cursor, link_display);
            let schemes = BTreeSet::from([
                "http".to_owned(),
                "https".to_owned(),
                "file".to_owned(),
            ]);
            let markdown = MarkdownView::blocks(patched, definitions)
                .theme(theme)
                .hyperlink_schemes(schemes)
                .link_destinations(LinkDestinations::Hidden)
                .table_overflow(TableOverflow::Records);
            match taps {
                Some(taps) => markdown.on_link_tap(taps).into(),
                None => markdown.into(),
            }
        })
    }
}

/// Collects every plain `MdInline::Text` leaf outside existing links so `link_spoken` scans and
/// registers workspace file interests without touching existing hyperlinks.
fn collect_text_leaves(blocks: &[Block], out: &mut Vec<Vec<Span>>) {
    for block in blocks {
        match &**block {
            MdBlock::Paragraph(inlines)
            | MdBlock::Heading {
                children: inlines, ..
            } => collect_inline_leaves(inlines, out),
            MdBlock::BlockQuote(children) | MdBlock::Alert { children, .. } => {
                collect_text_leaves(children, out);
            }
            MdBlock::List(list) => {
                for item in &list.items {
                    collect_text_leaves(&item.children, out);
                }
            }
            MdBlock::Table(table) => {
                for cell in &table.header {
                    collect_inline_leaves(cell, out);
                }
                for row in &table.rows {
                    for cell in row {
                        collect_inline_leaves(cell, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn collect_inline_leaves(inlines: &[MdInline], out: &mut Vec<Vec<Span>>) {
    for inline in inlines {
        match inline {
            MdInline::Text(text) => out.push(vec![Span::new(text.as_str().to_owned())]),
            MdInline::Emphasis(children)
            | MdInline::Strong(children)
            | MdInline::Strikethrough(children)
            | MdInline::Reference { children, .. } => collect_inline_leaves(children, out),
            // Existing links stay what they are; do not scan inside them.
            MdInline::Link { .. } => {}
            _ => {}
        }
    }
}

fn patch_blocks(
    blocks: &[Block],
    linked: &mut impl Iterator<Item = Vec<Span>>,
    display: LinkDisplay,
) -> Vec<Block> {
    blocks
        .iter()
        .map(|block| match &**block {
            MdBlock::Paragraph(inlines) => {
                Arc::new(MdBlock::Paragraph(patch_inlines(inlines, linked, display)))
            }
            MdBlock::Heading { level, children } => Arc::new(MdBlock::Heading {
                level: *level,
                children: patch_inlines(children, linked, display),
            }),
            MdBlock::BlockQuote(children) => {
                Arc::new(MdBlock::BlockQuote(patch_blocks(children, linked, display)))
            }
            MdBlock::Alert { kind, children } => Arc::new(MdBlock::Alert {
                kind: *kind,
                children: patch_blocks(children, linked, display),
            }),
            MdBlock::List(list) => Arc::new(MdBlock::List(MdList {
                items: list
                    .items
                    .iter()
                    .map(|item| {
                        Arc::new(MdListItem {
                            children: patch_blocks(&item.children, linked, display),
                            checked: item.checked,
                        })
                    })
                    .collect(),
                ..list.clone()
            })),
            MdBlock::Table(table) => Arc::new(MdBlock::Table(MdTable {
                align: table.align.clone(),
                header: table
                    .header
                    .iter()
                    .map(|cell| patch_inlines(cell, linked, display))
                    .collect(),
                rows: table
                    .rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|cell| patch_inlines(cell, linked, display))
                            .collect()
                    })
                    .collect(),
            })),
            _ => Arc::clone(block),
        })
        .collect()
}

fn patch_inlines(
    inlines: &[MdInline],
    linked: &mut impl Iterator<Item = Vec<Span>>,
    display: LinkDisplay,
) -> Vec<MdInline> {
    let mut out = Vec::with_capacity(inlines.len());
    for inline in inlines {
        match inline {
            MdInline::Text(text) => {
                let Some(spans) = linked.next() else {
                    out.push(MdInline::Text(text.clone()));
                    continue;
                };
                for span in spans {
                    if let Some(url) = span.style.link {
                        out.push(MdInline::Link {
                            destination: url,
                            children: Arc::from([MdInline::Text(MdText::new(Arc::from(
                                span.text.as_str(),
                            )))]),
                            title: None,
                        });
                    } else {
                        out.push(MdInline::Text(MdText::new(Arc::from(span.text.as_str()))));
                    }
                }
            }
            MdInline::Emphasis(children) => {
                out.push(MdInline::Emphasis(
                    patch_inlines(children, linked, display).into(),
                ));
            }
            MdInline::Strong(children) => {
                out.push(MdInline::Strong(
                    patch_inlines(children, linked, display).into(),
                ));
            }
            MdInline::Strikethrough(children) => {
                out.push(MdInline::Strikethrough(
                    patch_inlines(children, linked, display).into(),
                ));
            }
            MdInline::Reference {
                label,
                children,
                kind,
                image,
            } => {
                out.push(MdInline::Reference {
                    label: Arc::clone(label),
                    children: patch_inlines(children, linked, display).into(),
                    kind: *kind,
                    image: *image,
                });
            }
            MdInline::Link {
                destination,
                children,
                title,
            } => {
                if let Some(web) = web_destination(destination) {
                    let dest: Arc<str> = Arc::from(web);
                    let label = plain_text(children);
                    let same = label.trim() == dest.as_ref();
                    if display == LinkDisplay::LabelOnly || same || label.trim().is_empty() {
                        out.push(MdInline::Link {
                            destination: dest,
                            children: Arc::clone(children),
                            title: title.clone(),
                        });
                    } else {
                        out.push(MdInline::Link {
                            destination: Arc::clone(&dest),
                            children: Arc::clone(children),
                            title: title.clone(),
                        });
                        out.push(MdInline::text(" ("));
                        out.push(MdInline::Link {
                            destination: Arc::clone(&dest),
                            children: Arc::from([MdInline::Text(MdText::new(dest))]),
                            title: title.clone(),
                        });
                        out.push(MdInline::text(")"));
                    }
                } else {
                    // Only a web address stays a hyperlink (oracle `web_destination`).
                    out.extend(children.iter().cloned());
                }
            }
            other => out.push(other.clone()),
        }
    }
    out
}

fn plain_text(inlines: &[MdInline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            MdInline::Text(t) => out.push_str(t),
            MdInline::Code(c) => out.push_str(c),
            MdInline::Emphasis(c)
            | MdInline::Strong(c)
            | MdInline::Strikethrough(c)
            | MdInline::Link { children: c, .. }
            | MdInline::Image { children: c, .. }
            | MdInline::Reference { children: c, .. } => out.push_str(&plain_text(c)),
            MdInline::SoftBreak | MdInline::HardBreak => out.push(' '),
            MdInline::Math { source, .. } => out.push_str(source),
            _ => {}
        }
    }
    out
}
