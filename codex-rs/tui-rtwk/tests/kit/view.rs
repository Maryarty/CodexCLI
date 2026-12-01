//! The transcript view alone (`Open::view_only`): the oracle's `transcript_view` tests drive the
//! view with no bottom pane (`TranscriptView::render(area, ..)` of 32x6 or 20x2), where the full
//! chat gives the list one row or none (the composer and the footer take the rest).
//!
//! The screen is the live app (its session, its fake backend, its `feed`, history pages and
//! effects all work as for `live()`), with one page changed: the home is the transcript of the
//! active thread alone, the sheet the owned full-screen Ctrl+T shows (`Chrome::Bare`: the list
//! and the pager's keys, no title, no status row, no hints, no composer). A test reads the
//! kit's `Screen` as for any other seed.
//!
//! Flutter's counterpart: a test `pumpWidget`s the one widget under test inside the app's
//! providers. The app is not built twice: `AppView` keeps the state it has when it is given a
//! new view, so the harness's own app stays and only its `view` is this file's, which is
//! `app::view::view` with the home replaced (the request presenter and the terminal effects are
//! not part of it: nothing here asks a dialog or rings a bell).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use rtwk::app::{AppView, ViewCx, ViewFn};
use rtwk::foundation::{Listenable, ListenableBuilder, Listening, ValueListenableBuilder, ValueNotifier};
use rtwk::gestures::MouseTracker;
use rtwk::layout::{Column, CrossAxisAlignment, Expanded, MainAxisSize, SizedBox};
use rtwk::navigation::{Navigator, PageRoute};
use rtwk::provider::{MultiProvider, Provider, read, select};
use rtwk::style::Span;
use rtwk::text::{Text, TextOverflow, segmenter_of};
use rtwk::widgets::Builder;
use rtwk::{AnyWidget, Cx, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};
use rtwk_core::input::{Mods, MouseEvent, MouseKind};

use codex_tui_core::app::{AppEv, Intent};
use codex_tui_core::ids::{BackendId, RequestKey, ThreadId, Ticket};
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{PAGER_CLOSE, PAGER_FIND, PAGER_JUMP_BOTTOM};
use codex_tui_core::screens::{ScreenIntent, ScreenThreadIntent};
use codex_tui_core::threads::{HistoryState, ThreadModel};
use codex_tui_rtwk::app::UiApp;
use codex_tui_rtwk::app::debug::seeded::{Seeded, SeededScope};
use codex_tui_rtwk::app::run::{localized, root};
use codex_tui_rtwk::app::theme::Tokens;
use codex_tui_rtwk::app::view::Hs;
use codex_tui_rtwk::keymap;
use codex_tui_rtwk::l10n::Lang;
use codex_tui_rtwk::pages;
use codex_tui_rtwk::pages::session::thread_ui::ThreadUi;
use codex_tui_rtwk::pages::session::transcript::follow::{self, Back};
use codex_tui_rtwk::pages::session::transcript::modes::Mode;
use codex_tui_rtwk::pages::session::transcript::strings::{self, Strings};
use codex_tui_rtwk::pages::session::transcript::{browsing, history, pager};
use codex_tui_rtwk::services::backend::fake::FakeServer;
use codex_tui_rtwk::services::shell::Backend;

use crate::common::{Harness, ms};
use crate::kit::Screen;

/// Puts the transcript alone in place of the harness app's home. The app (its core, its
/// controllers, its backend link) is the one running; the spare given to `AppView` is dropped
/// unused, as its state is only the initial one. The reader shows the details of the cells
/// (Ctrl+T's presentation) unless `compact`; with `status`, a status row under it; with `overlay`,
/// the oracle's pager overlay chrome around it.
pub(super) fn mount(h: &mut Harness, compact: bool, status: bool, overlay: bool) {
    mount_with(
        h,
        if overlay {
            overlay_view
        } else if status {
            status_view
        } else {
            view
        },
    );
    if !compact {
        // the first thread to start takes the blank controllers over
        h.t.update_app(|app: &mut UiApp, _| app.ui.thread_ui.get(None).modes.open());
        h.t.pump_for(ms(20));
    }
}

fn mount_with(h: &mut Harness, view: ViewFn<UiApp>) {
    // The page the app showed goes first, and is let go of in a frame of its own: a controller the
    // new transcript shares with it (the thread's selection) is detached by the old area's disposal,
    // which Flutter runs at the end of the frame that inflated the new one, and no Find match could
    // be selected after it.
    let (server, _) = FakeServer::new();
    let spare = UiApp::new(Backend::Fake(server));
    h.t.pump_widget(localized(
        root(AppView::new(spare, |_, _| AnyWidget::default())),
        Lang::En,
    ));
    h.t.pump_for(ms(20));
    let (server, _) = FakeServer::new();
    let spare = UiApp::new(Backend::Fake(server));
    h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
    h.t.pump_for(ms(20));
}

fn view(app: &UiApp, cx: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
    home(app, cx, pages::session::reader)
}

fn overlay_view(app: &UiApp, cx: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
    home(app, cx, overlay_seeded)
}

fn overlay_seeded(seeded: &Seeded<'_>) -> AnyWidget {
    let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
    OverlayChrome {
        ui,
        child: pages::session::reader(seeded),
    }
    .into()
}

type SheetSpec = (&'static str, fn(&Seeded<'_>) -> AnyWidget);

thread_local! {
    static NEXT_SHEET: RefCell<Option<SheetSpec>> = const { RefCell::new(None) };
}

fn sheet_fixture_view(app: &UiApp, cx: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
    let (script, build) = NEXT_SHEET
        .with(|slot| *slot.borrow())
        .expect("sheet fixture configured");
    home_widget(app, cx, PushSheet { script, build }.into())
}

/// Mounts the reader wrapped in the oracle's overlay chrome on top of a `"debug screens"` sentinel
/// route for the `sheet_*` fixtures.
pub(super) fn mount_sheet_fixture(h: &mut Harness, name: &'static str) {
    let script = match name {
        "sheet_basic" => include_str!("fixtures/sheet_basic.jsonl"),
        "sheet_reveal" => include_str!("fixtures/sheet_reveal.jsonl"),
        "sheet_link" => include_str!("fixtures/sheet_link.jsonl"),
        "sheet_empty" => include_str!("fixtures/sheet_empty.jsonl"),
        "sheet_copy_me" => include_str!("fixtures/sheet_copy_me.jsonl"),
        "sheet_prompts" => include_str!("fixtures/sheet_prompts.jsonl"),
        other => panic!("unknown test sheet fixture `{other}`"),
    };
    NEXT_SHEET.with(|slot| *slot.borrow_mut() = Some((script, overlay_seeded)));
    mount_with(h, sheet_fixture_view);
}

#[derive(Clone)]
struct PushSheet {
    script: &'static str,
    build: fn(&Seeded<'_>) -> AnyWidget,
}

impl PartialEq for PushSheet {
    fn eq(&self, other: &Self) -> bool {
        self.script == other.script && std::ptr::fn_addr_eq(self.build, other.build)
    }
}

struct PushSheetState;

impl StatefulWidget for PushSheet {
    type State = PushSheetState;

    fn create_state(&self) -> Self::State {
        PushSheetState
    }
}

impl_widget!(stateful eq PushSheet);

impl State for PushSheetState {
    type Widget = PushSheet;
    type Msg = ();

    fn init_state(&mut self, w: &PushSheet, cx: &mut Cx<'_, Self>) {
        if let Some(binding) = rtwk::binding::AppBinding::maybe_of(cx) {
            let (script, build) = (w.script, w.build);
            binding.add_post_frame_callback(cx.callback_with(move |_, _, cx| {
                drop(Navigator::of(cx).push::<()>(PageRoute::<()>::new(move |_| {
                    SeededScope { script, build }.into()
                })));
                Rebuild::No
            }));
        }
    }

    fn build(&self, _: &PushSheet, _: &mut Cx<'_, Self>) -> AnyWidget {
        Text::new("debug screens").into()
    }
}

/// Test-only oracle `TranscriptOverlay` chrome around the production `pages::session::reader`:
/// top `/ T R A N S C R I P T /` header, status row and pager hints below, and route pop when
/// select mode is refused on an empty transcript.
#[derive(Clone)]
struct OverlayChrome {
    ui: Rc<ThreadUi>,
    child: AnyWidget,
}

impl PartialEq for OverlayChrome {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.child == other.child
    }
}

struct OverlayChromeState {
    mode: Option<Listening>,
}

impl StatefulWidget for OverlayChrome {
    type State = OverlayChromeState;

    fn create_state(&self) -> Self::State {
        OverlayChromeState { mode: None }
    }
}

impl_widget!(stateful eq OverlayChrome);

impl State for OverlayChromeState {
    type Widget = OverlayChrome;
    type Msg = ();

    fn init_state(&mut self, w: &OverlayChrome, cx: &mut Cx<'_, Self>) {
        self.mode = Some(Listening::new(cx, w.ui.reader.mode.clone(), ()));
    }

    fn dispose(&mut self) {
        if let Some(mode) = &self.mode {
            mode.cancel();
        }
    }

    fn update(&mut self, (): (), w: &OverlayChrome, cx: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(mode) = &self.mode {
            mode.handled();
        }
        if w.ui.reader.mode.value() == Mode::Reading
            && read::<ThreadModel, _>(cx).transcript().is_empty()
        {
            Navigator::maybe_pop(cx);
        }
        Rebuild::No
    }

    fn build(&self, w: &OverlayChrome, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let table = strings::of(cx);
        let tokens = Tokens::of(cx);
        let keymap = keymap::keymap(cx);
        let (dim, bold, accent) = (tokens.dim(), tokens.bold(), tokens.accent());
        let (follow, modes) = (w.ui.follow.clone(), w.ui.modes.clone());
        let state = select::<ThreadModel, _, _>(cx, ThreadModel::history_state);
        let listenable = <dyn Listenable>::merge([
            Some(follow.listenable()),
            Some(modes.listenable() as Rc<dyn Listenable>),
        ]);
        let latest = pager::hint(&keymap, PAGER_JUMP_BOTTOM, table.key_end);
        let bottom = ListenableBuilder::new(Rc::new(listenable), move |_, _| {
            let browse = modes.browsing();
            let look = history::Look {
                accent: accent.clone(),
                dim: dim.clone(),
                key: bold.clone(),
            };
            let hints = overlay_second(&keymap, modes.selected().is_some(), table);
            let mut rows = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch);
            if browse {
                rows = rows
                    .child(browsing::row(
                        table,
                        browsing::details_label(&keymap),
                        bold.clone(),
                        accent.clone(),
                        dim.clone(),
                    ))
                    .child(pager::hint_row(
                        &pager::navigation(&keymap, table),
                        table,
                        dim.clone(),
                    ))
                    .child(pager::hint_row(&hints, table, dim.clone()));
            } else if follow.reading() || history::pending(state) {
                rows = rows
                    .child(overlay_status(
                        follow.reading(),
                        true,
                        follow.unseen(),
                        state,
                        table,
                        &look,
                        latest.clone(),
                    ))
                    .child(SizedBox::new(None, Some(3), None));
            } else {
                rows = rows
                    .child(overlay_status(
                        false, false, false, state, table, &look, None,
                    ))
                    .child(pager::hint_row(
                        &pager::navigation(&keymap, table),
                        table,
                        dim.clone(),
                    ))
                    .child(pager::hint_row(&hints, table, dim.clone()))
                    .child(SizedBox::new(None, Some(1), None));
            }
            rows.into()
        });
        Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(pager::header(table.sheet_title, table, tokens.dim()))
            .child(Expanded::new(1, w.child.clone()))
            .child(bottom)
            .into()
    }
}

fn overlay_second(keymap: &Keymap, highlight: bool, table: &'static Strings) -> Vec<pager::Pair> {
    let mut pairs = vec![
        (
            pager::hint(keymap, PAGER_CLOSE, table.key_close)
                .into_iter()
                .collect(),
            table.hint_close,
        ),
        (
            pager::hint(keymap, PAGER_FIND, table.key_find)
                .into_iter()
                .collect(),
            table.hint_find,
        ),
        (vec![table.key_esc.to_owned()], table.hint_browse),
    ];
    if highlight {
        pairs.push((vec![table.key_right.to_owned()], table.hint_edit_next));
        pairs.push((vec![table.key_enter.to_owned()], table.hint_edit_message));
    }
    pairs
}

fn overlay_status(
    away: bool,
    passive: bool,
    news: bool,
    history: HistoryState,
    table: &'static Strings,
    look: &history::Look,
    latest: Option<String>,
) -> AnyWidget {
    let look = look.clone();
    let (key, dim) = (look.key.clone(), look.dim.clone());
    LayoutBuilder::new(move |cx, constraints| {
        let segmenter = segmenter_of(cx);
        let navigation = if away {
            latest
                .as_ref()
                .map(|label| {
                    vec![
                        Span::styled(label.clone(), key.clone()),
                        Span::styled(table.latest_action, dim.clone()),
                    ]
                })
                .unwrap_or_default()
        } else if passive {
            Vec::new()
        } else {
            vec![
                Span::styled(table.status_select_key, key.clone()),
                Span::styled(table.status_select_action, dim.clone()),
            ]
        };
        let fits = |spans: &[Span]| {
            let cells: usize = spans.iter().map(|span| segmenter.width(&span.text)).sum();
            i32::try_from(cells).unwrap_or(i32::MAX) <= constraints.max_width
        };
        let say = history::Say {
            history,
            news,
            navigation: &navigation,
            selected: false,
        };
        let chosen = if passive {
            history::candidates(table, &look, &say, &fits)
                .into_iter()
                .find(|spans| fits(spans))
                .unwrap_or_default()
        } else {
            history::whole(table, &look, &say)
        };
        Text::rich_line(chosen).overflow(TextOverflow::Clip).into()
    })
    .into()
}

fn status_view(app: &UiApp, cx: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
    home(app, cx, |seeded| {
        let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
        let status = Builder::new(move |cx| {
            follow::footer(
                cx,
                ui.follow.clone(),
                ui.reader.area.clone(),
                Back::End,
                SizedBox::shrink().into(),
            )
        });
        Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(Expanded::new(1, pages::session::reader(seeded)))
            .child(SizedBox::new(None, Some(1), Some(status.into())))
            .into()
    })
}

type GapHint = (&'static str, &'static str, &'static str);

thread_local! {
    static GAP_HINTS: RefCell<HashMap<usize, Rc<ValueNotifier<Option<GapHint>>>>> =
        RefCell::default();
}

fn gap_hint_of(ui: &ThreadUi) -> Rc<ValueNotifier<Option<GapHint>>> {
    let key = Rc::as_ptr(&ui.first_prompt.0) as usize;
    GAP_HINTS.with(|map| {
        map.borrow_mut()
            .entry(key)
            .or_insert_with(|| Rc::new(ValueNotifier::new(None)))
            .clone()
    })
}

fn composer_gap_view(app: &UiApp, cx: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
    home(app, cx, |seeded| {
        let ui = seeded.thread_ui.get(seeded.core.session().active.as_ref());
        let hint = gap_hint_of(&ui);
        let gap = Builder::new(move |cx| {
            let notice = ValueListenableBuilder::new(hint.clone(), |_, hint, _| {
                let spans = hint.map_or_else(Vec::new, |(prefix, link, url)| {
                    let mut spans = vec![Span::new(prefix)];
                    if !link.is_empty() {
                        spans.push(Span::new(link).link(url));
                    }
                    spans
                });
                LayoutBuilder::new(move |cx, size| {
                    follow::gap_hint(cx, size.max_width, spans.clone())
                })
                .into()
            });
            follow::gap(
                cx,
                ui.follow.clone(),
                ui.reader.area.clone(),
                false,
                Some(notice.into()),
            )
        });
        Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(Expanded::new(1, pages::session::reader(seeded)))
            .child(gap)
            .into()
    })
}

/// `app::view::view` with the home replaced by the bare transcript sheet of the active thread.
fn home(
    app: &UiApp,
    cx: &mut ViewCx<'_, '_, UiApp>,
    make: fn(&Seeded<'_>) -> AnyWidget,
) -> AnyWidget {
    let home = make(&Seeded {
        core: &app.core,
        thread_ui: &app.ui.thread_ui,
    });
    home_widget(app, cx, home)
}

fn home_widget(app: &UiApp, cx: &mut ViewCx<'_, '_, UiApp>, home: AnyWidget) -> AnyWidget {
    let hs = Hs {
        submit: cx.on_with(|app: &mut UiApp, (thread, message), _cx| {
            app.send(AppEv::Intent(Intent::Submit { thread, message }));
        }),
        dismiss: cx.on_with(|app: &mut UiApp, key: RequestKey, _cx| {
            app.send(AppEv::Intent(Intent::DismissRequest(key)));
        }),
        dismiss_banner: cx.on_with(|app: &mut UiApp, (backend, ticket), _cx| {
            app.send(AppEv::Intent(Intent::DismissBackendBanner {
                backend,
                ticket,
            }));
        }),
        pick_banner: cx.on_with(
            |app: &mut UiApp, (backend, ticket, row): (BackendId, Ticket, usize), _cx| {
                app.send(AppEv::Intent(Intent::PickBannerCta {
                    backend,
                    ticket,
                    row,
                }));
            },
        ),
        intent: cx.on_with(|app: &mut UiApp, intent: Intent, _cx| {
            app.send(AppEv::Intent(intent));
        }),
        screen: cx.on_with(|app: &mut UiApp, intent: ScreenIntent, _cx| {
            app.send(AppEv::Intent(Intent::Screen(intent)));
        }),
        thread_screen: cx.on_with(
            |app: &mut UiApp, (thread, intent): (ThreadId, ScreenThreadIntent), _cx| {
                app.send(AppEv::Intent(Intent::ThreadScreen { thread, intent }));
            },
        ),
        open_thread: cx.on_with(|app: &mut UiApp, id: ThreadId, _cx| {
            app.send(AppEv::Intent(Intent::OpenThread(id)));
        }),
        load_history: cx.on_with(|app: &mut UiApp, id: ThreadId, _cx| {
            app.send(AppEv::Intent(Intent::LoadOlderHistory(id)));
        }),
        interrupt: cx.on_with(|app: &mut UiApp, id: ThreadId, _cx| {
            app.send(AppEv::Intent(Intent::Interrupt(id)));
        }),
        quit: cx.on(|_, cx| cx.quit()),
        cycle: cx.on(|app: &mut UiApp, _cx| app.send(AppEv::Intent(Intent::CycleBackend))),
        copy: cx.on_with(|app: &mut UiApp, job, _cx| {
            let (request, ask) = app.ui.copies.ask(&job);
            app.send(AppEv::Intent(Intent::Effect { request, ask }));
        }),
    };
    MultiProvider::new()
        .with(Provider::value_shared(app.core.session().clone()))
        .with(Provider::value_shared(app.core.active_thread()))
        .with(Provider::value_shared(app.core.requests().clone()))
        .with(Provider::value_shared(app.core.screens().clone()))
        .with(Provider::value_shared(app.core.features().clone()))
        .with(
            Provider::value_shared(app.core.keymap().clone())
                .update_should_notify(|old, new| old != new),
        )
        .with(
            Provider::value(app.core.agents_threads()).update_should_notify(|old, new| old != new),
        )
        .with(Provider::value(app.core.tui()).update_should_notify(|old, new| old != new))
        .with(Provider::value(app.ui.copies.shown()).update_should_notify(|old, new| old != new))
        .with(Provider::value_shared(Rc::new(hs)).update_should_notify(|_, _| false))
        .child(AnyWidget::from(Navigator::new().home(home)).with_key(app.ui.nav_key.clone()))
        .into()
}

/// The oracle's tests of the view alone read its cells by coordinates (`assert_style(13, 0, ..)`,
/// `assert_row(5, ..)`); the port draws an agent answer after a two-column gutter (`• `), closes
/// a turn with its `Worked for` row, and puts the transcript at the bottom of the list, where the
/// rows of a footer (select mode's hints, Find's query) move it. These read the cells by the text
/// they hold instead.
impl Screen {
    /// Mounts the real composer gap under the transcript with the supplied semantic hint.
    /// The closure replaces or removes the hint without replacing the mounted gap.
    pub fn composer_gap_hint(&mut self, text: GapHint) -> impl Fn(Option<GapHint>) + use<> {
        let hint = self.h.t.read_app(|app: &UiApp| {
            gap_hint_of(&app.ui.thread_ui.get(app.core.session().active.as_ref()))
        });
        hint.set_value(Some(text));
        mount_with(&mut self.h, composer_gap_view);
        move |value| hint.set_value(value)
    }

    pub fn ctrl_down(&mut self, x: u16, y: u16) -> &mut Screen {
        self.mouse_event(MouseKind::Down, 0, x, y, Mods::CTRL)
    }

    pub fn ctrl_up(&mut self, x: u16, y: u16) -> &mut Screen {
        self.mouse_event(MouseKind::Up, 0, x, y, Mods::CTRL)
    }

    /// SGR mouse reports have no Super bit. Feed the typed reports to the native router.
    pub fn super_click(&mut self, x: u16, y: u16) {
        let tracker = MouseTracker::in_tree(self.h.t.tree().expect("app is mounted"))
            .expect("app has a mouse tracker");
        for kind in [MouseKind::Down, MouseKind::Up] {
            tracker.dispatch(
                self.h.t.tree_mut(),
                &MouseEvent::new(kind, i64::from(x), i64::from(y)).with_mods(Mods::SUPER),
            );
            self.h.advance(100);
        }
    }

    /// The row of the screen that holds `text` first, from the top.
    pub fn row_of(&self, text: &str) -> usize {
        self.rows()
            .iter()
            .position(|row| row.contains(text))
            .unwrap_or_else(|| panic!("no `{text}` on the screen:\n{}", self.text()))
    }

    /// The style of the cell `offset` characters into the first `text` of the screen.
    pub fn assert_style_in(&self, text: &str, offset: usize, spec: &str) {
        let y = self.row_of(text);
        let row = &self.rows()[y];
        let at = row.find(text).unwrap_or_default();
        let x = row[..at].chars().count() + offset;
        self.assert_style(x, y, spec);
    }
}
