// cell: Item::User(_)
//! The user's message cell (oracle history_cell/messages.rs
//! `UserHistoryCell`): the prompt mark and the text on the prompt surface, a
//! label for each attached image above it, one blank row of the surface
//! above and below. Typed text is Markdown (links keep their destination);
//! text with inline elements (placeholders, mentions) is drawn as written
//! with the elements in the accent.
//!
//! Flutter: a `DecoratedBox` (the surface) over `Row[prompt mark,
//! Expanded(body)]`; the body is a `MarkdownBody`, or a `Text.rich` whose
//! spans carry the element style.

use std::ops::Range;

use codex_tui_core::data::links::web_destination;
use codex_tui_core::threads::{Item, UserPrompt};

use linkify::{LinkFinder, LinkKind};
use rtwk::gestures::ExcludeSelection;
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisSize, Padding, Row,
    SizedBox,
};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{DefaultTextStyle, LineBreaks};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, State, StatefulWidget, impl_widget};
use rtwk_rich::markdown::{
    MarkdownStream, MarkdownTheme, MarkdownView, MdBlock, MdInline, resolve_references,
};

use crate::app::theme::Tokens;
use crate::pages::session::strings::Strings as Chat;

use crate::pages::session::transcript::copy::Fill;

use super::citation::{Filled, filled_rows};
use super::dispatch::{CellEnv, Place, below};
use super::strings::Strings;
use super::text::{Gap, Part, Texts};

/// What a prompt is drawn with: the surface, the colours, the tables.
pub struct Look<'a> {
    pub surface: Style,
    pub tokens: &'a Tokens,
    pub chat: &'a Chat,
    pub cells: &'a Strings,
    pub markdown: &'a MarkdownTheme,
    /// The marked prompt of a browsing sheet: its body reversed, the mark as it is
    /// (oracle `TranscriptView::set_highlight`).
    pub highlighted: bool,
    /// The copy mode's block of the body, drawn apart and filled (a quote or a code block).
    pub block: Option<usize>,
    /// The whole prompt is the copy target: every cell of its rows is reversed, the padding ones
    /// included (its surface is the reversed one: a box paints its cells whole).
    pub filled: bool,
}

/// The texts of the cell: a label for each attached image, then the prompt
/// mark (a gutter) and the body. A body the Markdown view lays out is the
/// gap: rtwk gives no text of a document that is not mounted.
pub fn texts(prompt: &UserPrompt, chat: &Chat, cells: &Strings) -> Texts {
    let shown = prompt.shown();
    let text = shown.text.trim_end();
    let mut parts: Vec<Part> = prompt
        .images
        .iter()
        .map(|number| Part::text(cells.label(cells.image_label, &number.to_string())))
        .collect();
    if !text.is_empty() {
        if prompt.elements.is_empty() && has_markup(text) {
            return Texts::Gap(Gap::Markdown);
        }
        // the blank row under the labels
        if !parts.is_empty() {
            parts.push(Part::gap());
        }
        parts.push(Part::gutter(chat.prompt.trim_end()));
        parts.push(Part::text(text));
    }
    Texts::Exact(parts)
}

/// The cell of `prompt`; `joins_previous` when it follows another prompt
/// with no turn between (no blank row above).
pub fn panel(prompt: &UserPrompt, look: &Look<'_>, joins_previous: bool) -> BoxWidget {
    let Look {
        surface,
        tokens,
        chat,
        cells,
        markdown,
        highlighted,
        block,
        filled,
    } = look;
    let shown = prompt.shown();
    let text = shown.text.trim_end();
    let mut content = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch);
    // labels and inline elements are the accent that reads on the painted surface
    // (oracle `user_message_element_style`)
    let element = tokens.accent_on(surface);
    if !prompt.images.is_empty() {
        let labels = prompt.images.iter().map(|number| {
            Text::new(cells.label(cells.image_label, &number.to_string())).style(element.clone())
        });
        content = content.child(Padding::new(
            EdgeInsets::only(2, 0, 1, i32::from(!text.is_empty())),
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .children(labels.map(Into::into)),
        ));
    }
    if !text.is_empty() {
        content = content.child(PromptBody {
            text: text.to_owned(),
            has_elements: !prompt.elements.is_empty(),
            elements: shown.elements.into_owned(),
            element_style: element,
            prompt_mark: chat.prompt.trim_end().to_owned(),
            prompt_mark_style: tokens.history_prompt_mark(),
            markdown: (*markdown).clone(),
            highlighted: *highlighted,
            block: *block,
        });
    }
    let reverse = Style::new().attrs(Attrs::REVERSE);
    let (surface, content): (Style, AnyWidget) = if *filled {
        (
            surface.clone().attrs(Attrs::REVERSE),
            DefaultTextStyle::new(reverse, content).into(),
        )
    } else {
        (surface.clone(), content.into())
    };
    BoxWidget::new()
        .style(surface)
        .padding(EdgeInsets::only(0, i32::from(!joins_previous), 0, 1))
        .child(content)
}

#[derive(Clone, PartialEq)]
struct PromptBody {
    text: String,
    has_elements: bool,
    elements: Vec<Range<usize>>,
    element_style: Style,
    prompt_mark: String,
    prompt_mark_style: Style,
    markdown: MarkdownTheme,
    highlighted: bool,
    block: Option<usize>,
}

#[derive(Default)]
struct PromptBodyState {
    checked: Option<(String, bool)>,
    has_markup: bool,
    math: bool,
    filled_view: Option<MarkdownView>,
}

impl PromptBodyState {
    fn sync(&mut self, widget: &PromptBody, math: bool) {
        let text_changed = self
            .checked
            .as_ref()
            .is_none_or(|(text, has_elements)| *text != widget.text || *has_elements != widget.has_elements);
        if text_changed {
            self.has_markup = !widget.has_elements && has_markup(&widget.text);
            self.checked = Some((widget.text.clone(), widget.has_elements));
            self.filled_view = None;
        }
        if self.math != math {
            self.math = math;
            self.filled_view = None;
        }
        if widget.block.is_some() && self.has_markup {
            if self.filled_view.is_none() {
                self.filled_view = Some(crate::widgets::markdown::view(&widget.text, math));
            }
        } else {
            self.filled_view = None;
        }
    }
}

impl StatefulWidget for PromptBody {
    type State = PromptBodyState;

    fn create_state(&self) -> PromptBodyState {
        PromptBodyState::default()
    }
}

impl_widget!(stateful eq PromptBody);

impl State for PromptBodyState {
    type Widget = PromptBody;
    type Msg = ();

    fn did_change_dependencies(&mut self, widget: &PromptBody, cx: &mut Cx<'_, Self>) {
        let math = crate::widgets::markdown::math_preference(cx);
        self.sync(widget, math);
    }

    fn did_update_widget(&mut self, _old: &PromptBody, widget: &PromptBody, _cx: &mut Cx<'_, Self>) {
        self.sync(widget, self.math);
    }

    fn build(&self, widget: &PromptBody, _cx: &mut Cx<'_, Self>) -> AnyWidget {
        if let Some(block) = widget.block
            && self.has_markup
            && let Some(view) = &self.filled_view
        {
            let filled = Filled {
                block,
                bullet: widget.prompt_mark.clone(),
                bullet_style: widget.prompt_mark_style.clone(),
            };
            return match view.blocks.clone() {
                Some(blocks) if block < blocks.len() => {
                    filled_rows(&widget.markdown, &filled, &blocks, &view.definitions)
                }
                _ => crate::widgets::markdown::themed(view.clone(), widget.markdown.clone()).into(),
            };
        }
        let body: AnyWidget = if self.has_markup {
            crate::widgets::markdown::source(&widget.text, widget.markdown.clone()).into()
        } else {
            prompt_text_with_links(&widget.text, &widget.elements, &widget.element_style)
        };
        let body: AnyWidget = if widget.highlighted {
            DefaultTextStyle::new(Style::new().attrs(Attrs::REVERSE), body).into()
        } else {
            body
        };
        Row::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            // narrower than the mark, the mark is cut (oracle: the prefix is drawn whole)
            .overflow_intended(true)
            .spacing(1)
            .child(ExcludeSelection::new(
                Text::line(widget.prompt_mark.clone()).style(widget.prompt_mark_style.clone()),
            ))
            // one column of the text stays free (oracle: wrap width is width - 3)
            .child(Expanded::new(
                1,
                Padding::new(EdgeInsets::only(0, 0, 1, 0), body),
            ))
            .into()
    }
}

/// Plain prompt text (with optional inline elements) where bare web URLs keep their OSC 8
/// destinations and wrap only at whitespace or width (`LineBreaks::empty()`).
fn prompt_text_with_links(text: &str, elements: &[Range<usize>], element: &Style) -> AnyWidget {
    let mut spans = Vec::new();
    let push_linked = |spans: &mut Vec<Span>, slice: &str| {
        if slice.is_empty() {
            return;
        }
        let mut finder = LinkFinder::new();
        finder.kinds(&[LinkKind::Url]);
        for span in finder.spans(slice) {
            let piece = span.as_str();
            if span.kind() == Some(&LinkKind::Url) && web_destination(piece).is_some() {
                spans.push(Span::styled(piece.to_owned(), Style::new().link(piece)));
            } else {
                spans.push(Span::new(piece.to_owned()));
            }
        }
    };
    let mut cursor = 0;
    for range in elements {
        let Some(piece) = text.get(range.clone()) else {
            break;
        };
        push_linked(&mut spans, &text[cursor..range.start]);
        spans.push(Span::styled(piece.to_owned(), element.clone()));
        cursor = range.end;
    }
    push_linked(&mut spans, &text[cursor..]);
    Text::rich(spans).line_breaks(LineBreaks::empty()).into()
}

/// Whether Markdown changes how `text` reads (links with labels, emphasis, code, lists,
/// anything beyond plain paragraphs and bare URLs). Unresolved `[label]` tokens (such as
/// `[Image #1]` placeholders) stay plain text rather than counting as reference-link markup.
fn has_markup(text: &str) -> bool {
    let mut stream = MarkdownStream::new(text);
    let blocks = stream.blocks().to_vec();
    resolve_references(&blocks, stream.definitions())
        .iter()
        .any(|block| match block.as_ref() {
            MdBlock::Paragraph(inlines) => inlines.iter().any(|inline| match inline {
                MdInline::Text(_) | MdInline::SoftBreak | MdInline::HardBreak => false,
                MdInline::Link {
                    destination,
                    children,
                    ..
                } if matches!(&children[..], [MdInline::Text(label)] if **label == **destination) => {
                    false
                }
                _ => true,
            }),
            _ => true,
        })
}

/// A prompt with nothing to draw: no text (spaces and control characters aside) and no image.
/// The oracle's cell has no rows then (`transcript_hyperlink_lines`), and the cells around it
/// are laid out as if it were not there.
pub fn is_blank(prompt: &UserPrompt) -> bool {
    prompt.shown().text.trim().is_empty() && prompt.images.is_empty()
}

/// A prompt: the panel on the prompt surface; its blank row belongs to the transcript, outside the surface, and a prompt that joins the one above has none.
/// The cell of `item` when it is this file's (`cell_list!`).
pub fn view(item: &Item, env: &CellEnv<'_>, place: &Place) -> AnyWidget {
    let Item::User(prompt) = item else {
        return AnyWidget::default();
    };
    if is_blank(prompt) {
        return SizedBox::shrink().into();
    }
    let panel = panel(
        prompt,
        &Look {
            surface: env.prompt_surface.clone(),
            tokens: env.tokens,
            chat: env.chat,
            cells: env.cells,
            markdown: env.markdown,
            highlighted: place.highlighted,
            block: match place.fill {
                Some(Fill::Block(block)) => Some(block),
                _ => None,
            },
            filled: place.fill == Some(Fill::Row),
        },
        place.joins_prompt,
    );
    below(place.separator && !place.joins_prompt, panel.into())
}

/// A spoken prompt (a voice caption of the user; oracle `UserMessagePresentation::Spoken`): the
/// mark is the red bold of the voice controls and the text is plain, never Markdown. Its rows
/// carry the surface only under their glyphs (the oracle resolves the line style onto the spans),
/// and the blank rows above and below are unpainted. Speech transcripts can begin with
/// whitespace; the mark already supplies its separator.
///
/// Flutter: a `Column` of a blank row, a `Row[mark, Expanded(Text)]` and a blank row; the mark and
/// the text paint the surface themselves, not a `DecoratedBox` around the cell.
pub fn spoken(text: &str, env: &CellEnv<'_>, place: &Place) -> AnyWidget {
    let text = text.trim().to_owned();
    if text.is_empty() {
        return SizedBox::shrink().into();
    }
    let surface = env.prompt_surface.clone();
    let mark = match surface.bg {
        Some(bg) => crate::app::theme::voice::recording().bg(bg),
        None => crate::app::theme::voice::recording(),
    };
    let panel = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .child(SizedBox::new(None, Some(1), None))
        .child(
            Row::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .overflow_intended(true)
                .child(ExcludeSelection::new(SizedBox::new(
                    Some(2),
                    Some(1),
                    Some(
                        BoxWidget::new()
                            .style(mark.clone())
                            .child(Text::line(env.chat.prompt.trim_end()).style(mark))
                            .into(),
                    ),
                )))
                // one column of the text stays free (oracle: wrap width is width - 3)
                .child(Expanded::new(
                    1,
                    Padding::new(EdgeInsets::only(0, 0, 1, 0), Text::new(text).style(surface)),
                )),
        )
        .child(SizedBox::new(None, Some(1), None));
    below(place.separator, panel.into())
}
