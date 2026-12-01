//! Seeds: the state a screen test starts from, in three kinds, each one call
//! on the builder (`Open`).
//!
//! - `entry(dir, name)`: a screen's debug-menu entry, the screen over the
//!   fixture script its directory registered (the way the debug menu and the
//!   `screen` scenario step open it). The entry exists when the slice
//!   registered it.
//! - `script(jsonl)`: the live chat, fed the script's steps as a server would
//!   (`notify`, `request`, and the directories' `screen` events), then its
//!   `key` and `resize` steps. A `seed` step is skipped (the live app is
//!   already in its session).
//! - `live()`: the live chat as the session left it, nothing fed.
//!
//! Options on any seed: `early()` stops at the first frame (a loading state
//! before the data arrives), `keymap(..)` remaps keys. After opening,
//! `Screen::feed(jsonl)` applies more script steps to the open screen
//! (history prepended, a tail absorbed, a result arriving). An `entry` screen
//! plays its fixture in a model of its own: `feed` is for the live app.

use codex_tui_core::app::{AppEv, BackendEv, Now};
use codex_tui_core::fixtures::script::{self, Step};
use codex_tui_core::screens::onboarding::session::Start;
use codex_tui_core::screens::popovers::ClipboardRead;
use codex_tui_core::screens::seed_ev;
use codex_tui_core::screens::startup::Action;
use codex_tui_rtwk::app::UiApp;
use codex_tui_rtwk::services::shell::FixedClock;

use super::Screen;
use super::env::Env;
use super::verdict::{Owner, missing};
use crate::common::{Harness, ms};

#[derive(Clone, Copy)]
pub(super) enum Seed {
    Live,
    Entry {
        dir: &'static str,
        entry: &'static str,
    },
    /// A screen directory's own row of the debug menu: its live opening, no fixture.
    Dir(&'static str),
    Script(&'static str),
    /// A standalone test-only transcript overlay over one of `tests/kit/fixtures/sheet_*.jsonl`.
    SheetFixture(&'static str),
}

/// A screen test's start: who owns the screen, the terminal size, the seed.
pub struct Open {
    pub(super) owner: Owner,
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) seed: Seed,
    pub(super) early: bool,
    pub(super) quittable: bool,
    pub(super) first_frame: bool,
    pub(super) held_start: bool,
    /// The host has not answered the startup facts: the first launch's onboarding is up
    /// (`Open::first_login`).
    first_login: bool,
    /// The app's clock stands at this Unix time (`Open::clock`).
    clock: Option<i64>,
    model_catalog: Option<serde_json::Value>,
    collaboration_catalog: Option<serde_json::Value>,
    /// The fake mints `fake-turn-{n}` for the turns the app starts (`Open::fake_turn_ids`).
    pub(super) fake_turns: bool,
    /// The chat starts inside a `/side` conversation (`Open::side`).
    pub(super) side: bool,
    pub(super) gutter: usize,
    pub(super) keymap: Option<&'static [(&'static str, &'static str)]>,
    pub(super) env: Env,
    /// The remote image URLs the chat's draft starts with (`Open::remote_images`).
    pub(super) remote_images: Vec<String>,
    /// The text the chat's draft starts with (`Open::draft`).
    pub(super) draft: Option<String>,
    /// The prompt and the image files of the command line (`Open::initial_prompt`).
    pub(super) initial: Option<(String, Vec<std::path::PathBuf>)>,
    /// The session the command line names (`Open::resume`, `Open::fork`, `--last`).
    pub(super) launch: Option<codex_tui_core::screens::onboarding::session::Start>,
    /// The initial session picker (`codex resume` / `codex fork` without id).
    pub(super) start_picker: Option<Action>,
    /// Bootstrap welcome animation settings (`animations`, `welcome`) before effective config.
    pub(super) startup_welcome: Option<(bool, bool)>,
    /// What the usage page's host answers (`Open::usage_accounts`, `usage_report`).
    pub(super) usage: super::usage::Host,
    /// The transcript alone, no composer or footer (`Open::view_only`).
    pub(super) view_only: bool,
    /// The view alone shows the compact transcript (`Open::view_compact`).
    pub(super) compact: bool,
    /// The view alone has the pager's status row under it (`Open::view_status`).
    pub(super) status: bool,
    /// The view alone is wrapped in the oracle's pager overlay chrome (`Open::view_overlay`).
    pub(super) overlay: bool,
}

impl Screen {
    /// Starts describing a screen test; `owner` is the slice that builds what
    /// the test opens (it names the pending when the seed does not exist yet).
    pub fn build(owner: Owner) -> Open {
        Open {
            owner,
            width: crate::common::WIDTH,
            height: crate::common::HEIGHT,
            seed: Seed::Live,
            early: false,
            quittable: false,
            first_frame: false,
            held_start: false,
            first_login: false,
            clock: None,
            model_catalog: None,
            collaboration_catalog: None,
            fake_turns: false,
            side: false,
            gutter: 0,
            keymap: None,
            env: Env::default(),
            remote_images: Vec::new(),
            draft: None,
            initial: None,
            launch: None,
            start_picker: None,
            startup_welcome: None,
            usage: super::usage::Host::default(),
            view_only: false,
            compact: false,
            status: false,
            overlay: false,
        }
    }
}

impl Open {
    /// The server's answer to the model list requested at connect.
    pub fn model_catalog(mut self, catalog: serde_json::Value) -> Open {
        self.model_catalog = Some(catalog);
        self
    }

    /// The server's answer to the collaboration-mode list requested at connect.
    pub fn collaboration_catalog(mut self, catalog: serde_json::Value) -> Open {
        self.collaboration_catalog = Some(catalog);
        self
    }

    /// The command line is `codex resume <id>`: the session is read and opened once the
    /// connection is up (the backend leaves its `thread/read` unanswered), the startup draft
    /// says `Resuming session…`.
    pub fn resume(mut self, id: &str) -> Open {
        self.launch = Some(Start {
            action: Action::Resume,
            id: id.to_string(),
        });
        self
    }

    /// The command line is `codex fork <id>` (`Forking session…`).
    pub fn fork(mut self, id: &str) -> Open {
        self.launch = Some(Start {
            action: Action::Fork,
            id: id.to_string(),
        });
        self
    }

    /// The command line is `codex resume --last`.
    pub fn resume_last(mut self) -> Open {
        self.launch = Some(Start::last(Action::Resume));
        self
    }

    /// The command line is `codex fork --last`.
    pub fn fork_last(mut self) -> Open {
        self.launch = Some(Start::last(Action::Fork));
        self
    }

    /// The command line is `codex resume` (opens the resume picker as the first screen).
    pub fn resume_picker(mut self) -> Open {
        self.start_picker = Some(Action::Resume);
        self
    }

    /// The command line is `codex fork` (opens the fork picker as the first screen).
    pub fn fork_picker(mut self) -> Open {
        self.start_picker = Some(Action::Fork);
        self
    }

    /// Bootstrap welcome animation settings (`tui.animations`, `tui.effects.welcome`).
    pub fn startup_welcome(mut self, animations: bool, welcome: bool) -> Open {
        self.startup_welcome = Some((animations, welcome));
        self
    }

    /// The command line carries this prompt and these image files (`codex "prompt" -i file`):
    /// it goes out when the session starts.
    pub fn initial_prompt(mut self, text: &str, images: &[std::path::PathBuf]) -> Open {
        self.initial = Some((text.to_string(), images.to_vec()));
        self
    }

    /// The message history file holds these prompts of other sessions, oldest first.
    pub fn message_history(mut self, prompts: &[&str]) -> Open {
        self.env.message_history = prompts.iter().copied().map(String::from).collect();
        self
    }

    /// The terminal's height, its width the default one.
    pub fn height(mut self, height: u16) -> Open {
        self.height = height;
        self
    }

    /// The terminal size of the oracle test (columns, rows).
    pub fn size(mut self, width: u16, height: u16) -> Open {
        self.width = width;
        self.height = height;
        self
    }

    /// A screen directory's debug entry.
    pub fn entry(mut self, dir: &'static str, entry: &'static str) -> Open {
        self.seed = Seed::Entry { dir, entry };
        self
    }

    /// A standalone test-only transcript overlay over one of `tests/kit/fixtures/sheet_*.jsonl`.
    pub fn sheet_fixture(mut self, name: &'static str) -> Open {
        self.seed = Seed::SheetFixture(name);
        self
    }

    /// A screen directory's own row of the debug menu (no fixture entry): the page as the app
    /// opens it, on the live model, asking its host (the fake backend). The usage page asks for
    /// its account and reports; `usage_accounts` / `usage_report` say what the host answers.
    pub fn dir(mut self, dir: &'static str) -> Open {
        self.seed = Seed::Dir(dir);
        self
    }

    /// The live chat, fed a JSONL script (`include_str!` of a file under
    /// `tests/oracle/fixtures/`).
    pub fn script(mut self, jsonl: &'static str) -> Open {
        self.seed = Seed::Script(jsonl);
        self
    }

    /// The live chat, fed one of the kit's transcripts (`tests/kit/fixtures/<name>.jsonl`): a
    /// prompt, a reasoning summary and an answer of forty rows (`sheet_basic`), three prompts
    /// with a short answer each (`sheet_prompts`), a prompt scrolled out of its four rows
    /// (`sheet_reveal`), a wrapped link (`sheet_link`), a text to copy (`sheet_copy_me`), no
    /// entry at all (`sheet_empty`).
    pub fn fixture(self, name: &str) -> Open {
        self.script(match name {
            "sheet_basic" => include_str!("fixtures/sheet_basic.jsonl"),
            "sheet_reveal" => include_str!("fixtures/sheet_reveal.jsonl"),
            "sheet_link" => include_str!("fixtures/sheet_link.jsonl"),
            "sheet_empty" => include_str!("fixtures/sheet_empty.jsonl"),
            "sheet_copy_me" => include_str!("fixtures/sheet_copy_me.jsonl"),
            "sheet_prompts" => include_str!("fixtures/sheet_prompts.jsonl"),
            other => panic!("unknown kit fixture `{other}`"),
        })
    }

    /// Start the real app view with a frame loop that accepts its quit action.
    pub fn quittable(mut self) -> Open {
        self.quittable = true;
        self
    }

    /// The live chat as it starts.
    pub fn live(mut self) -> Open {
        self.seed = Seed::Live;
        self
    }

    /// Stops at the screen's first frame: the state before the data arrives
    /// (`Loading sessions…` before the list). `Screen::wait_for(..)` runs on.
    pub fn early(mut self) -> Open {
        self.early = true;
        self
    }

    /// An entry's very first frame, at zero elapsed time: the Enter that
    /// opens it runs one frame, without the 100 ms the kit lets pass after a
    /// key (an animation's frame 0, the oracle's first draw).
    pub fn first_frame(mut self) -> Open {
        self.first_frame = true;
        self
    }

    /// The turns the app starts get the ids `fake-turn-1`.. (the fake's own), not `turn-1`..,
    /// which a script's events use for turns of their own: a turn the test starts by keys is then
    /// told apart from the script's.
    pub fn fake_turn_ids(mut self) -> Open {
        self.fake_turns = true;
        self
    }

    /// The live chat before its session has started: the backend leaves the
    /// thread's start unanswered (the oracle's chat widget with no thread id).
    pub fn held_start(mut self) -> Open {
        self.held_start = true;
        self
    }

    /// The first launch of a fresh home: the host has not answered the startup facts, the
    /// onboarding owns the screen and the chat's composer is hidden and deaf until it ends
    /// (`Screen::finish_onboarding`; the oracle's `StartupDraftInitialScreen::Onboarding`).
    pub fn first_login(mut self) -> Open {
        self.first_login = true;
        self
    }

    /// The app's clock stands at this Unix time in seconds (the oracle's fixtures date their
    /// sessions against a fixed `now`).
    pub fn clock(mut self, secs: i64) -> Open {
        self.clock = Some(secs);
        self
    }

    /// The live chat inside a side conversation (`/side`, the fork answered): its footer says
    /// `to switch`, Ctrl+C and Ctrl+D over an empty composer return to the parent
    /// (`Screen::side_closed`). For `live()` and `script(..)`.
    pub fn side(mut self) -> Open {
        self.side = true;
        self
    }

    /// The user's key bindings: `(action, key)` pairs as the keymap config
    /// names them, `&[("list.move_down", "z")]`.
    pub fn keymap(mut self, bindings: &'static [(&'static str, &'static str)]) -> Open {
        self.keymap = Some(bindings);
        self
    }

    /// The chat's draft starts with `urls` as remote images above the text (the oracle's
    /// `set_remote_image_urls`): the rows `[Image #1]`.. over the prompt, the local images
    /// numbered after them. For the live chat (`live()`, `script(..)`).
    pub fn remote_images(mut self, urls: &[&str]) -> Open {
        self.remote_images = urls.iter().map(|url| (*url).to_string()).collect();
        self
    }

    /// The chat's draft starts with `text`, the caret at its end: what a script of the oracle's
    /// tests sets with `set_text_content` before the screen is looked at. For the live chat
    /// (`live()`, `script(..)`); the images and the text of a restored message are
    /// `remote_images`' and the keys'.
    pub fn draft(mut self, text: &str) -> Open {
        self.draft = Some(text.to_string());
        self
    }

    /// The transcript view alone, as the oracle's `transcript_view` tests drive it (no bottom
    /// pane: the list has every row of the terminal, at 32x6 or 20x2 as the oracle's tests
    /// size it). The live app underneath is the one `live()` and `script(..)` have: `feed`,
    /// the history pages (`replay`, `history_page`) and the effects work as for them; only the
    /// home is the transcript of the active thread (`kit::view`). For `live()` and `script(..)`.
    pub fn view_only(mut self) -> Open {
        self.view_only = true;
        self
    }

    /// The transcript view alone over the compact presentation, as the oracle's find tests over
    /// hidden content drive it (`TranscriptView` with `detailed` false: a cell shows less than it
    /// holds). `view_only` shows the detailed transcript (Ctrl+T's), where nothing is hidden.
    pub fn view_compact(mut self) -> Open {
        self.view_only = true;
        self.compact = true;
        self
    }

    /// The transcript view alone with the status row of the oracle's pager overlay under it (one
    /// row always: what it says (an older page on its way, the way back to the latest) does not
    /// move the rows), as the overlay's history tests drive it. The title and hint rows are not
    /// part of the port's view.
    pub fn view_status(mut self) -> Open {
        self.view_only = true;
        self.status = true;
        self
    }

    /// The transcript view wrapped in the oracle's pager overlay chrome (the title row, the status
    /// row, the hint rows) over the live thread, for the oracle's `TranscriptOverlay` tests.
    pub fn view_overlay(mut self) -> Open {
        self.view_only = true;
        self.overlay = true;
        self
    }

    pub fn open(self) -> Screen {
        assert!(
            !self.view_only || matches!(self.seed, Seed::Live | Seed::Script(_)),
            "view_only() is for live() and script(..): a debug entry has a screen of its own"
        );
        let gutter = self.gutter;
        let draft = self.draft.clone();
        let remote = self.remote_images.clone();
        let side = self.side;
        let mut screen = match self.seed {
            Seed::Live => Screen::from(self.live_harness()),
            Seed::Entry { dir, entry } => self.open_entry(dir, Some(entry)),
            Seed::Dir(dir) => self.open_entry(dir, None),
            Seed::Script(text) => self.open_script(text),
            Seed::SheetFixture(name) => self.open_sheet_fixture(name),
        };
        screen.gutter = gutter;
        if side {
            assert!(!screen.entry, "a side conversation is of the live chat");
            super::side::enter(&mut screen.h);
        }
        if !remote.is_empty() {
            screen.set_remote_images(remote);
        }
        if let Some(text) = draft {
            screen.set_draft(&text);
        }
        screen
    }

    /// Hands the app the user's bindings, as the host does once it has read
    /// the config (`AppEv::Keymap`): a debug entry's screen reads the keymap
    /// the live app provides above it.
    fn set_keymap(&self, h: &mut Harness) {
        let Some(bindings) = self.keymap else { return };
        h.set_keymap(bindings);
    }

    /// The app on a terminal made as the env seeds say.
    fn driven(&self, debug: bool) -> Harness {
        let initial = self.initial.clone();
        let launch = self.launch.clone();
        let start_picker = self.start_picker;
        let startup_welcome = self.startup_welcome;
        let first_login = self.first_login;
        let clock = self.clock;
        let color_mode = self.env.color_mode();
        let h = crate::common::start_driven_mode(
            debug,
            self.env.options(self.width, self.height),
            self.quittable,
            move |app| {
                let app = match color_mode {
                    Some(mode) => app.with_color_mode(mode),
                    None => app,
                };
                let app = match start_picker {
                    Some(Action::Resume) => app.with_start_resume(true),
                    Some(Action::Fork) => app.with_start_fork(true),
                    None => app,
                };
                let app = match launch {
                    Some(start) => app.with_start_session(start),
                    None => app,
                };
                let app = match startup_welcome {
                    Some((animations, welcome)) => app.with_startup_welcome(animations, welcome),
                    None => app,
                };
                let app = if first_login {
                    app.with_awaited_facts(true)
                } else {
                    app
                };
                let app = match clock {
                    Some(secs) => app.with_clock(FixedClock::at(Now::at_secs(secs))),
                    None => app,
                };
                match initial {
                    Some((text, images)) => {
                        // A text that holds a placeholder is the message's own element (the oracle's
                        // `text_elements`); else the command line appends them
                        let mut message = codex_tui_core::threads::UserMessage::text(text.clone());
                        let placeholder = |n: usize| format!("[Image #{n}]");
                        if images
                            .iter()
                            .enumerate()
                            .all(|(i, _)| text.contains(&placeholder(i + 1)))
                            && !images.is_empty()
                        {
                            for (i, path) in images.iter().enumerate() {
                                let start = text.find(&placeholder(i + 1)).expect("placeholder");
                                message.images.push(codex_tui_core::threads::LocalImage {
                                    path: path.clone(),
                                    range: start..start + placeholder(i + 1).len(),
                                });
                            }
                            app.with_initial_prompt(message)
                        } else {
                            let cli = codex_tui_rtwk::Cli {
                                prompt: Some(text),
                                images,
                                ..Default::default()
                            };
                            app.with_initial_prompt(
                                cli.initial_message(codex_tui_rtwk::l10n::Lang::En)
                                    .expect("a prompt"),
                            )
                        }
                    }
                    None => app,
                }
            },
        );
        if self.fake_turns {
            h.fake.mint_turns_as("fake-turn-");
        }
        self.usage.tell(&h.fake);
        h
    }

    fn live_harness(&self) -> Harness {
        let mut h = self.driven(false);
        if self.view_only {
            super::view::mount(&mut h, self.compact, self.status, self.overlay);
        }
        if self.held_start {
            h.fake.hold_thread_start();
        }
        if let Some(response) = &self.env.thread_start {
            answer(
                &mut h,
                "thread/start".to_string(),
                script::Answer::Result(response.clone()),
            );
        }
        if let Some(catalog) = &self.model_catalog {
            answer(
                &mut h,
                "model/list".to_string(),
                script::Answer::Result(catalog.clone()),
            );
        }
        // Supply Default and Plan masks when a test does not specify its own catalog.
        // Both inherit the thread's model and effort.
        answer(
            &mut h,
            "collaborationMode/list".to_string(),
            script::Answer::Result(self.collaboration_catalog.clone().unwrap_or_else(|| {
                serde_json::json!({"data": [
                    {"name": "Plan", "mode": "plan", "model": null, "reasoning_effort": null},
                    {"name": "Default", "mode": "default", "model": null, "reasoning_effort": null},
                ]})
            })),
        );
        h.connect();
        self.env.deliver(&mut h);
        self.set_keymap(&mut h);
        // The session is started (`ready`) when `open` returns.
        h.quiesce();
        h
    }

    fn open_entry(self, dir: &str, entry: Option<&str>) -> Screen {
        let dirs = codex_tui_rtwk::app::debug::dirs();
        let Some(d) = dirs.iter().find(|d| d.name == dir) else {
            missing(self.owner, &format!("no screen directory `{dir}`"));
        };
        if let Some(entry) = entry
            && !(d.debug_entries)().iter().any(|e| e.name == entry)
        {
            missing(
                self.owner,
                &format!("no debug entry `{dir}/{entry}`: the slice has not registered this state"),
            );
        }
        let mut h = self.driven(true);
        if self.keymap.is_some() || self.env.needs_app() {
            h.connect();
            self.env.deliver(&mut h);
            self.set_keymap(&mut h);
        }
        if self.env.inline.is_some() {
            for _ in 0..crate::common::debug_row(dir, entry) {
                h.t.press("down");
            }
            h.t.press("enter");
            h.t.pump_for(ms(800));
        } else if self.first_frame {
            for _ in 0..crate::common::debug_row(dir, entry) {
                h.press("down");
            }
            h.t.press("enter");
            h.t.pump();
        } else {
            h.open_debug_row(dir, entry);
        }
        if self.env.inline.is_some() || self.first_frame {
        } else if self.early {
            h.t.pump_for(ms(20));
        } else {
            h.advance(800);
        }
        Screen {
            entry: true,
            ..Screen::from(h)
        }
    }

    fn open_script(self, text: &str) -> Screen {
        let mut h = self.live_harness();
        feed(&mut h, text);
        Screen::from(h)
    }

    fn open_sheet_fixture(self, name: &'static str) -> Screen {
        let mut h = self.driven(false);
        if self.keymap.is_some() || self.env.needs_app() {
            h.connect();
            self.env.deliver(&mut h);
            self.set_keymap(&mut h);
        }
        super::view::mount_sheet_fixture(&mut h, name);
        h.advance(200);
        Screen {
            entry: true,
            ..Screen::from(h)
        }
    }
}

impl Screen {
    /// The remote images of the chat's draft are `urls` now (`Open::remote_images`, the oracle's
    /// `set_remote_image_urls`): UI state of the open thread, so the seed reaches it as a
    /// handler would, then the frame shows the rows.
    pub fn remote_images(&mut self, urls: &[&str]) -> &mut Screen {
        self.set_remote_images(urls.iter().map(|url| (*url).to_string()).collect());
        self
    }

    /// Sets active range highlights on the live chat's composer (the oracle's
    /// `render_ref_styled_with_highlights` highlight ranges). Each style spec accepts
    /// space-separated tokens such as `"reversed"`, `"bold"`, `"fg=Magenta"`, `"fg=Cyan"`.
    pub fn composer_highlights(
        &mut self,
        highlights: &[(std::ops::Range<usize>, &str)],
    ) -> &mut Screen {
        assert!(
            !self.entry,
            "composer highlights seed the live chat's draft: a debug entry has none"
        );
        let parsed: Vec<(std::ops::Range<usize>, rtwk::style::Style)> = highlights
            .iter()
            .map(|(range, spec)| {
                let mut style = rtwk::style::Style::new();
                for token in spec.split_whitespace() {
                    match token {
                        "reversed" => style = style.attrs(rtwk::style::Attrs::REVERSE),
                        "bold" => style = style.attrs(rtwk::style::Attrs::BOLD),
                        "fg=Magenta" => style = style.fg(rtwk::prelude::Color::MAGENTA),
                        "fg=Cyan" => style = style.fg(rtwk::prelude::Color::CYAN),
                        other => panic!("unsupported highlight style spec token `{other}`"),
                    }
                }
                (range.clone(), style)
            })
            .collect();
        self.h.t.update_app(move |app: &mut UiApp, _| {
            let ui = app.ui.thread_ui.get(app.core.session().active.as_ref());
            ui.composer.highlights.set_value(parsed);
        });
        self.h.advance(100);
        self
    }

    /// The user's bindings are the defaults again, as the oracle's tests set
    /// `app.keymap = RuntimeKeymap::defaults()` between the keys and the frame.
    pub fn default_keymap(&mut self) -> &mut Screen {
        self.h.set_keymap(&[]);
        self.h.advance(100);
        self
    }

    /// Answer the last clipboard read that actually reached the fake host.
    pub fn clipboard_image(&mut self, path: &std::path::Path) -> &mut Screen {
        let read = clipboard_reads(&self.h)
            .pop()
            .expect("a host clipboard read");
        self.answer_clipboard_read(read, Ok(path.to_path_buf()));
        self.h.advance(100);
        self
    }

    /// Press the image shortcut without settling the draft's paste detector first.
    pub fn ask_clipboard_image(&mut self, key: &str) -> ClipboardRead {
        let before = clipboard_reads(&self.h).len();
        self.press_key(key);
        self.h.t.pump_for(ms(1));
        self.h
            .wait_until("a new clipboard read reaches the host", |h| {
                clipboard_reads(h).len() > before
            });
        clipboard_reads(&self.h).remove(before)
    }

    /// Return the result of a recorded clipboard read. The caller chooses when it arrives.
    pub fn answer_clipboard_read(
        &mut self,
        read: ClipboardRead,
        result: Result<std::path::PathBuf, String>,
    ) -> &mut Screen {
        use codex_tui_core::screens::{ScreenEv, popovers};
        let epoch = self.h.fake.epoch().expect("attached");
        self.h.fake.inject(
            epoch,
            AppEv::Screen(ScreenEv::Popovers(popovers::Ev::ClipboardResult {
                read,
                result,
            })),
        );
        self.h.t.pump_for(ms(1));
        self
    }

    /// The chat's draft is `text` now, the caret at its end (`Open::draft`): UI state of the open
    /// thread, set as a handler would (what was held, attached or typed goes), then the frame
    /// shows it.
    pub fn draft(&mut self, text: &str) -> &mut Screen {
        self.set_draft(text);
        self
    }

    fn set_draft(&mut self, text: &str) {
        assert!(
            !self.entry,
            "a draft seeds the live chat's composer: a debug entry has none"
        );
        let text = text.to_string();
        self.h.t.update_app(move |app: &mut UiApp, _| {
            let ui = app.ui.thread_ui.get(app.core.session().active.as_ref());
            ui.composer.draft.clear();
            ui.composer.draft.edited(&text);
        });
        self.h.advance(100);
    }

    fn set_remote_images(&mut self, urls: Vec<String>) {
        assert!(
            !self.entry,
            "remote images seed the live chat's draft: a debug entry has none"
        );
        self.h.t.update_app(move |app: &mut UiApp, _| {
            let ui = app.ui.thread_ui.get(app.core.session().active.as_ref());
            ui.composer.remote.set(urls);
        });
        self.h.advance(100);
    }

    /// Applies more steps of a JSONL script to the open screen, as a server
    /// and the user would deliver them: `notify`, `request`, a directory's
    /// `screen` events, then its `key` and `resize` steps.
    pub fn feed(&mut self, jsonl: &str) -> &mut Screen {
        assert!(
            !self.entry,
            "feed works on a script() or live() screen: a debug entry's screen plays its own fixture, the app's events do not reach it"
        );
        feed(&mut self.h, jsonl);
        self
    }

    /// Applies steps of a JSONL script to a screen opened with `Open::dir`, as the host
    /// would tell the live page (a `screen` event of its directory: the scope a picker is
    /// opened under, the clock): the page asks the fake backend for the rest.
    pub fn feed_dir(&mut self, jsonl: &str) -> &mut Screen {
        feed(&mut self.h, jsonl);
        self
    }

    /// The server refuses the request `command` made, with `message` (the oracle's
    /// `Err("app/list failed: 403 Forbidden")` of a load): the app's answer of a refusal, for a
    /// request that was left unanswered (a `respond` step with an `error` answers each one the
    /// moment it is made).
    pub fn answer_error(
        &mut self,
        command: &codex_tui_core::app::Command,
        message: &str,
    ) -> &mut Screen {
        let (ticket, reply) = codex_tui_core::protocol::reply(command, Err(message.to_string()))
            .expect("a command with a reply");
        let epoch = self.h.fake.epoch().expect("attached");
        self.h.fake.inject(epoch, AppEv::Reply(ticket, reply));
        self.h.advance(100);
        self
    }
}

fn clipboard_reads(h: &Harness) -> Vec<ClipboardRead> {
    use codex_tui_core::app::{Command, effects::Ask};
    use codex_tui_core::screens::popovers;
    h.fake
        .commands()
        .into_iter()
        .filter_map(|command| match command {
            Command::Effect {
                ask:
                    Ask::Popovers {
                        ask: popovers::Ask::ClipboardImage(read),
                        thread,
                    },
                ..
            } => {
                assert_eq!(
                    thread.as_ref(),
                    Some(&read.thread),
                    "host route follows the draft"
                );
                Some(read)
            }
            _ => None,
        })
        .collect()
}

fn feed(h: &mut Harness, text: &str) {
    let script = match script::parse(text) {
        Ok(script) => script,
        Err(err) => panic!("script line {}: {}", err.line, err.message),
    };
    h.connect();
    // The session has to be there before the script's events: an event for
    // a thread the app has not started yet is dropped.
    h.quiesce();
    let Some(epoch) = h.fake.epoch() else {
        panic!("the app never connected");
    };
    let mut inputs = Vec::new();
    for (line, step) in script.steps {
        match step {
            Step::Seed(_) => {}
            Step::Screen { dir, ev } => match seed_ev(&dir, ev) {
                Ok(ev) => h.fake.inject(epoch, AppEv::Screen(ev)),
                Err(err) => panic!("script line {line}: screen `{dir}`: {err:?}"),
            },
            step @ Step::Clock { .. } => {
                let now = step.now().expect("`parse` checked the step");
                h.fake.inject(epoch, AppEv::Clock(now));
            }
            step @ (Step::Note { .. } | Step::Presets { .. }) => {
                match step
                    .event()
                    .expect("a `note` or `presets` step is an event")
                {
                    Ok(ev) => h.fake.inject(epoch, ev),
                    Err(err) => panic!("script line {line}: {err}"),
                }
            }
            step @ (Step::Entry(_) | Step::Commit { .. }) => {
                match step
                    .events(line)
                    .expect("an `entry` or `commit` step is events")
                {
                    Ok(events) => {
                        for ev in events {
                            h.fake.inject(epoch, ev);
                        }
                    }
                    Err(err) => panic!("script line {line}: {err}"),
                }
            }
            Step::Fact { feature, fact } => {
                match codex_tui_core::features::seed_fact(&feature, fact) {
                    Ok(fact) => h.fake.inject(epoch, AppEv::Feature(fact)),
                    Err(err) => panic!("script line {line}: fact `{feature}`: {err:?}"),
                }
            }
            Step::Notify { message } => {
                h.fake
                    .inject(epoch, AppEv::Backend(BackendEv::Notification(message)));
            }
            Step::Request { message } => {
                h.fake
                    .inject(epoch, AppEv::Backend(BackendEv::Request(message)));
            }
            Step::Lagged { skipped } => {
                h.fake
                    .inject(epoch, AppEv::Backend(BackendEv::Lagged(skipped)));
            }
            step @ Step::Respond { .. } => {
                let (method, result) = step.respond().expect("`parse` checked the answer");
                answer(h, method.to_string(), result);
            }
            Step::Key { keys } => inputs.push(script::Input::Key(keys)),
            Step::Resize { width, height } => {
                inputs.push(script::Input::Resize { width, height });
            }
        }
    }
    h.advance(200);
    h.play_inputs(&inputs);
}

thread_local! {
    /// What the fake backend answers a client request with, by method (the
    /// `respond` steps of this test's scripts).
    static ANSWERS: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, script::Answer>>> =
        std::sync::Arc::default();
}

/// `{"step":"respond"}`: the backend answers requests of `method` with the step's `result` (or
/// refuses them with its `error`) from now on (the responder reads this test's table, later
/// steps replace an entry).
pub(super) fn answer(h: &mut Harness, method: String, result: script::Answer) {
    let answers = ANSWERS.with(std::sync::Arc::clone);
    answers.lock().expect("answers").insert(method, result);
    h.fake.respond(move |request| {
        let method = request["method"].as_str()?;
        let answer = answers.lock().ok()?.get(method).cloned()?;
        Some(match answer {
            script::Answer::Result(result) => Ok(result),
            script::Answer::Error {
                code,
                message,
                data,
            } => Err(codex_tui_core::rpc::ServerError {
                code,
                message,
                data,
            }),
        })
    });
}

impl Screen {
    /// Live startup offered Bedrock, answering the startup facts the fake actually recorded.
    pub fn bedrock_sign_in(width: u16, height: u16) -> Screen {
        use codex_tui_core::app::Command;
        use codex_tui_core::screens::ScreenEv;
        use codex_tui_core::screens::onboarding::auth::{Offer, Providers};
        use codex_tui_core::screens::onboarding::{Ask, Ev, Facts};

        let mut h = crate::common::start_driven(false, width, height);
        let request = |h: &Harness| {
            h.fake
                .commands()
                .into_iter()
                .find_map(|command| match command {
                    Command::Effect {
                        ask:
                            codex_tui_core::app::effects::Ask::Startup {
                                ask: Ask::Facts { request },
                                ..
                            },
                        ..
                    } => Some(request),
                    _ => None,
                })
        };
        h.wait_until("the startup facts request", |h| request(h).is_some());
        let request = request(&h).expect("startup facts requested");
        h.inject([AppEv::Screen(ScreenEv::Onboarding(Ev::Facts {
            request,
            facts: Facts {
                sign_in: Some(Offer {
                    chatgpt: true,
                    api_key: true,
                    providers: Providers {
                        bedrock: true,
                        ..Providers::default()
                    },
                    ..Offer::default()
                }),
                ..Facts::default()
            },
        }))]);
        h.wait_for("the sign-in menu", |s| s.contains("Sign in with ChatGPT"));
        Screen::from(h)
    }

    /// Completes the wizard's actual BedrockDiscover ask through its normal decoder and ingress.
    pub fn answer_bedrock_discovery(&mut self, result: serde_json::Value) -> &mut Screen {
        use codex_tui_core::app::Command;
        use codex_tui_core::screens::ScreenEv;
        use codex_tui_core::screens::onboarding::auth::provider::{Setup, wire};
        use codex_tui_core::screens::onboarding::auth::{AuthResult, Login, Outcome};
        use codex_tui_core::screens::onboarding::{Ask, Ev};

        let request = |h: &Harness| {
            h.fake
                .commands()
                .into_iter()
                .rev()
                .find_map(|command| match command {
                    Command::Effect {
                        ask:
                            codex_tui_core::app::effects::Ask::Startup {
                                ask:
                                    Ask::Login {
                                        request,
                                        login: Login::Provider(Setup::BedrockDiscover),
                                    },
                                ..
                            },
                        ..
                    } => Some(request),
                    _ => None,
                })
        };
        self.h
            .wait_until("Bedrock discovery requested", |h| request(h).is_some());
        let request = request(&self.h).expect("Bedrock discovery requested");
        let decoded = wire::outcome(&Setup::BedrockDiscover, Ok(result)).unwrap_or_else(|error| {
            panic!("the fake Bedrock discovery response did not decode: {error}")
        });
        self.h
            .inject([AppEv::Screen(ScreenEv::Onboarding(Ev::Auth(AuthResult {
                request,
                outcome: Outcome::Provider(Ok(decoded)),
            })))]);
        self
    }

    /// From now on the server answers requests of `method` with `result` (the script's `respond`
    /// step, for a test that changes the answer between two keys).
    pub fn server_answers(&mut self, method: &str, result: serde_json::Value) -> &mut Screen {
        answer(
            &mut self.h,
            method.to_string(),
            script::Answer::Result(result),
        );
        self
    }

    /// From now on the server refuses requests of `method` with the JSON-RPC error `code` and
    /// `message`.
    pub fn server_refuses(
        &mut self,
        method: &str,
        code: Option<i64>,
        message: &str,
    ) -> &mut Screen {
        answer(
            &mut self.h,
            method.to_string(),
            script::Answer::Error {
                code,
                message: message.to_string(),
                data: None,
            },
        );
        self
    }
}
