//! The dialog of a presented request (S13): the question, the header, the
//! options and the hint, drawn from `present::body` of the prompt the model
//! holds for the request. Enter, the digits and each option's shortcut answer
//! it; Esc cancels (the oracle's `cancel_current_request`); `o` opens the
//! thread a request of another thread came from. A request whose prompt the
//! model does not hold gets the skeleton's dismiss dialog; a link to open is the app link dialog
//! of the select sheets.

use std::rc::Rc;

use rtwk::focus::{KeyBindings, KeyCombo};
use rtwk::gestures::Listener;
use rtwk::layout::{
    Align, Alignment, BoxWidget, Column, CrossAxisAlignment, EdgeInsets, MainAxisSize, Padding,
    SizedBox,
};
use rtwk::navigation::{Route, RouteBehavior, RouteSettings};
use rtwk::overlay::{Dialog, close_dialog, show_dialog};
use rtwk::prelude::HitTestBehavior;
use rtwk::provider::{read, select};
use rtwk::semantics::BlockSemantics;
use rtwk::style::{Attrs, Span, Style, TerminalBrightness};
use rtwk::text::{LineBreaks, Text, TextWrap};
use rtwk::{AnyWidget, BuildCx, Cx, Handler, Rebuild, State, StatefulWidget, impl_widget};
use rtwk_rich::highlight::{Highlighter, SyntaxTheme, language_named};

use codex_tui_core::app::RequestQueue;
use codex_tui_core::ids::RequestKey;
use codex_tui_core::keymap::actions::{APPROVAL_OPEN_FULLSCREEN, LIST_CANCEL};
use codex_tui_core::keymap::fixed;
use codex_tui_core::screens::ScreenIntent;
use codex_tui_core::screens::approvals::{Decision, Intent, Prompt};

use super::clip::{Block, Pane};
use super::dismiss::DismissDialog;
use super::form::FormView;
use super::present::{self, Body, Line, Piece, Tone};
use super::strings;
use super::user_input::UserInputView;
use crate::app::theme;
use crate::app::view::Hs;
use crate::keymap::{bindings, first_of_each, fixed_names, keymap};
use crate::pages::session::transcript::pager::{cover_options, covering};
use crate::sheets::select::app_link::{AppLinkView, Target};
use crate::widgets::options::{OptionStyles, Options, RichRow};

#[derive(Clone, Debug, PartialEq)]
pub struct RequestDialog {
    pub key: RequestKey,
    /// A `request_user_input` that opens on its confirmation of unanswered questions (the
    /// oracle's `open_unanswered_confirmation`; the debug menu's state).
    pub confirming: bool,
    /// This patch prompt is on the chat's pointer-pass-through route.
    pub patch_route: bool,
}

const PATCH_ROUTE: &str = "/patch-approval";

/// A patch prompt keeps the Navigator's key ownership while the visible transcript can
/// take pointer input. The pane itself still takes every hit in its bounds.
pub(crate) fn patch_route(key: RequestKey) -> Route {
    Route::with_settings(PatchRoute(key), RouteSettings::named(PATCH_ROUTE))
}

struct PatchRoute(RequestKey);

impl RouteBehavior for PatchRoute {
    fn build(&self, _cx: &mut BuildCx<'_>) -> AnyWidget {
        let pane = RequestDialog {
            key: self.0.clone(),
            confirming: false,
            patch_route: true,
        };
        BlockSemantics::new(Align::new(
            Alignment::BOTTOM_CENTER,
            Listener::new()
                .behavior(HitTestBehavior::Opaque)
                .child(pane),
        ))
        .into()
    }

    fn opaque(&self) -> bool {
        false
    }

    fn pops_on_back(&self) -> bool {
        false
    }
}

fn is_patch_route(route: &Route) -> bool {
    route.settings().name.as_deref() == Some(PATCH_ROUTE)
}

/// Whether the patch route currently covers the chat. Its composer remains inaccessible by mouse.
pub(crate) fn patch_route_active<S>(cx: &mut Cx<'_, S>) -> bool {
    Route::maybe_of(cx).is_some_and(|home| {
        !home.is_current()
            && home
                .navigator()
                .is_some_and(|nav| nav.routes().iter().any(is_patch_route))
    })
}

impl RequestDialog {
    fn close(&self, cx: &mut Cx<'_, RequestDialogState>, answer: Option<()>) {
        if !self.patch_route {
            close_dialog(cx, answer);
        } else if let Some(route) = Route::maybe_of(cx).filter(is_patch_route)
            && let Some(nav) = route.navigator()
        {
            if answer.is_some() {
                nav.remove_route_with(&route, ());
            } else {
                nav.remove_route(&route);
            }
        }
    }
}

pub struct RequestDialogState {
    options: Options,
    /// Cached bash syntax highlight for the active shell command.
    highlight: Option<(String, Highlighter)>,
    strings: &'static strings::Strings,
    pager_strings: &'static super::pager::strings::Strings,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Answer(usize),
    Move(i64),
    Enter,
    Cancel,
    OpenThread,
    /// `approval.open_fullscreen`: the request's text in the pager.
    Fullscreen,
}

impl StatefulWidget for RequestDialog {
    type State = RequestDialogState;

    fn create_state(&self) -> RequestDialogState {
        RequestDialogState {
            options: Options::new(),
            highlight: None,
            strings: &strings::EN,
            pager_strings: &super::pager::strings::EN,
        }
    }
}

impl_widget!(stateful eq RequestDialog);

/// The prompt the model holds for `key`, subscribed for `build()`.
fn prompt_of(key: &RequestKey, cx: &mut Cx<'_, RequestDialogState>) -> Option<Rc<Prompt>> {
    let key = key.clone();
    select::<RequestQueue, Option<Rc<Prompt>>, _>(cx, move |queue| {
        queue.get(&key).and_then(|entry| entry.prompt.clone())
    })
}

/// The prompt the model holds for `key`, read without subscribing (for `update()`).
fn read_prompt(key: &RequestKey, cx: &mut Cx<'_, RequestDialogState>) -> Option<Rc<Prompt>> {
    read::<RequestQueue, _>(cx)
        .get(key)
        .and_then(|entry| entry.prompt.clone())
}

impl RequestDialogState {
    fn sync_highlight(&mut self, prompt: Option<&Prompt>) {
        let command = match prompt {
            Some(Prompt::Exec(exec)) if exec.input.is_none() && exec.network_host.is_none() => {
                Some(exec.command.as_str())
            }
            _ => None,
        };
        match command {
            Some(cmd) if self.highlight.as_ref().is_some_and(|(cached, _)| cached == cmd) => {}
            Some(cmd) => {
                self.highlight = Some((cmd.to_owned(), Highlighter::new(language_named("bash"), cmd)));
            }
            None => self.highlight = None,
        }
    }
}

impl State for RequestDialogState {
    type Widget = RequestDialog;
    type Msg = Msg;

    fn dispose(&mut self) {
        self.options.dispose();
    }

    fn did_change_dependencies(&mut self, w: &RequestDialog, cx: &mut Cx<'_, Self>) {
        let key = w.key.clone();
        let patch_route = w.patch_route;
        let queued = select::<RequestQueue, bool, _>(cx, move |queue| {
            queue.get(&key).is_some_and(|entry| {
                !patch_route || matches!(entry.prompt.as_deref(), Some(Prompt::Patch(_)))
            })
        });
        if !queued {
            self.highlight = None;
            w.close(cx, None);
            return;
        }
        self.strings = strings::of(cx);
        self.pager_strings = super::pager::strings::of(cx);
        let prompt = read_prompt(&w.key, cx);
        self.sync_highlight(prompt.as_deref());
    }

    fn did_update_widget(
        &mut self,
        old: &RequestDialog,
        w: &RequestDialog,
        cx: &mut Cx<'_, Self>,
    ) {
        if old.key != w.key {
            let prompt = read_prompt(&w.key, cx);
            self.sync_highlight(prompt.as_deref());
        }
    }

    fn update(&mut self, msg: Msg, w: &RequestDialog, cx: &mut Cx<'_, Self>) -> Rebuild {
        let Some(prompt) = read_prompt(&w.key, cx) else {
            return Rebuild::No;
        };
        let s = self.strings;
        // A prompt with a view of its own sends its messages to that view.
        let Some(body) = present::body(&prompt, s) else {
            return Rebuild::No;
        };
        let hs = read::<Hs, _>(cx);
        let decision = match msg {
            Msg::Move(delta) => {
                self.options.step(delta, body.options.len());
                return Rebuild::No;
            }
            Msg::Fullscreen => {
                let doc = super::pager::doc(&prompt, s, self.pager_strings);
                if let Some(doc) = doc {
                    drop(show_dialog::<(), _>(
                        cx,
                        move |_| covering(doc.clone()),
                        cover_options(),
                    ));
                }
                return Rebuild::No;
            }
            Msg::OpenThread => {
                if body.open_thread {
                    cx.emit(&hs.open_thread, w.key.thread.clone());
                }
                return Rebuild::No;
            }
            Msg::Enter => body
                .options
                .get(self.options.cursor())
                .map(|option| option.decision.clone()),
            Msg::Answer(index) => body
                .options
                .get(index)
                .map(|option| option.decision.clone()),
            // The oracle's cancel: the list's cancel option.
            Msg::Cancel => body
                .options
                .iter()
                .map(|option| &option.decision)
                .find(|d| matches!(d, Decision::Cancel | Decision::DenyPermissions))
                .cloned(),
        };
        let Some(decision) = decision else {
            if msg == Msg::Cancel {
                cx.emit(&hs.dismiss, w.key.clone());
                w.close(cx, Some(()));
            }
            return Rebuild::No;
        };
        cx.emit(
            &hs.screen,
            ScreenIntent::Approvals(Intent::Answer {
                key: w.key.clone(),
                decision,
            }),
        );
        Rebuild::No
    }

    fn build(&self, w: &RequestDialog, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let prompt = prompt_of(&w.key, cx);
        if w.patch_route && !matches!(prompt.as_deref(), Some(Prompt::Patch(_))) {
            return AnyWidget::default();
        }
        let Some(prompt) = prompt else {
            return DismissDialog { key: w.key.clone() }.into();
        };
        // An elicitation whose schema the form takes is the form's dialog.
        if matches!(&*prompt, Prompt::Elicitation(elicitation) if elicitation.form.is_some()) {
            return FormView {
                key: w.key.clone(),
                prompt,
            }
            .into();
        }
        // A link to open (a tool suggestion, a sign-in, a URL) is the app link dialog; it closes
        // with the request, which this dialog watches (`did_change_dependencies`).
        if let Prompt::AppLink(link) = &*prompt {
            return AppLinkView {
                target: Target::Request(w.key.clone(), link.clone()),
            }
            .into();
        }
        // The questions of a `request_user_input` are the dialog of their own.
        if matches!(&*prompt, Prompt::UserInput(_)) {
            return UserInputView {
                key: w.key.clone(),
                prompt,
                confirming: w.confirming,
            }
            .into();
        }
        let tokens = theme::Tokens::of(cx);
        let syntax = SyntaxTheme::of(cx);
        let s = self.strings;
        let keys = keymap(cx);
        let Some(body) = present::body(&prompt, s) else {
            return DismissDialog { key: w.key.clone() }.into();
        };
        let tone = |tone: Tone| match tone {
            Tone::Plain => Style::new(),
            // the oracle's `.dim()`: the terminal's dim attribute
            Tone::Dim => Style::new().attrs(Attrs::DIM),
            Tone::Bold => tokens.bold(),
            Tone::Italic => Style::new().attrs(Attrs::ITALIC),
            Tone::Accent => tokens.accent(),
        };
        let spans = |pieces: &[Piece]| -> Vec<Span> {
            pieces
                .iter()
                .flat_map(|piece| {
                    crate::widgets::url_text::linked_spans(&piece.text, &tone(piece.tone), false)
                })
                .collect()
        };
        // The oracle's bottom pane: a blank row, the question in bold, the
        // header, the options (the cursor row in the accent colour, marked
        // `›`), a blank row and the hint, all two cells in.
        let flat = body.flat;
        let inset = |child: AnyWidget| if flat { child } else { inset(child) };
        // The header's row groups: the title, a blank row, then the lines the request has.
        let mut header: Vec<Block> = Vec::new();
        let blank = || Block {
            widget: SizedBox::fixed(0, 1).into(),
            text: String::new(),
        };
        if let Some(title) = &body.title {
            header.push(Block {
                widget: inset(
                    crate::widgets::url_text::linked_text(
                        title,
                        tokens.bold(),
                        LineBreaks::empty(),
                        false,
                    )
                    .into(),
                ),
                text: title.clone(),
            });
            header.push(blank());
        }
        for line in &body.header {
            header.push(match line {
                Line::Blank => blank(),
                Line::Pieces(pieces) => Block {
                    widget: inset(
                        Text::rich(spans(pieces))
                            .wrap(TextWrap::Word)
                            .line_breaks(LineBreaks::empty())
                            .into(),
                    ),
                    text: pieces.iter().map(|piece| piece.text.as_str()).collect(),
                },
                Line::Command(command) => {
                    let fallback;
                    let code = match &self.highlight {
                        Some((cached, code)) if cached == command => code,
                        _ => {
                            fallback = Highlighter::new(language_named("bash"), command);
                            &fallback
                        }
                    };
                    let mut lines = Column::new()
                        .main_axis_size(MainAxisSize::Min)
                        .cross_axis_alignment(CrossAxisAlignment::Stretch);
                    for index in 0..code.line_count() {
                        let mut row = Vec::new();
                        if index == 0 {
                            row.push(Span::new(s.shell_prompt));
                        }
                        row.extend(
                            syntax
                                .spans(code.line(index), code.tokens(index))
                                .into_iter()
                                .map(|span| Span::styled(span.text, span.style)),
                        );
                        lines = lines.child(Text::rich(row).wrap(TextWrap::Word));
                    }
                    Block {
                        widget: inset(lines.into()),
                        text: format!("{}{command}", s.shell_prompt),
                    }
                }
            });
        }
        let cancel = cx.send(Msg::Cancel);
        let fullscreen = cx.send(Msg::Fullscreen);
        // The waiting view of a user verification has no list: Esc and the cancel key only.
        if flat {
            let mut pane = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch);
            for block in header {
                pane = pane.child(block.widget);
            }
            let mut oneshot: Vec<(String, Handler<()>)> = Vec::new();
            oneshot.extend(bindings(&keys, LIST_CANCEL, &cancel));
            for option in body.options.iter().filter_map(|option| option.key) {
                oneshot.push((KeyCombo::char(option).to_string(), cancel.clone()));
            }
            oneshot.extend(bindings(&keys, APPROVAL_OPEN_FULLSCREEN, &fullscreen));
            return KeyBindings::new(
                first_of_each(oneshot),
                Dialog::bare(BoxWidget::new().style(Style::new()).child(pane)),
            )
            .include_repeats(false)
            .into();
        }
        // `selection_style`: where the terminal told nothing of its background the cursor row is
        // the terminal's own bold reverse, else the accent.
        let known = TerminalBrightness::background_of(cx).is_some();
        let styles = OptionStyles {
            cursor: if known {
                tokens.accent().attrs(Attrs::BOLD)
            } else {
                Style::new().attrs(Attrs::BOLD | Attrs::REVERSE)
            },
            label: Style::new(),
            description: Style::new(),
        };
        // A tap moves the cursor, a tap on the cursor's row answers (ADR-011).
        let rows = self.options.on_accept(cx.map(Msg::Answer));
        let options = rows.view_rich(Rc::new(approval_rows(&body, s, &tokens)), styles, 0);
        let option_texts = body
            .options
            .iter()
            .enumerate()
            .map(|(index, option)| match &option.key_label {
                Some(key) => format!(
                    "{}. {}{}{key}{}",
                    index + 1,
                    option.label,
                    s.key_open_paren,
                    s.key_close_paren
                ),
                None => format!("{}. {}", index + 1, option.label),
            })
            .collect();
        // The gap rows are the pane's, they yield to the header (`clip.rs`).
        header.truncate(header.len().saturating_sub(present::GAP));
        let pane = Pane {
            header,
            gap: present::GAP,
            options,
            option_texts,
            hint: inset(Text::rich(spans(&body.hint)).into()),
            hint_text: body.hint.iter().map(|piece| piece.text.as_str()).collect(),
            dim: tokens.dim(),
            strings: s,
            view_all: crate::keymap::label(&keys, APPROVAL_OPEN_FULLSCREEN),
        };
        let mut oneshot: Vec<(String, Handler<()>)> = Vec::new();
        // The list's cancel key (Esc by default: the user's, when the keymap sets one).
        oneshot.extend(bindings(&keys, LIST_CANCEL, &cancel));
        oneshot.extend(bindings(&keys, APPROVAL_OPEN_FULLSCREEN, &fullscreen));
        let enter = cx.send(Msg::Enter);
        for name in fixed_names(fixed::ENTER) {
            oneshot.push((name, enter.clone()));
        }
        if body.open_thread
            && let Some(open) = s.key_open.chars().next()
        {
            oneshot.push((KeyCombo::char(open).to_string(), cx.send(Msg::OpenThread)));
        }
        for (index, option) in body.options.iter().enumerate() {
            let answer = cx.send(Msg::Answer(index));
            if let Some(key) = option.key {
                oneshot.push((KeyCombo::char(key).to_string(), answer.clone()));
            }
            if let Some(digit) = char::from_digit(u32::try_from(index + 1).unwrap_or(0), 10) {
                oneshot.push((KeyCombo::char(digit).to_string(), answer));
            }
        }
        let mut nav: Vec<(String, Handler<()>)> = Vec::new();
        for (id, msg) in [
            (fixed::CONFIRM_PREVIOUS, Msg::Move(-1)),
            (fixed::CONFIRM_NEXT, Msg::Move(1)),
        ] {
            let h = cx.send(msg);
            for name in fixed_names(id) {
                nav.push((name, h.clone()));
            }
        }
        let inner = KeyBindings::new(
            first_of_each(oneshot),
            Dialog::bare(BoxWidget::new().style(Style::new()).child(pane.view())),
        )
        .include_repeats(false);
        KeyBindings::new(first_of_each(nav), inner).into()
    }
}

/// The approval's rows: the number, then the label with its shortcut after
/// it (`Yes, proceed (y)`, the key in bold).
fn approval_rows(body: &Body, s: &strings::Strings, tokens: &theme::Tokens) -> Vec<RichRow> {
    body.options
        .iter()
        .enumerate()
        .map(|(index, option)| {
            let mut label = vec![Span::new(option.label.clone())];
            if let Some(key) = &option.key_label {
                label.extend([
                    Span::new(s.key_open_paren),
                    Span::styled(key.clone(), tokens.bold()),
                    Span::new(s.key_close_paren),
                ]);
            }
            RichRow {
                prefix: format!("{}. ", index + 1),
                label,
                description: option.description.clone(),
            }
        })
        .collect()
}

fn inset(child: impl Into<AnyWidget>) -> AnyWidget {
    Padding::new(EdgeInsets::symmetric(2, 0), child).into()
}
