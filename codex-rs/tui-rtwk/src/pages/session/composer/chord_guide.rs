//! The guide of a held chord (oracle `bottom_pane/shortcut_hud.rs`), driven directly from rtwk's
//! `FocusManagerKeys::active_keys()` (tree §1, §5 row 3).
//!
//! `ChordReveal` listens to `FocusManager::keys_changed()` and holds only the 350 ms reveal
//! `Timer` (`CHORD_REVEAL_DELAY`) in its `State`, never writing anything in `build()`. Once
//! revealed, it builds `ChordGuide`, a pure `StatelessWidget` that reads `cx.active_keys()` from
//! the holding `Shortcuts` layer and draws the bottom-right panel (or compact full-width view when
//! fewer than 7 rows are available). Sequence expiry (1 s for editor-only prefixes, never for
//! leader prefixes) is owned by `Shortcuts::sequence_timeout`, which notifies `keys_changed()`.

use std::rc::Rc;

use rtwk::binding::{AppBinding, Timer};
use rtwk::controls::KeyHintsBar;
use rtwk::focus::{Binding, FocusManager, FocusManagerKeys, FocusNode};
use rtwk::foundation::{Listenable, Listening, VoidCallback};
use rtwk::layout::{
    Align, Alignment, BorderType, BoxWidget, Column, CrossAxisAlignment, Divider, EdgeInsets,
    Expanded, MainAxisSize, Padding, Row, SizedBox,
};
use rtwk::style::{Glyphs, Span, Style};
use rtwk::text::{Text, TextOverflow, TextWrap, segmenter_of};
use rtwk::{
    AnyWidget, Cx, LayoutBuilder, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget,
};

use crate::app::theme::Tokens;
use crate::pages::session::strings::{self, Strings};
use crate::widgets::hud::{column_count, grid, item};

use super::chords::CancelChord;

/// How long a held chord waits before its guide shows (`CHORD_REVEAL_DELAY`).
const CHORD_REVEAL_DELAY: std::time::Duration = std::time::Duration::from_millis(350);

/// How much the block tints the page's background (`SHORTCUT_HUD_TINT`).
const TINT: f64 = 0.052;
/// The narrowest the block is (`MIN_COLUMN_WIDTH`).
const MIN_WIDTH: i32 = 32;
/// The cells the block keeps from the right edge, and the rows from the bottom.
const MARGIN_RIGHT: i32 = 2;
const MARGIN_BOTTOM: i32 = 1;
/// A window shorter than this is covered whole by a compact block (`viewport.height < 7`).
const COMPACT_BELOW_ROWS: i32 = 7;
/// The cells of the left and right inset of the block's rows.
const INSET: i32 = 2;

/// Mounts the chord guide over the page once a held `Shortcuts` sequence has been held for
/// `CHORD_REVEAL_DELAY` (350 ms).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChordReveal;

impl_widget!(stateful eq ChordReveal);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealMsg {
    KeysChanged,
    RevealDue,
}

/// Adapts `FocusManager::keys_changed()` to `Rc<dyn Listenable>` for [`Listening`].
struct KeysChanged(FocusManager);

impl Listenable for KeysChanged {
    fn add_listener(&self, listener: VoidCallback) {
        self.0.keys_changed().add_listener(listener);
    }

    fn remove_listener(&self, listener: &VoidCallback) {
        self.0.keys_changed().remove_listener(listener);
    }
}

#[derive(Default)]
pub struct ChordRevealState {
    timer: Option<Timer>,
    /// The prefix label currently held (`None` when no chord sequence is held).
    held_prefix: Option<String>,
    /// True once `CHORD_REVEAL_DELAY` has elapsed for `held_prefix`.
    revealed: bool,
    listening: Option<Listening>,
}

impl ChordRevealState {
    fn cancel_timer(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
    }

    fn unlisten(&mut self) {
        if let Some(listening) = self.listening.take() {
            listening.cancel();
        }
    }
}

impl StatefulWidget for ChordReveal {
    type State = ChordRevealState;

    fn create_state(&self) -> ChordRevealState {
        ChordRevealState::default()
    }
}

impl State for ChordRevealState {
    type Widget = ChordReveal;
    type Msg = RevealMsg;

    fn init_state(&mut self, _: &ChordReveal, cx: &mut Cx<'_, Self>) {
        let manager = cx.focus_manager();
        self.listening = Some(Listening::new(
            cx,
            Rc::new(KeysChanged(manager)),
            RevealMsg::KeysChanged,
        ));
    }

    fn dispose(&mut self) {
        self.unlisten();
        self.cancel_timer();
    }

    fn update(&mut self, msg: RevealMsg, _: &ChordReveal, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            RevealMsg::KeysChanged => {
                if let Some(listening) = &self.listening {
                    listening.handled();
                }
                let current = held_prefix(cx);
                if current == self.held_prefix {
                    // Completions may have changed while already revealed (e.g. a gate toggled).
                    return if self.revealed {
                        Rebuild::Yes
                    } else {
                        Rebuild::No
                    };
                }
                let was_revealed = self.revealed;
                self.cancel_timer();
                self.held_prefix = current;
                self.revealed = false;
                if self.held_prefix.is_some()
                    && let Some(binding) = AppBinding::maybe_of(cx)
                {
                    let due = cx.map(|()| RevealMsg::RevealDue);
                    self.timer = Some(binding.start_timer(CHORD_REVEAL_DELAY, due));
                }
                if was_revealed {
                    Rebuild::Yes
                } else {
                    Rebuild::No
                }
            }
            RevealMsg::RevealDue => {
                self.timer = None;
                let current = held_prefix(cx);
                if current.is_some() && current == self.held_prefix {
                    self.revealed = true;
                    Rebuild::Yes
                } else {
                    self.held_prefix = current;
                    self.revealed = false;
                    Rebuild::No
                }
            }
        }
    }

    fn build(&self, _: &ChordReveal, _: &mut Cx<'_, Self>) -> AnyWidget {
        if self.revealed {
            ChordGuide.into()
        } else {
            SizedBox::shrink().into()
        }
    }
}

/// Pure `StatelessWidget` reading `FocusManagerKeys::active_keys()` from the currently holding
/// `Shortcuts` layer (tree §1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChordGuide;

impl_widget!(stateless eq ChordGuide);

impl StatelessWidget for ChordGuide {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let Some((title, rows)) = active_guide_rows(cx) else {
            return SizedBox::shrink().into();
        };
        let words = strings::of(cx);
        let tokens = Tokens::of(cx);
        let surface = tokens.tint(cx, TINT, TINT);
        let guide = Guide {
            title,
            rows: rows
                .into_iter()
                .map(|(keys, label)| (keys.join(words.hud_key_separator), label))
                .collect(),
            words,
            tokens,
            surface,
        };
        LayoutBuilder::new(move |cx, constraints| {
            if constraints.max_height < COMPACT_BELOW_ROWS {
                guide.compact(cx, constraints.max_width)
            } else {
                guide.block(constraints.max_width)
            }
        })
        .into()
    }
}

/// Returns the prefix label currently held by a `Shortcuts` layer, or `None` when nothing is held.
fn held_prefix<S>(cx: &Cx<'_, S>) -> Option<String> {
    if !is_holding(cx) {
        return None;
    }
    cx.active_keys().into_iter().find_map(|active| {
        let Binding::Intent(intent) = &active.binding else {
            return None;
        };
        // a prefix names itself in its cancel binding (empty: a workspace prefix, no guide)
        let cancel = intent.downcast_ref::<CancelChord>()?;
        (!cancel.prefix_label.is_empty()).then(|| cancel.prefix_label.clone())
    })
}

fn is_holding<S>(cx: &Cx<'_, S>) -> bool {
    cx.focus_manager()
        .key_path()
        .first()
        .is_some_and(FocusNode::holds_keys)
}

type GuideRow = (Vec<String>, String);

/// Reads the holding `Shortcuts` layer's completions from `FocusManagerKeys::active_keys()`,
/// grouping multiple keys bound to the same action label in layer order.
fn active_guide_rows<S>(cx: &Cx<'_, S>) -> Option<(String, Vec<GuideRow>)> {
    if !is_holding(cx) {
        return None;
    }
    let mut title: Option<String> = None;
    let mut rows: Vec<(Vec<String>, String)> = Vec::new();
    for active in cx.active_keys() {
        let Binding::Intent(intent) = &active.binding else {
            continue;
        };
        if let Some(cancel) = intent.downcast_ref::<CancelChord>() {
            if !cancel.prefix_label.is_empty() {
                title.get_or_insert_with(|| cancel.prefix_label.clone());
            }
            continue;
        }
        // a chord: its keys after the prefix, and its action's name as the hint
        let Some(hint) = &active.hint else {
            continue;
        };
        let key = active.label(Some(&|combo| KeyHintsBar::signs(combo, &Glyphs::UNICODE)));
        let label = hint.to_string();
        match rows.iter_mut().find(|(_, existing)| *existing == label) {
            Some((keys, _)) => {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
            None => rows.push((vec![key], label)),
        }
    }
    (!rows.is_empty()).then(|| (title.unwrap_or_default(), rows))
}

/// What the block says: the prefix the user pressed and, for each action, its keys and its name.
#[derive(Clone)]
struct Guide {
    title: String,
    rows: Vec<(String, String)>,
    words: &'static Strings,
    tokens: Tokens,
    surface: Style,
}

impl Guide {
    fn items(&self) -> Vec<AnyWidget> {
        let (accent, dim) = (self.tokens.accent(), self.tokens.dim());
        self.rows
            .iter()
            .map(|(keys, label)| {
                item(
                    keys.clone(),
                    label.clone(),
                    self.words.hud_separator,
                    &accent,
                    &dim,
                )
            })
            .collect()
    }

    fn cancel(&self) -> AnyWidget {
        Text::line(self.words.chord_cancel)
            .style(self.tokens.dim())
            .into()
    }

    /// The block at the bottom right (`render_overlay`): a title row ruled to the edge, a blank
    /// row, the entries, a blank row and the key that cancels, in a surface a little off the
    /// page's.
    fn block(&self, window: i32) -> AnyWidget {
        let width = window
            .saturating_add(1)
            .div_euclid(2)
            .max(MIN_WIDTH)
            .min((window - MARGIN_RIGHT).max(0));
        let (dim, bold) = (self.tokens.dim(), self.tokens.bold());
        let lead = Text::rich(vec![
            Span::styled(self.words.chord_rule_lead, dim.clone()),
            Span::styled(self.title.clone(), bold),
            Span::new(self.words.chord_rule_gap),
        ])
        .wrap(TextWrap::None)
        .overflow(TextOverflow::Clip);
        let title = Row::new().child(lead).child(Expanded::new(
            1,
            Divider::new()
                .kind(BorderType::Single)
                .style(dim)
                .merge(false),
        ));
        let entries = self.items();
        let columns = column_count(width - 2 * INSET, entries.len());
        let rows = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .overflow_intended(true)
            .child(Text::new(String::new()))
            .child(grid(&entries, columns))
            .child(Text::new(String::new()))
            .child(self.cancel());
        let panel = BoxWidget::new().style(self.surface.clone()).child(
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .overflow_intended(true)
                .child(title)
                .child(Padding::new(EdgeInsets::only(INSET, 0, INSET, 0), rows)),
        );
        Align::new(
            Alignment::BOTTOM_RIGHT,
            Padding::new(
                EdgeInsets::only(0, 0, MARGIN_RIGHT, MARGIN_BOTTOM),
                SizedBox::new(Some(width), None, Some(panel.into())),
            ),
        )
        .into()
    }

    /// A window under seven rows is covered whole: the title with the cancel key beside it when
    /// they fit, the entries below, the key on its own row when it did not fit.
    fn compact(&self, cx: &mut Cx<'_, impl Sized>, window: i32) -> AnyWidget {
        let segmenter = segmenter_of(cx);
        let width = |text: &str| i32::try_from(segmenter.width(text)).unwrap_or(i32::MAX);
        let (dim, bold) = (self.tokens.dim(), self.tokens.bold());
        let gap = self.words.chord_command_gap;
        let beside = width(&self.title)
            .saturating_add(width(gap))
            .saturating_add(width(self.words.chord_cancel))
            <= window;
        let mut head = vec![Span::styled(self.title.clone(), bold)];
        if beside {
            head.push(Span::new(gap));
            head.push(Span::styled(self.words.chord_cancel, dim));
        }
        let entries = self.items();
        let columns = column_count(window, entries.len());
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .overflow_intended(true)
            .child(
                Text::rich(head)
                    .wrap(TextWrap::None)
                    .overflow(TextOverflow::Clip),
            )
            .child(grid(&entries, columns));
        if !beside {
            column = column.child(Text::new(String::new())).child(self.cancel());
        }
        BoxWidget::new()
            .style(self.surface.clone())
            .child(column)
            .into()
    }
}
