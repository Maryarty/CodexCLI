//! A rebuild with no news: the proof that `build` is a pure function (R14 of the architecture).
//! Flutter's `reassemble`: every element of the app is built again, with no key, no event and no
//! time of its own, and nothing a build could have written may differ afterwards: the frame, what
//! the host was asked, the model, the controllers of the open thread.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use codex_tui_rtwk::app::UiApp;

use super::Screen;

/// Everything a build could have changed, as text: one line of each, so a failure names the one
/// that moved.
#[derive(PartialEq)]
struct Seen {
    frame: String,
    cursor: (usize, usize),
    host: String,
    model: String,
    controllers: String,
}

impl Screen {
    /// What the screen shows, what the host was asked, what the model holds and what the open
    /// thread's controllers hold.
    fn seen(&mut self) -> Seen {
        let model = Rc::new(RefCell::new(String::new()));
        let controllers = Rc::new(RefCell::new(String::new()));
        let (grab_model, grab_controllers) = (model.clone(), controllers.clone());
        self.h.t.read_app::<UiApp, _>(move |app| {
            let active = app.core.session().active.clone();
            let thread = active.as_ref().and_then(|id| app.core.thread(id));
            *grab_model.borrow_mut() = format!("{:?}\n{thread:?}", app.core.session());
            let ui = app.ui.thread_ui.get(active.as_ref());
            *grab_controllers.borrow_mut() = format!(
                "{:?} {:?} {:?}",
                ui.composer.text.text(),
                ui.sparkle.phase(),
                ui.sparkle.draft()
            );
        });
        Seen {
            frame: self.h.t.styled_screen(),
            cursor: self.h.t.cursor(),
            host: format!("{:?}\n{:?}", self.h.fake.commands(), self.h.fake.requests()),
            model: model.take(),
            controllers: controllers.take(),
        }
    }

    /// How many elements of the live tree are of the widget type `widget`: the rows a list has
    /// built, to see that a long list builds only the ones it shows.
    pub fn built(&self, widget: &str) -> usize {
        let tree = self.h.t.tree().expect("app is mounted");
        tree.elements()
            .into_iter()
            .filter(|e| tree.name_of(*e).starts_with(widget))
            .count()
    }

    /// Builds every element of the app again `times` times, each with `gap` of the fake clock
    /// after it (none: the clock stands), then the frame it makes; panics when nothing was built.
    pub fn rebuild(&mut self, times: usize, gap: Duration) -> &mut Screen {
        for _ in 0..times {
            let tree = self.h.t.tree_mut();
            let before = tree.rebuilds();
            for element in tree.elements() {
                tree.mark_needs_build(element);
            }
            tree.flush();
            assert!(tree.rebuilds() > before, "the rebuild built nothing");
            self.h.t.pump_for(gap);
        }
        self
    }

    /// How many element builds `act` caused: the tree's own counter before and after, so a
    /// widget that reads more than it says shows as builds nobody asked for.
    pub fn builds_during(&mut self, act: impl FnOnce(&mut Screen)) -> u64 {
        let before = self.h.t.tree_mut().rebuilds();
        act(self);
        self.h.t.tree_mut().rebuilds() - before
    }

    /// `times` rebuilds with no input and no time change nothing: not the frame, not what the
    /// host was asked, not the model, not the thread's controllers.
    pub fn assert_rebuild_changes_nothing(&mut self, times: usize) {
        self.assert_rebuild_changes_nothing_in(times, Duration::ZERO);
    }

    /// As `assert_rebuild_changes_nothing`, with `gap` of the fake clock after each rebuild: the
    /// time of a gap that makes no timer due is no news to a build either.
    pub fn assert_rebuild_changes_nothing_in(&mut self, times: usize, gap: Duration) {
        let before = self.seen();
        for round in 1..=times {
            self.rebuild(1, gap);
            let now = self.seen();
            assert_eq!(before.model, now.model, "round {round}: the model moved");
            assert_eq!(before.host, now.host, "round {round}: the host was asked");
            assert_eq!(
                before.controllers, now.controllers,
                "round {round}: a controller moved"
            );
            assert_eq!(before.cursor, now.cursor, "round {round}: the cursor moved");
            assert_eq!(before.frame, now.frame, "round {round}: the frame moved");
        }
    }
}
