//! The UI hubs' registries (ADR-012 for the UI, `docs/rtwk-port/architecture.md`): where a target opens, what an item or a mode of the transcript draws is a file and one
//! line of a list, never an arm of a hub's match. Each list has a registration test (its files
//! exist and have the shape the list's generator needs, no file is left out), each hub a
//! ratchet (no arm of a registry's kind in the hub, its line count only falls), and the
//! `FeatureView` doors (`cell`, `actions`) that a feature takes instead of a hub edit are
//! checked to stay.
//!
//! The sources are read as text and never run; the macros are parsed with the lines' own shape
//! (`entry;` per line), which the lists keep.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::disallowed_methods)]

use std::collections::BTreeSet;
use std::path::Path;

// the lists that `build.rs` writes from the files: the rules read the same text (fw-hubs-c5)
use crate::layers::registry;

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(crate_dir().join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

/// A hub's `mod.rs` as the compiler sees it: the file, then the lists `build.rs` writes from the
/// files of its directory (`pub mod` lines and the list macro).
fn hub_text(dir: &str) -> String {
    let generated = match dir {
        TRANSCRIPT => registry::modes_text(&crate_dir().join(dir)),
        CELLS => registry::cells_text(&crate_dir().join(dir)),
        _ => panic!("{dir} has no generated list"),
    }
    .unwrap_or_else(|e| panic!("{dir}: {e}"));
    registry::with_generated(&read(&format!("{dir}/mod.rs")), &generated)
}

fn exists(rel: &str) -> bool {
    crate_dir().join(rel).is_file()
}

/// The code lines of `text` (no `//` comments), with their trailing comment cut.
fn code(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .map(|line| line.split(" // ").next().unwrap_or(line).to_owned())
        .collect()
}

/// The entries of the list `list` (`macro_rules! <list>`) in `text`: the lines between
/// `$callback! {` and its closing brace, each without its trailing `;`.
fn entries(text: &str, list: &str) -> Vec<String> {
    let lines = code(text);
    let start = lines
        .iter()
        .position(|line| line.contains(&format!("macro_rules! {list}")))
        .unwrap_or_else(|| panic!("macro_rules! {list} is not there"));
    let open = lines[start..]
        .iter()
        .position(|line| line.contains("$callback! {"))
        .unwrap_or_else(|| panic!("{list} has no `$callback! {{`"))
        + start;
    lines[open + 1..]
        .iter()
        .take_while(|line| line.trim() != "}")
        .map(|line| line.trim().trim_end_matches(';').to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

/// The variants of `pub enum name` in `text`: the identifiers that start a line at the enum's own
/// nesting depth.
fn variants(text: &str, name: &str) -> Vec<String> {
    let lines = code(text);
    let start = lines
        .iter()
        .position(|line| line.contains(&format!("pub enum {name} ")))
        .unwrap_or_else(|| panic!("enum {name} is not there"));
    let mut depth = 0i32;
    let mut found = Vec::new();
    for (index, line) in lines[start..].iter().enumerate() {
        let trimmed = line.trim_start();
        if index > 0 && depth == 1 && trimmed.starts_with(|c: char| c.is_uppercase()) {
            let ident: String = trimmed
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            found.push(ident);
        }
        for c in line.chars() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
        }
        if index > 0 && depth <= 0 {
            break;
        }
    }
    found
}

fn lines_of(rel: &str) -> usize {
    read(rel).lines().count()
}

/// The sources of the UI crate (`src/`), but those of `skip`, as `(path, code lines)`.
fn ui_sources(skip: impl Fn(&str) -> bool) -> Vec<(String, Vec<String>)> {
    let mut files = Vec::new();
    collect(&crate_dir().join("src"), &mut files);
    files.sort();
    files
        .into_iter()
        .map(|path| {
            path.strip_prefix(crate_dir())
                .expect("inside the crate")
                .to_string_lossy()
                .replace('\\', "/")
        })
        .filter(|name| !skip(name))
        .map(|name| {
            let lines = code(&read(&name));
            (name, lines)
        })
        .collect()
}

fn collect(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read_dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn assert_clean(what: &str, fails: Vec<String>) {
    assert!(fails.is_empty(), "{what}:\n{}", fails.join("\n"));
}

// ---------------------------------------------------------------------------------------------
// Registry 2: open targets (`src/pages/session/open.rs`)

/// The body of `pub fn open` of open.rs: its match lines.
fn open_arms() -> Vec<String> {
    let lines = code(&read("src/pages/session/open.rs"));
    let start = lines
        .iter()
        .position(|line| line.starts_with("pub fn open<"))
        .expect("`pub fn open` of open.rs");
    let match_at = lines[start..]
        .iter()
        .position(|line| line.trim() == "match target {")
        .expect("`match target {` in open")
        + start;
    lines[match_at + 1..]
        .iter()
        .take_while(|line| line.trim() != "}")
        .cloned()
        .collect()
}

#[test]
fn every_target_has_one_line_in_open() {
    let targets = variants(&read("core/src/commands/dispatch.rs"), "Target");
    assert!(targets.len() >= 13, "core's Target has {targets:?}");
    let arms = open_arms();
    let mut fails = Vec::new();
    for target in &targets {
        if !arms
            .iter()
            .any(|arm| arm.contains(&format!("Target::{target}")))
        {
            fails.push(format!("Target::{target} has no line in open.rs"));
        }
    }
    // one line per arm: the owner's opener is called, nothing is built in the hub
    for arm in &arms {
        let arm = arm.trim();
        if !arm.contains("=>") || !(arm.ends_with(',') || arm.ends_with("=> {}")) {
            fails.push(format!(
                "open.rs: `{arm}` is not a one-line arm (`Target::X => owner::open(cx),`)"
            ));
        }
        if arm.contains('{') && !arm.ends_with("=> {}") && !arm.ends_with("=> {},") {
            fails.push(format!(
                "open.rs: `{arm}` has a body; the arm calls the owner's opener"
            ));
        }
    }
    assert_clean("the open targets", fails);
}

/// No stub of a screen lives in the hubs: a screen that is not built is its owner's `not_yet`
/// (`pager::open`, `agents::open_picker`, `select::open_presets`), a feature's is its own sheet.
#[test]
fn open_hubs_hold_no_stub() {
    let names = [
        "not_yet",
        "daemon_action",
        "presets_action",
        "action_subagents",
    ];
    let mut fails = Vec::new();
    for rel in ["src/pages/session/open.rs", "src/pages/session/actions.rs"] {
        for (index, line) in code(&read(rel)).iter().enumerate() {
            if names.iter().any(|name| line.contains(name)) {
                fails.push(format!("{rel}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    assert_clean("a stub in a hub of the open targets", fails);
}

/// A match on `Target` is the registry's: outside open.rs (and the slices, which have enums of
/// their own) no arm names a variant of core's `Target`.
#[test]
fn only_open_matches_on_target() {
    let targets = variants(&read("core/src/commands/dispatch.rs"), "Target");
    let mut fails = Vec::new();
    let files = ui_sources(|name| {
        name == "src/pages/session/open.rs"
            || name.starts_with("src/features/")
            || name.starts_with("src/sheets/select/")
    });
    for (name, lines) in files {
        for (index, line) in lines.iter().enumerate() {
            for target in &targets {
                let needle = format!("Target::{target}");
                let mut from = 0;
                while let Some(at) = line[from..].find(&needle) {
                    let end = from + at + needle.len();
                    let rest = line[end..].trim_start();
                    let rest = rest.trim_start_matches(['(', '_', ')']);
                    let word = line[..from + at].chars().next_back();
                    let own = word.is_some_and(|c| c.is_alphanumeric() || c == '_');
                    if !own && (rest.starts_with("=>") || rest.starts_with('|')) {
                        fails.push(format!("{name}:{}: {}", index + 1, line.trim()));
                    }
                    from = end;
                }
            }
        }
    }
    assert_clean("an arm on `Target` outside the registry (open.rs)", fails);
}

// ---------------------------------------------------------------------------------------------
// Registry 3: cells (`src/pages/session/cells/`, `cell_list!`) and the transcript's modes

const CELLS: &str = "src/pages/session/cells";

/// `(patterns, file)` of every entry of `cell_list!`.
fn cell_entries() -> Vec<(String, String)> {
    entries(&hub_text(CELLS), "cell_list")
        .iter()
        .map(|entry| {
            let (pattern, file) = entry
                .rsplit_once("=>")
                .unwrap_or_else(|| panic!("cell_list! entry `{entry}` is not `pattern => file`"));
            (pattern.trim().to_owned(), file.trim().to_owned())
        })
        .collect()
}

#[test]
fn cell_list_covers_every_item_with_a_view_file() {
    let list = cell_entries();
    let mut fails = Vec::new();
    // every kind of item is a pattern of some entry (the generated match is exhaustive, so this
    // is the registry's own record of it)
    let items = variants(&read("core/src/threads.rs"), "Item");
    assert!(items.len() >= 20, "core's Item has {items:?}");
    for item in &items {
        let named = list.iter().any(|(pattern, _)| {
            pattern
                .split('|')
                .any(|alt| alt.trim().starts_with(&format!("Item::{item}")))
        });
        if !named {
            fails.push(format!("Item::{item} is no pattern of cell_list!"));
        }
    }
    let module = hub_text(CELLS);
    let mut seen = BTreeSet::new();
    for (pattern, file) in &list {
        if pattern
            .split('|')
            .any(|alt| !alt.trim().starts_with("Item::"))
        {
            fails.push(format!(
                "cell_list!: `{pattern}` is not an `Item::` pattern"
            ));
        }
        if !seen.insert(file.clone()) {
            fails.push(format!(
                "cell_list!: `{file}` is on two lines (one line per file, patterns joined by `|`)"
            ));
        }
        let path = format!("{CELLS}/{file}.rs");
        if !exists(&path) && !exists(&format!("{CELLS}/{file}/mod.rs")) {
            fails.push(format!(
                "cell_list! names `{file}`, which is no file of {CELLS}"
            ));
            continue;
        }
        if !module
            .lines()
            .any(|line| line.trim() == format!("pub mod {file};"))
        {
            fails.push(format!(
                "`{file}` is not a `pub mod {file};` of cells/mod.rs"
            ));
        }
        let text = if exists(&path) {
            read(&path)
        } else {
            read(&format!("{CELLS}/{file}/mod.rs"))
        };
        if !text.contains("pub fn view(item: &Item, ") {
            fails.push(format!(
                "{file}: no `pub fn view(item: &Item, env, place) -> AnyWidget` (the entry the list's match calls)"
            ));
        }
    }
    assert_clean("the cell list", fails);
}

/// dispatch.rs is the raw-mode step and the generated match: no arm of its own for a kind of
/// item, and its size only falls.
#[test]
fn dispatch_holds_no_item_arm() {
    let lines = code(&read(&format!("{CELLS}/dispatch.rs")));
    let named: Vec<String> = lines
        .iter()
        .filter(|line| line.contains("Item::"))
        .map(|line| line.trim().to_owned())
        .collect();
    // the only kind the dispatcher knows is the user's prompt, for the blank row it does not get
    // when it joins the one above (raw or not)
    assert!(
        named.len() <= 1 && named.iter().all(|line| line.contains("Item::User(_)")),
        "cells/dispatch.rs names the kinds of item {named:?}: a cell is a file and a line of cell_list!"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("super::cell_list!(built);")),
        "cells/dispatch.rs generates its match from cell_list!"
    );
}

const TRANSCRIPT: &str = "src/pages/session/transcript";

#[test]
fn mode_list_names_a_mode_file_each() {
    let text = hub_text(TRANSCRIPT);
    let list = entries(&text, "mode_list");
    assert!(!list.is_empty(), "mode_list! has no entry");
    let mut fails = Vec::new();
    let mut names = BTreeSet::new();
    for file in &list {
        let path = format!("{TRANSCRIPT}/{file}.rs");
        if !exists(&path) {
            fails.push(format!("mode_list! names `{file}`, {path} is not a file"));
            continue;
        }
        if !text.lines().any(|line| {
            line.trim() == format!("pub mod {file};") || line.trim() == format!("mod {file};")
        }) {
            fails.push(format!("{path} is no module of transcript/mod.rs"));
        }
        let source = read(&path);
        if !source.contains("pub struct Mode;") {
            fails.push(format!("{path} has no `pub struct Mode;`"));
        }
        if !source.contains("impl TranscriptMode for Mode") {
            fails.push(format!("{path} has no `impl TranscriptMode for Mode`"));
        }
        let name = code(&source)
            .into_iter()
            .find(|line| line.contains("const NAME: &'static str"))
            .map(|line| line.trim().to_owned());
        match name {
            Some(name) if !names.insert(name.clone()) => {
                fails.push(format!("{path}: `{name}` is the name of another mode too"));
            }
            Some(_) => {}
            None => fails.push(format!("{path} has no `const NAME`")),
        }
    }
    assert_clean("the transcript's mode list", fails);
}

/// The debug menu's entries of the transcript are the modes': `transcript/mod.rs` keeps no
/// fixture of a mode.
#[test]
fn transcript_mod_keeps_no_mode() {
    let text = hub_text(TRANSCRIPT);
    let mut fails = Vec::new();
    for banned in ["DebugEntry::new", "fixture", "fn pager_", "fn sheet_"] {
        if code(&text).iter().any(|line| line.contains(banned)) {
            fails.push(format!(
                "{TRANSCRIPT}/mod.rs holds `{banned}`: a mode's fixture is its file's"
            ));
        }
    }
    assert_clean("the transcript's hub", fails);
}

// ---------------------------------------------------------------------------------------------
// The doors of a feature: `FeatureView::cell`, `actions`

#[test]
fn feature_view_has_the_cell_and_actions_doors() {
    let text = read("src/features/mod.rs");
    let mut fails = Vec::new();
    for needle in [
        "fn cell(_note: &Self::Note) -> Option<AnyWidget>",
        "fn actions() -> Vec<FeatureAction>",
        "feature_list!(view_cells);",
        "feature_list!(view_actions);",
        "pub fn run_action(",
    ] {
        if !text.contains(needle) {
            fails.push(format!("src/features/mod.rs lacks `{needle}`"));
        }
    }
    // the doors are reached: a note of a feature draws through `cell`, a key of a feature runs
    // through `run_action`
    if !read(&format!("{CELLS}/note.rs")).contains("crate::features::cell(") {
        fails.push(format!(
            "{CELLS}/note.rs does not ask `features::cell` for a feature's note"
        ));
    }
    if !read("src/pages/session/chat_keys.rs").contains("features::run_action(") {
        fails.push(
            "src/pages/session/chat_keys.rs does not run a feature's key through `features::run_action`"
                .to_owned(),
        );
    }
    assert_clean("the feature view's doors", fails);
}

// ---------------------------------------------------------------------------------------------
// The lists are the files' (fw-hubs-c5): no hand line of a list, no cell file without its head

/// The hubs take their list from `build.rs` (`include!`), so a slice, action, mode or cell
/// is a file and two branches that each add one do not meet on a line.
#[test]
fn the_lists_are_generated_from_the_files() {
    let mut fails = Vec::new();
    for (hub, include, list) in [
        (TRANSCRIPT, "/transcript.rs", "mode_list"),
        (CELLS, "/cells.rs", "cell_list"),
    ] {
        let text = read(&format!("{hub}/mod.rs"));
        if !text.contains(&format!(
            "include!(concat!(env!(\"OUT_DIR\"), \"{include}\"));"
        )) {
            fails.push(format!(
                "{hub}/mod.rs does not include `{include}` of build.rs"
            ));
        }
        if text.contains(&format!("macro_rules! {list}")) {
            fails.push(format!("{hub}/mod.rs writes `{list}!` by hand"));
        }
    }
    let text = read("src/features/mod.rs");
    if !text.contains("include!(concat!(env!(\"OUT_DIR\"), \"/features.rs\"));") {
        fails.push("src/features/mod.rs does not include `/features.rs` of build.rs".to_owned());
    }
    if text.contains("macro_rules! sheet_list") {
        fails.push("src/features/mod.rs writes `sheet_list!` by hand".to_owned());
    }
    assert_clean("a registration list written by hand", fails);
}

/// A file of cells/ that has the cell entry (`pub fn view(item: &Item, ..`) has its `// cell:` head
/// line, or `build.rs` never lists it and the match over `Item` does not compile.
#[test]
fn every_cell_view_has_its_head_line() {
    let mut fails = Vec::new();
    let dir = crate_dir().join(CELLS);
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("cells/")
        .flatten()
        .map(|entry| entry.path())
        .collect();
    files.sort();
    for path in files {
        let file = if path.is_dir() {
            path.join("mod.rs")
        } else {
            path.clone()
        };
        if !file.is_file() || file.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&file).expect("a cell file");
        let has_view = text.contains("pub fn view(item: &Item, ");
        let head = registry::cell_pattern(&text);
        if has_view
            && head.is_none()
            && file
                .file_name()
                .is_some_and(|n| n != "mod.rs" || path.is_dir())
        {
            fails.push(format!(
                "{}: `pub fn view(item: &Item, ..)` without a `{}<Item pattern>` line in its first lines",
                file.display(),
                registry::CELL_MARKER
            ));
        }
        if let Some(pattern) = head {
            if !has_view {
                fails.push(format!(
                    "{}: `// cell: {pattern}` but no `pub fn view(item: &Item, ..)`",
                    file.display()
                ));
            }
            if pattern
                .split('|')
                .any(|alt| !alt.trim().starts_with("Item::"))
            {
                fails.push(format!(
                    "{}: `{pattern}` is not an `Item::` pattern",
                    file.display()
                ));
            }
        }
    }
    assert_clean("the cells' head lines", fails);
}

// ---------------------------------------------------------------------------------------------
// The hubs' size: the line counts only fall (the number is what the file has after the registry
// took its cases out; lower the constant when a hub shrinks further)

const HUBS: &[(&str, usize)] = &[
    ("src/pages/session/open.rs", 78),
    ("src/pages/session/actions.rs", 468),
    ("src/pages/session/cells/dispatch.rs", 93),
    ("src/pages/session/transcript/mod.rs", 108),
    ("src/pages/session/session_page.rs", 252),
    ("src/pages/session/page_actions.rs", 442),
    ("src/pages/session/bottom_pane.rs", 635),
    ("src/pages/session/composer_slot.rs", 655),
];

#[test]
fn hubs_only_shrink() {
    let mut fails = Vec::new();
    for (rel, budget) in HUBS {
        let current = lines_of(rel);
        if current > *budget {
            fails.push(format!(
                "{rel}: {current} lines > the budget {budget}; what the hub gained is a file of a registry (cells/, transcript/<mode>.rs, a slice's opener)"
            ));
        }
    }
    assert_clean("a hub grew", fails);
}

// ---------------------------------------------------------------------------------------------
// The page's keys: one intent type and one `Action` per key action (Flutter's `Intent`/`Action`),
// never an enum of actions with a `match` that runs them

/// The enums of the page's intents (`Scroll`, `Banner`) are matched in the action that does the
/// intent (`page_actions.rs`) and nowhere else.
const INTENT_ENUMS: &[(&str, &str)] = &[
    ("Scroll", "src/pages/session/page_actions.rs"),
    ("Banner", "src/pages/session/page_actions.rs"),
];

#[test]
fn a_key_action_is_matched_only_in_its_own_action() {
    let mut fails = Vec::new();
    for (name, lines) in ui_sources(|name| !name.starts_with("src/pages/session/")) {
        for (index, line) in lines.iter().enumerate() {
            let at = format!("{name}:{}: {}", index + 1, line.trim());
            // the removed dispatcher: one intent for every key action, run by a match
            if line.contains("ChatKey") {
                fails.push(format!(
                    "{at}: `ChatKey`/`ChatKeyIntent` is gone: one intent type per action"
                ));
            }
            for (enum_name, home) in INTENT_ENUMS {
                let needle = format!("{enum_name}::");
                for (found, _) in line.match_indices(&needle) {
                    let rest = line[found + needle.len()..].trim_start_matches(|c: char| {
                        c.is_alphanumeric()
                            || c == '_'
                            || c == '('
                            || c == ')'
                            || c == ' '
                            || c == ','
                    });
                    if name != *home && (rest.starts_with("=>") || rest.starts_with('|')) {
                        fails.push(format!("{at}: an arm on `{enum_name}` outside {home}"));
                    }
                }
            }
        }
    }
    for (name, lines) in ui_sources(|name| !name.starts_with("src/")) {
        for (index, line) in lines.iter().enumerate() {
            if line.trim_start().starts_with("pub enum ") && line.contains("Intent ") {
                fails.push(format!(
                    "{name}:{}: an intent is a struct of its own, not a variant of an enum",
                    index + 1
                ));
            }
        }
    }
    assert_clean("a key action matched outside its own action", fails);
}

/// The text of every `callback_with(..)`, `CallbackAction::new(..)` and `.action(..)` call of
/// `code` (what an `Actions` handler or a callback is made of), argument parentheses balanced.
fn callback_regions(code: &str) -> Vec<(usize, &str)> {
    let mut regions = Vec::new();
    for opener in ["callback_with", "CallbackAction::new(", ".action("] {
        for (at, _) in code.match_indices(opener) {
            let Some(open) = code[at..].find('(').map(|i| at + i) else {
                continue;
            };
            let mut depth = 0usize;
            for (i, c) in code[open..].char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            regions.push((open, &code[open..open + i]));
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    regions
}

/// An arm on a variant of an enum named `*Key` or `*Intent` (`LockKey::New =>`, `A | B =>`).
fn key_arm(region: &str) -> Option<String> {
    for (found, _) in region.match_indices("::") {
        let name: String = region[..found]
            .chars()
            .rev()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if !(name.ends_with("Key") || name.ends_with("Intent")) || name == "Key" {
            continue;
        }
        let rest = region[found + 2..]
            .trim_start_matches(|c: char| c.is_alphanumeric() || " _(),|&.".contains(c));
        if rest.starts_with("=>") {
            return Some(name);
        }
    }
    None
}

/// What an `Actions` handler or a callback does is its own: a `match` over an enum named
/// `*Key` or `*Intent` inside one is a dispatcher (one intent for every action, run by a match),
/// whatever the enum is called. Structural: found by where the arm stands, not by a list of
/// names.
#[test]
fn no_callback_of_the_session_matches_an_intent_or_key_enum() {
    let mut fails = Vec::new();
    for (name, lines) in ui_sources(|name| !name.starts_with("src/pages/session/")) {
        let code = lines.join("\n");
        for (open, region) in callback_regions(&code) {
            if let Some(enum_name) = key_arm(region) {
                let line = code[..open].matches('\n').count() + 1;
                fails.push(format!(
                    "{name}:~{line}: a callback matches on `{enum_name}`: one intent type per action"
                ));
            }
        }
    }
    assert_clean("a callback is a dispatcher", fails);
}

#[test]
fn the_callback_rule_sees_a_dispatcher_and_passes_a_plain_callback() {
    let bad = "fn f(cx: &mut Cx) { cx.callback_with(move |s, i: FooIntent, cx| match i.0 { FooKey::A | FooKey::B => go(), _ => {} }); }";
    let plain = "fn f(cx: &mut Cx) { cx.callback_with(move |s, i: FooIntent, cx| { go(i.0) }); match x { LockKey::A => 1 } }";
    let seen = |code: &str| {
        callback_regions(code)
            .iter()
            .any(|(_, r)| key_arm(r).is_some())
    };
    assert!(seen(bad));
    assert!(!seen(plain));
}
