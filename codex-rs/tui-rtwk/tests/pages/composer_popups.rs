// test root: pages
//! `composer::popups` mounted alone: the options views above a `TextArea` under `PopupKeys`,
//! on a draft that is a bare text controller (a host that keeps element ranges, nothing else).
//! Spec: the oracle's `command_popup`, `chat_composer` slash, skill and mention popup tests
//! (what the user sees of the rows, what the keys do, what a pick leaves in the draft).
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use rtwk::editing::{TextArea, TextEditingController};
use rtwk::focus::{Action, ActionCx, Actions};
use rtwk::layout::Column;
use rtwk::provider::Provider;
use rtwk_test::{Options, Tester};

use codex_tui_core::commands::{CommandPopupFlags, ServiceTierCommand};
use codex_tui_core::data::files::{FileMatch, FileMatches, FileSearchAsk, MatchType};
use codex_tui_core::data::mention::{Mention, MentionKind};
use codex_tui_core::keymap::Keymap;
use codex_tui_core::kit::mentions::popup::Popup;
use codex_tui_core::kit::mentions::search_mode::SearchMode;
use codex_tui_core::kit::mentions::session::{ComposerBinding, MentionPick};
use codex_tui_rtwk::pages::session::composer::popups::options::{MentionOptions, SlashOptions};
use codex_tui_rtwk::pages::session::composer::popups::{
    MentionController, MentionHost, MentionSources, PopupKeys, SlashController, SlashSetup,
};
use codex_tui_rtwk::pages::session::intents::PickIntent;

/// A draft with atomic elements and nothing else.
struct Draft {
    text: TextEditingController,
    elements: RefCell<Vec<Range<usize>>>,
    asked: RefCell<Vec<FileSearchAsk>>,
}

impl MentionHost for Draft {
    fn elements(&self) -> Vec<Range<usize>> {
        self.elements.borrow().clone()
    }
    fn insert_element(
        &self,
        range: Range<usize>,
        text: &str,
        _binding: Option<ComposerBinding>,
    ) -> Range<usize> {
        self.text.replace(range.start, range.end, text);
        let placed = range.start..range.start + text.len();
        self.text.move_caret(placed.end, false);
        self.elements.borrow_mut().push(placed.clone());
        placed
    }
    fn attach_image(&self, _range: Range<usize>, _path: &str) -> bool {
        false
    }
    fn picked(&self, _pick: &MentionPick, _space: Option<usize>) {}
    fn ask(&self, ask: FileSearchAsk) {
        self.asked.borrow_mut().push(ask);
    }
}

struct Rig {
    t: Tester,
    text: TextEditingController,
    slash: SlashController,
    mentions: MentionController,
    told: Rc<RefCell<Vec<String>>>,
}

struct Picked(Rc<RefCell<Vec<String>>>);

impl Action<PickIntent> for Picked {
    fn invoke(&self, intent: &PickIntent, _cx: &mut ActionCx<'_>) {
        self.0.borrow_mut().push(format!("{intent:?}"));
    }
}

fn rig(width: u16) -> Rig {
    let text = TextEditingController::default();
    let draft = Rc::new(Draft {
        text: text.clone(),
        elements: RefCell::default(),
        asked: RefCell::default(),
    });
    let mentions = MentionController::new(text.clone(), draft);
    let slash = SlashController::new(text.clone(), mentions.clone());
    let told: Rc<RefCell<Vec<String>>> = Rc::default();
    let mut t = Tester::with(Options::new().size(width, 14));
    let field = PopupKeys {
        text: text.clone(),
        slash: slash.clone(),
        mentions: mentions.clone(),
        running: false,
    }
    .over(
        TextArea::new()
            .controller(text.clone())
            .max_lines(3)
            .autofocus(true),
    );
    t.pump_widget(
        Provider::value_shared(Rc::new(Keymap::defaults())).child(
            Actions::new(
                Column::new()
                    .child(
                        MentionOptions {
                            mentions: mentions.clone(),
                        }
                        .widget(),
                    )
                    .child(
                        SlashOptions {
                            slash: slash.clone(),
                        }
                        .widget(),
                    )
                    .child(field),
            )
            .action(Picked(told.clone())),
        ),
    );
    Rig {
        t,
        text,
        slash,
        mentions,
        told,
    }
}

impl Rig {
    fn keys(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.t.press(key);
        }
        self.t.pump_for(crate::common::ms(20));
    }
    fn typed(&mut self, text: &str) {
        self.t.type_text(text);
        self.t.pump_for(crate::common::ms(20));
    }
    fn says(&self) -> String {
        self.text.text().to_string()
    }
    /// The screen row that holds `needle`.
    fn row_of(&self, needle: &str) -> u16 {
        let at = self.t.lines().iter().position(|l| l.contains(needle));
        u16::try_from(at.unwrap_or_else(|| panic!("no row {needle:?}: {}", self.t.screen())))
            .expect("row")
    }
    fn plugins(&self, count: usize, files: &[&str]) {
        self.mentions.set_sources(MentionSources {
            mentions: (0..count)
                .map(|n| {
                    Mention::new(
                        MentionKind::Plugin,
                        &format!("Plugin {n:02}"),
                        "Tools and workflows",
                        &format!("plugin-{n}"),
                    )
                })
                .collect(),
            file_matches: FileMatches {
                query: "pl".to_owned(),
                matches: files
                    .iter()
                    .map(|path| FileMatch {
                        path: (*path).into(),
                        match_type: MatchType::File,
                        score: 50,
                        indices: None,
                    })
                    .collect(),
            },
            ..MentionSources::default()
        });
    }
    fn skills(&self) {
        self.mentions.set_sources(MentionSources {
            mentions: vec![
                Mention::new(MentionKind::Skill, "rustfmt", "format Rust code", "rustfmt"),
                Mention::new(MentionKind::Skill, "review", "review a change", "review"),
            ],
            ..MentionSources::default()
        });
    }
}

#[test]
fn a_slash_opens_the_commands_and_a_filter_narrows_them() {
    let mut r = rig(72);
    r.typed("/app");
    let screen = r.t.screen();
    assert!(
        screen.contains("› /app      continue this session in the Desktop app"),
        "{screen}"
    );
    assert!(
        screen.contains("  /approve  approve one retry of a recent auto-review denial"),
        "{screen}"
    );
    assert!(r.slash.is_open());
}

#[test]
fn down_and_up_move_the_highlight_and_wrap() {
    let mut r = rig(72);
    r.typed("/app");
    r.keys("down");
    assert!(r.t.screen().contains("› /approve"), "{}", r.t.screen());
    r.keys("down");
    assert!(
        r.t.screen().contains("› /app "),
        "wraps to the first row: {}",
        r.t.screen()
    );
    r.keys("up");
    assert!(
        r.t.screen().contains("› /approve"),
        "wraps to the last row: {}",
        r.t.screen()
    );
}

#[test]
fn enter_runs_the_highlighted_command_and_the_draft_stays() {
    let mut r = rig(72);
    r.typed("/app");
    r.keys("down enter");
    assert_eq!(*r.told.borrow(), ["PickIntent(\"/approve\")"]);
    assert_eq!(r.says(), "/app");
}

#[test]
fn tab_completes_the_command_as_text_and_runs_nothing() {
    let mut r = rig(72);
    r.typed("/approv");
    r.keys("tab");
    assert_eq!(r.says(), "/approve ");
    assert!(r.told.borrow().is_empty());
    assert!(!r.slash.is_open(), "the typed name is complete: no popup");
}

#[test]
fn escape_closes_the_popup_for_this_token_and_keeps_the_draft() {
    let mut r = rig(72);
    r.typed("/app");
    r.keys("esc");
    assert!(!r.slash.is_open());
    assert_eq!(r.says(), "/app");
    assert!(
        !r.t.screen().contains("continue this session"),
        "{}",
        r.t.screen()
    );
    r.slash.set_on(true);
    assert!(!r.slash.is_open(), "the same token stays closed");
    r.keys("backspace");
    assert!(r.slash.is_open(), "editing the token opens it again");
}

#[test]
fn a_closed_popup_leaves_enter_to_the_field() {
    let mut r = rig(72);
    r.typed("hi");
    r.keys("enter");
    assert_eq!(r.says(), "hi\n");
    assert!(r.told.borrow().is_empty());
}

#[test]
fn a_tap_on_a_command_row_runs_it() {
    let mut r = rig(72);
    r.typed("/app");
    let y = r.row_of("/approve");
    r.t.click(4, y);
    r.t.pump_for(crate::common::ms(20));
    assert_eq!(*r.told.borrow(), ["PickIntent(\"/approve\")"]);
}

#[test]
fn a_description_wraps_under_its_column() {
    let mut r = rig(32);
    r.slash.configure(SlashSetup {
        flags: CommandPopupFlags {
            service_tier_commands_enabled: true,
            ..CommandPopupFlags::default()
        },
        tiers: vec![
            ServiceTierCommand {
                id: "one".into(),
                name: "tier-one".into(),
                description: "Use faster inference".into(),
            },
            ServiceTierCommand {
                id: "two".into(),
                name: "tier-two".into(),
                description: "Keep default speed".into(),
            },
        ],
    });
    r.typed("/tier-");
    let lines = r.t.lines();
    let at = lines
        .iter()
        .position(|l| l.starts_with("› /tier-one"))
        .expect("row");
    assert_eq!(lines[at].trim_end(), "› /tier-one  Use faster");
    assert_eq!(lines[at + 1].trim_end(), "             inference");
    assert_eq!(lines[at + 2].trim_end(), "  /tier-two  Keep default speed");
}

#[test]
fn a_command_a_side_conversation_cannot_run_is_dim_and_says_why() {
    let mut r = rig(76);
    r.slash.configure(SlashSetup {
        flags: CommandPopupFlags {
            side_conversation_active: true,
            ..CommandPopupFlags::default()
        },
        tiers: Vec::new(),
    });
    r.typed("/archive");
    let lines = r.t.lines();
    let at = lines
        .iter()
        .position(|l| l.contains("/archive"))
        .expect("row");
    assert_eq!(
        lines[at].trim_end(),
        "  /archive (disabled)  archive this session (disabled: not available in a"
    );
    assert_eq!(
        lines[at + 1].trim_end(),
        "                       side conversation)"
    );
    r.keys("enter");
    assert!(
        r.told.borrow().is_empty(),
        "a row that cannot run is not taken"
    );
}

#[test]
fn a_dollar_opens_the_skills_and_enter_puts_one_in_the_draft() {
    let mut r = rig(60);
    r.skills();
    r.typed("$ru");
    assert!(r.t.screen().contains("rustfmt"), "{}", r.t.screen());
    assert!(!r.t.screen().contains("review"), "{}", r.t.screen());
    r.keys("enter");
    assert_eq!(r.says(), "$rustfmt ");
    assert!(!r.mentions.is_open());
}

#[test]
fn escape_closes_the_skills_until_the_token_is_edited() {
    let mut r = rig(60);
    r.skills();
    r.typed("$r");
    assert!(r.mentions.is_open());
    r.keys("esc");
    assert!(!r.mentions.is_open());
    assert_eq!(r.says(), "$r");
    r.mentions.set_on(true);
    assert!(!r.mentions.is_open(), "the same token stays closed");
    r.typed("e");
    assert!(r.mentions.is_open(), "editing the token opens it again");
}

#[test]
fn a_tap_on_a_skill_row_picks_it() {
    let mut r = rig(60);
    r.skills();
    r.typed("$");
    let y = r.row_of("review");
    r.t.click(6, y);
    r.t.pump_for(crate::common::ms(20));
    assert_eq!(r.says(), "$review ");
}

#[test]
fn an_at_opens_the_unified_popup_and_right_switches_its_tab() {
    let mut r = rig(60);
    r.skills();
    r.typed("@");
    assert!(r.mentions.is_open());
    let mode = |r: &Rig| {
        r.mentions
            .session()
            .with(|s| s.at_popup().map(Popup::search_mode))
    };
    assert_eq!(mode(&r), Some(SearchMode::ALL[0]));
    r.keys("right");
    assert_eq!(mode(&r), Some(SearchMode::ALL[1]));
    assert_eq!(r.says(), "@", "the caret did not move");
    r.keys("left");
    assert_eq!(mode(&r), Some(SearchMode::ALL[0]));
}

#[test]
fn the_at_popup_takes_the_slash_popups_place_on_a_path_argument() {
    let mut r = rig(60);
    r.skills();
    r.typed("/review @");
    assert!(r.mentions.is_open());
    assert!(!r.slash.is_open());
}

#[test]
fn the_unified_popup_has_its_title_tabs_query_rows_and_hint() {
    let mut r = rig(80);
    r.plugins(2, &[]);
    r.typed("@pl");
    let screen = r.t.screen();
    for part in [
        "Mentions",
        "Files, directories, plugins, skills and tasks",
        "All Results",
        "Filesystem Only",
        "Plugins",
        "Plugin 00",
        "Plugin 01",
        "enter/tab",
        "esc",
    ] {
        assert!(screen.contains(part), "`{part}` is missing:\n{screen}");
    }
}

#[test]
fn a_tap_on_a_plugin_row_picks_it() {
    let mut r = rig(80);
    r.plugins(3, &[]);
    r.typed("@pl");
    let y = r.row_of("Plugin 01");
    r.t.click(8, y);
    r.t.pump_for(crate::common::ms(20));
    // the tapped row (not the first) is picked: its mention token, not the row's display name
    assert_eq!(r.says(), "@Plugin-1 ");
    assert!(!r.mentions.is_open());
}

#[test]
fn a_tap_on_a_tab_switches_the_search_mode() {
    let mut r = rig(80);
    r.plugins(1, &["src/plan.rs"]);
    r.typed("@pl");
    let mode = |r: &Rig| {
        r.mentions
            .session()
            .with(|s| s.at_popup().map(Popup::search_mode))
    };
    assert_eq!(mode(&r), Some(SearchMode::ALL[0]));
    for (tab, want) in [("Plugins", 2), ("Filesystem Only", 1)] {
        let y = r.row_of(tab);
        let x = r.t.lines()[usize::from(y)].find(tab).expect("tab");
        r.t.click(u16::try_from(x).expect("column"), y);
        r.t.pump_for(crate::common::ms(20));
        assert_eq!(mode(&r), Some(SearchMode::ALL[want]), "after `{tab}`");
    }
}
