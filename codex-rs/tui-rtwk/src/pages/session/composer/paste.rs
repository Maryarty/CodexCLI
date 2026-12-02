//! Paste: what a terminal without bracketed paste does to the composer, and the clipboard's
//! picture (mod.rs: `burst`, `clipboard`).
//!
//! A paste there is a stream of keys under 8 ms apart. [`PasteBurst`] is the controller over
//! core's `kit::paste_burst` machine (the decisions: hold a first char, buffer a burst, let input
//! flow as typing); [`BurstKeys`] is the `EditingKeys` layer that feeds it the keys before the
//! field sees them and owns the 9 ms `Timer` that settles what nothing followed. The machine
//! never touches the text: this file applies its verdicts to the `TextEditingController`, and
//! what a paste *is* to the draft (sanitised, quoted, a placeholder when large) is the
//! [`BurstHost`]'s, the draft's.
//!
//! [`ClipboardImage`] is Ctrl+V's controller: the 250 ms repeat window and the read the host was
//! asked for. Its answer is taken by `effects::ComposerEffects`.

use std::rc::Rc;
use std::time::Duration;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::Rebuild;
use rtwk::State;
use rtwk::StatefulWidget;
use rtwk::StatelessWidget;
use rtwk::binding::AppBinding;
use rtwk::binding::Timer;
use rtwk::editing::EditingKeys;
use rtwk::editing::TextEditingController;
use rtwk::focus::KeyPress;
use rtwk::foundation::Listenable;
use rtwk::foundation::Listening;
use rtwk::foundation::ValueNotifier;
use rtwk::impl_widget;

use codex_tui_core::ids::ClipboardRead;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::keymap::fixed;
use codex_tui_core::kit::paste_burst::CharDecision;
use codex_tui_core::kit::paste_burst::FlushResult;
use codex_tui_core::kit::paste_burst::Moment;
use codex_tui_core::kit::paste_burst::{self};

use crate::keymap::pressed_fixed;
use crate::keymap::types_plain_text;
use crate::keymap::unmodified;

// ------------------------------------------------------------------- the controller --

/// The burst detector of one composer (a `ValueNotifier` over core's machine: it tells when the
/// machine moved, so the timer layer can arm itself). Clones share it.
#[derive(Clone)]
pub struct PasteBurst {
    machine: Rc<ValueNotifier<paste_burst::PasteBurst>>,
}

impl PartialEq for PasteBurst {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.machine, &other.machine)
    }
}

impl Default for PasteBurst {
    fn default() -> Self {
        Self::new(paste_burst::PasteBurst::default())
    }
}

impl PasteBurst {
    /// A detector over `machine` (a test runs the slow Windows timing with
    /// `PasteBurst::with_active_idle_timeout`).
    pub fn new(machine: paste_burst::PasteBurst) -> PasteBurst {
        PasteBurst {
            machine: Rc::new(ValueNotifier::new(machine)),
        }
    }

    /// Typing is in a burst: buffering, a buffer not empty, or a first char held back (the page's
    /// `?` and `←` wait, `is_in_paste_burst`).
    pub fn in_burst(&self) -> bool {
        self.machine.with(paste_burst::PasteBurst::is_active)
    }

    /// Characters are arriving as one paste at `now`: a burst holds something, its window is
    /// open or a plain char came within the key interval (`direct_insert_newline_should_insert`).
    pub fn pasting(&self, now: Moment) -> bool {
        self.machine
            .with(|machine| machine.direct_insert_newline_should_insert(now))
    }

    /// What a flush would give now, read and not flushed (a copy of the machine is asked): what a
    /// launch that failed prints after the terminal is restored (`recovery_snapshot`).
    pub fn held(&self) -> paste_burst::FlushResult {
        self.machine.with(|machine| machine.clone().flush_pending())
    }

    /// Tells when the machine was moved by a key or a flush.
    pub fn listenable(&self) -> Rc<dyn Listenable> {
        self.machine.clone()
    }

    /// What the burst holds, for the draft to take now (before Ctrl+C clears, before vim is
    /// toggled, before Esc leaves shell mode): the buffer and a held first char.
    pub fn flush_before_modified_input(&self) -> Option<String> {
        self.step(paste_burst::PasteBurst::flush_before_modified_input)
    }

    /// What the burst holds goes into the draft now, through the host: before a key that reads or
    /// saves the draft (Ctrl+R saves it for the search to give back, `history.open()`), where
    /// the burst's own layer is not the nearest. True when something went in.
    pub fn flush(&self, host: &dyn BurstHost, text: &TextEditingController) -> bool {
        match self.flush_before_modified_input() {
            Some(pasted) => {
                host.paste(text, &pasted);
                true
            }
            None => false,
        }
    }

    /// A first `!` the burst holds back (it opens shell mode once it settles), taken out of it:
    /// the read of a clipboard picture takes it, the picture goes first.
    pub fn take_held_bang(&self) -> Option<String> {
        matches!(self.held(), paste_burst::FlushResult::Typed('!'))
            .then(|| self.flush_before_modified_input())
            .flatten()
    }

    /// After a real paste event: the window and the buffer are spent.
    pub fn clear_after_explicit_paste(&self) {
        self.step(paste_burst::PasteBurst::clear_after_explicit_paste);
    }

    /// Keeps the paste burst window open from `now` (after an arrived clipboard image inserts a
    /// held prefix, so an immediate Enter stays a newline instead of submitting).
    pub fn extend_window(&self, now: Moment) {
        self.step(|m| m.extend_window(now));
    }

    /// Runs `f` on the machine, then tells the listeners.
    fn step<R>(&self, f: impl FnOnce(&mut paste_burst::PasteBurst) -> R) -> R {
        let mut out = None;
        self.machine.update(|machine| out = Some(f(machine)));
        match out {
            Some(out) => out,
            None => unreachable!("`ValueNotifier::update` runs its closure"),
        }
    }
}

/// What the burst asks of the draft it types into. The draft implements it (`DraftController`);
/// a test brings its own.
pub trait BurstHost {
    /// A paste as the draft takes it: `on_paste` of the field (sanitised, blockquoted, a
    /// placeholder when large, an image path attached).
    fn paste(&self, text: &TextEditingController, pasted: &str);

    /// A character the burst held back and no more came after: it is typing after all.
    fn typed(&self, text: &TextEditingController, typed: &str) {
        text.insert(typed);
    }

    /// Enter belongs to a slash command or a shell line, never to a burst's newline: slash
    /// commands are on and the first line begins with `/` outside shell mode.
    fn slash_context(&self, text: &TextEditingController) -> bool;

    /// Keys type text (false in vim Normal mode, where fast keys are commands).
    fn typing(&self) -> bool {
        true
    }

    /// Enter queues the draft (the session has not started): it takes what the burst holds with
    /// it and is no newline of the paste (`handle_submission(should_queue)`).
    fn queues(&self) -> bool {
        false
    }

    /// Whether a non-ASCII character is eligible skill-completion punctuation that must be held
    /// briefly to classify typing vs paste burst before replacing the completion's trailing space.
    fn holds_skill_punctuation(&self, _ch: char) -> bool {
        false
    }
}

// -------------------------------------------------------------------- what a key does --

/// Settles what is due: a burst nothing followed goes in as one paste, a held char as typing.
fn flush_due(
    burst: &PasteBurst,
    host: &dyn BurstHost,
    text: &TextEditingController,
    now: Moment,
) -> bool {
    match burst.step(|m| m.flush_if_due(now)) {
        FlushResult::Paste(pasted) => {
            host.paste(text, &pasted);
            true
        }
        FlushResult::Typed(ch) => {
            host.typed(text, ch.encode_utf8(&mut [0; 4]));
            true
        }
        FlushResult::None => false,
    }
}

/// The burst takes what it holds into the draft before a key that is not its own.
fn flush_into(burst: &PasteBurst, host: &dyn BurstHost, text: &TextEditingController) {
    if let Some(pasted) = burst.flush_before_modified_input() {
        host.paste(text, &pasted);
    }
}

/// The `EditingKeys` handler of [`BurstKeys`]: true when the burst took the key (buffered it, or
/// made it a newline of the paste), false when the field is to handle it, with the burst settled.
fn take(
    burst: &PasteBurst,
    host: &dyn BurstHost,
    text: &TextEditingController,
    key: &KeyPress,
    now: Moment,
) -> bool {
    if !host.typing() {
        return false;
    }
    flush_due(burst, host, text, now);
    if pressed_fixed(fixed::ENTER, key) {
        // a modified Enter (a line break of the field's own) is not the burst's
        if !unmodified(key) {
            return false;
        }
        // a queueing Enter sends the held keys with the draft
        if host.queues() {
            flush_into(burst, host, text);
            return false;
        }
        // Enter inside a burst is a newline of the paste, never a submit
        if burst.step(|m| m.append_control_char_if_active('\n', now)) {
            return true;
        }
        // after it, a slash command's Enter is its own
        if host.slash_context(text) {
            return false;
        }
        let window = burst.step(|m| {
            let inside = m.newline_should_insert_instead_of_submit(now);
            if inside {
                m.extend_window(now);
            }
            inside
        });
        if window {
            text.insert("\n");
        }
        return window;
    }
    match key.ch {
        Some(ch) if types_plain_text(key) => take_char(burst, host, text, ch, now),
        // a shortcut or any other key (Super+space is no text): what the burst holds goes in
        // first, its window is over
        _ => {
            flush_into(burst, host, text);
            burst.step(paste_burst::PasteBurst::clear_window_after_non_char);
            false
        }
    }
}

/// A typed character: buffered into the burst, held back for it, or left to the field.
fn take_char(
    burst: &PasteBurst,
    host: &dyn BurstHost,
    text: &TextEditingController,
    ch: char,
    now: Moment,
) -> bool {
    // an IME's input is not held (it would feel lost) but still tells a burst; eligible
    // skill-completion punctuation (`。`, `，`, ...) is held until classified as typing vs paste
    let decision = if ch.is_ascii() || host.holds_skill_punctuation(ch) {
        Some(burst.step(|m| m.on_plain_char(ch, now)))
    } else if burst.step(|m| m.try_append_char_if_active(ch, now)) {
        return true;
    } else {
        flush_into(burst, host, text);
        burst.step(|m| m.on_plain_char_no_hold(now))
    };
    match decision {
        Some(CharDecision::BufferAppend | CharDecision::BeginBufferFromPending) => {
            burst.step(|m| m.append_char_to_buffer(ch, now));
            true
        }
        Some(CharDecision::RetainFirstChar) => true,
        Some(CharDecision::BeginBuffer { retro_chars }) => {
            // what was typed in the burst's first keys is taken back out of the field
            let caret = text.selection().extent_offset;
            let before = text.text();
            let before = &before[..caret.min(before.len())];
            let grab = burst.step(|m| m.decide_begin_buffer(now, before, usize::from(retro_chars)));
            match grab {
                Some(grab) => {
                    if !grab.grabbed.is_empty() {
                        text.replace(grab.start_byte, caret, "");
                    }
                    burst.step(|m| m.append_char_to_buffer(ch, now));
                    true
                }
                // typing after all
                None => false,
            }
        }
        None => {
            flush_into(burst, host, text);
            false
        }
    }
}

/// A Tab inside a burst, or right behind a char the field took at once, is a literal tab of the
/// paste (`handle_paste_tab`): asked before the popups, which would complete a command with it.
fn paste_tab(
    burst: &PasteBurst,
    host: &dyn BurstHost,
    text: &TextEditingController,
    key: &KeyPress,
    now: Moment,
) -> bool {
    let tab = unmodified(key) && pressed_fixed(fixed::TAB, key);
    if !tab || !host.typing() {
        return false;
    }
    flush_due(burst, host, text, now);
    if burst.step(|m| m.append_control_char_if_active('\t', now)) {
        return true;
    }
    // a short non-ASCII prefix is inserted at once, with no held first character
    if burst.step(|m| m.direct_insert_newline_should_insert(now)) {
        burst.step(|m| m.begin_with_retro_grabbed(String::new(), now));
        return burst.step(|m| m.append_control_char_if_active('\t', now));
    }
    false
}

// ---------------------------------------------------------------------------- the layer --

/// The Tab of a paste (`paste_tab`), the burst's one key that comes before the popups'; the rest of
/// the burst's keys are [`BurstKeys`]'s, after them.
#[derive(Clone)]
pub struct PasteTab {
    pub text: TextEditingController,
    pub burst: PasteBurst,
    pub host: Rc<dyn BurstHost>,
    pub child: AnyWidget,
}

impl PartialEq for PasteTab {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.burst == other.burst
            && Rc::ptr_eq(&self.host, &other.host)
            && self.child == other.child
    }
}

impl_widget!(stateless eq PasteTab);

impl StatelessWidget for PasteTab {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (burst, host) = (self.burst.clone(), self.host.clone());
        let binding = AppBinding::maybe_of(cx);
        EditingKeys::new(
            move |text, key, _| {
                let now = binding.as_ref().map_or(Duration::ZERO, |b| b.clock().now());
                paste_tab(&burst, &*host, text, key, now)
            },
            self.child.clone(),
        )
        .controller(self.text.clone())
        .into()
    }
}

/// The layer that feeds the keys under the field to a [`PasteBurst`] (`EditingKeys`), and settles
/// what is due on a 9 ms `Timer` it arms while the burst holds something. Mounted by a variant
/// that has bursts (`Layers::burst`); the setting `disable_paste_burst` is not wired to it yet.
#[derive(Clone)]
pub struct BurstKeys {
    /// The field's controller.
    pub text: TextEditingController,
    pub burst: PasteBurst,
    pub host: Rc<dyn BurstHost>,
    pub child: AnyWidget,
}

impl PartialEq for BurstKeys {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.burst == other.burst
            && Rc::ptr_eq(&self.host, &other.host)
            && self.child == other.child
    }
}

impl_widget!(stateful eq BurstKeys);

/// What wakes the state: the machine moved, or the timer is due.
#[derive(Clone)]
pub enum Beat {
    Moved,
    Due,
}

/// The timer and the subscription of a [`BurstKeys`].
#[derive(Default)]
pub struct BurstState {
    timer: Option<Timer>,
    listening: Option<Listening>,
}

impl StatefulWidget for BurstKeys {
    type State = BurstState;
    fn create_state(&self) -> BurstState {
        BurstState::default()
    }
}

impl BurstState {
    /// One timer while the burst holds something, due after the keys' interval.
    fn arm(&mut self, w: &BurstKeys, cx: &mut Cx<'_, Self>) {
        if !w.burst.in_burst() || self.timer.as_ref().is_some_and(Timer::is_active) {
            return;
        }
        if let Some(binding) = AppBinding::maybe_of(cx) {
            let due = cx.map(|()| Beat::Due);
            self.timer =
                Some(binding.start_timer(paste_burst::PasteBurst::recommended_flush_delay(), due));
        }
    }
}

impl State for BurstState {
    type Widget = BurstKeys;
    type Msg = Beat;

    fn init_state(&mut self, w: &BurstKeys, cx: &mut Cx<'_, Self>) {
        self.listening = Some(Listening::new(cx, w.burst.listenable(), Beat::Moved));
    }

    fn did_update_widget(&mut self, _old: &BurstKeys, w: &BurstKeys, _cx: &mut Cx<'_, Self>) {
        if let Some(listening) = &mut self.listening {
            listening.set(&w.burst.listenable());
        }
    }

    fn dispose(&mut self) {
        if let Some(listening) = &self.listening {
            listening.cancel();
        }
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
    }

    fn update(&mut self, msg: Beat, w: &BurstKeys, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Beat::Moved => {
                if let Some(listening) = &self.listening {
                    listening.handled();
                }
            }
            Beat::Due => {
                self.timer = None;
                if let Some(binding) = AppBinding::maybe_of(cx) {
                    flush_due(&w.burst, &*w.host, &w.text, binding.clock().now());
                }
            }
        }
        // nothing due yet and still in a burst (the slow Windows idle): the timer again, or the
        // paste stays unseen until the next key
        self.arm(w, cx);
        Rebuild::No
    }

    fn build(&self, w: &BurstKeys, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (burst, host) = (w.burst.clone(), w.host.clone());
        let binding = AppBinding::maybe_of(cx);
        EditingKeys::new(
            move |text, key, _| {
                let now = binding.as_ref().map_or(Duration::ZERO, |b| b.clock().now());
                take(&burst, &*host, text, key, now)
            },
            w.child.clone(),
        )
        .controller(w.text.clone())
        .into()
    }
}

// ---------------------------------------------------------------------- the clipboard --

/// How long a second Ctrl+V is the first one's key repeat.
pub const REPEAT_WINDOW: Duration = Duration::from_millis(250);

#[derive(Default)]
struct ClipboardMeta {
    asked_at: Option<Moment>,
    asked: u64,
    /// The typing that waits for the read: a `!` held back when it began belongs after the picture.
    prefix: Option<String>,
}

/// Ctrl+V's picture: the read the host was asked for and the repeat window. Clones share it.
#[derive(Clone)]
pub struct ClipboardImage {
    pending: Rc<ValueNotifier<Option<ClipboardRead>>>,
    meta: Rc<ValueNotifier<ClipboardMeta>>,
}

impl PartialEq for ClipboardImage {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.pending, &other.pending)
    }
}

impl Default for ClipboardImage {
    fn default() -> Self {
        ClipboardImage {
            pending: Rc::new(ValueNotifier::new(None)),
            meta: Rc::new(ValueNotifier::new(ClipboardMeta::default())),
        }
    }
}

impl ClipboardImage {
    /// Ctrl+V at `now`: the read to ask the host for (`popovers::Intent::PasteImage`), none for a
    /// key repeat of the last. A new read supersedes the one pending: the older answer is no one's.
    pub fn ask(&self, thread: &ThreadId, now: Moment) -> Option<ClipboardRead> {
        let mut read = None;
        self.meta.update(|meta| {
            if meta
                .asked_at
                .is_some_and(|at| now.saturating_sub(at) < REPEAT_WINDOW)
            {
                return;
            }
            meta.asked_at = Some(now);
            meta.asked += 1;
            read = Some(ClipboardRead {
                thread: thread.clone(),
                number: meta.asked,
            });
        });
        if let Some(read) = &read {
            self.pending.set_value(Some(read.clone()));
        }
        read
    }

    /// The read waiting for its answer.
    pub fn pending(&self) -> Option<ClipboardRead> {
        self.pending.value()
    }

    /// The typing that waits for the read, `text`: it is typed after the picture.
    pub fn hold(&self, text: String) {
        self.meta.update(|meta| meta.prefix = Some(text));
    }

    /// The first `!` typed after the read began also belongs after the picture.
    pub fn hold_bang(&self) -> bool {
        if self.pending().is_none() {
            return false;
        }
        let mut held = false;
        self.meta.update(|meta| {
            if meta.prefix.is_none() {
                meta.prefix = Some("!".to_owned());
                held = true;
            }
        });
        held
    }

    /// Enter while a held prefix is waiting is a newline of that prefix.
    pub fn hold_newline(&self) -> bool {
        let mut held = false;
        self.meta.update(|meta| {
            if let Some(text) = meta.prefix.as_mut() {
                text.push('\n');
                held = true;
            }
        });
        held
    }

    /// The typing that waited for the read, once.
    pub fn take_prefix(&self) -> Option<String> {
        let mut prefix = None;
        self.meta.update(|meta| prefix = meta.prefix.take());
        prefix
    }

    /// The read is over, answered or retired (the draft was cleared, its typing with it): the one
    /// to tell the model about (`popovers::Intent::ClipboardReadFinished`).
    pub fn finish(&self) -> Option<ClipboardRead> {
        self.meta.update(|meta| {
            meta.prefix = None;
        });
        let read = self.pending.value();
        if read.is_some() {
            self.pending.set_value(None);
        }
        read
    }

    /// Tells when a read starts or ends.
    pub fn listenable(&self) -> Rc<dyn Listenable> {
        self.pending.clone()
    }
}
