//! The file reader of the side dock (oracle `app/sidebar_document.rs`, `sidebar_files.rs`): the
//! feature's UI half. The reading is the core feature's (`codex_tui_core::features::documents`);
//! what a read draws is `reader`, the document tab the side dock holds. Here: the files a
//! conversation names, in the order it names them.

use std::collections::HashSet;

use codex_tui_core::features::documents::{Documents, absolute};
use codex_tui_core::features::{Feature, FeatureStates};
use codex_tui_core::threads::{Item, ThreadModel};
use rtwk::layout::SizedBox;
use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Cx, State};

pub(crate) use codex_tui_core::features::documents::{Fail, File, Load, Source};

use super::FeatureView;
use crate::pages::session::strings::Strings;
use crate::widgets::interest::Interest;

pub(crate) mod reader;
pub(crate) mod strings;

impl FeatureView for Documents {
    fn note_words(note: &<Documents as Feature>::Note, _: &Strings) -> String {
        note.absurd()
    }
}

/// Nothing to draw: for as long as it is mounted, the feature reads `source`. The dock holds
/// one for each open tab, so a tab that is not shown keeps the file it loaded.
pub(crate) fn watch(source: Source) -> AnyWidget {
    Interest::new(source, SizedBox::shrink()).into()
}

/// Whether the read of `source` ended in a failure: opened again, it is read from the start.
pub(crate) fn failed<S: State>(cx: &mut Cx<'_, S>, source: &Source) -> bool {
    matches!(
        read::<FeatureStates, _>(cx).documents.load(source),
        Load::Failed { .. }
    )
}

/// What the reader of `source` has now.
pub(crate) fn load<S>(cx: &mut Cx<'_, S>, source: &Source) -> Load {
    let source = source.clone();
    select::<FeatureStates, Load, _>(cx, move |features| features.documents.load(&source).clone())
}

/// The files of one conversation as its transcript names them, first mention first, none twice:
/// the pictures it viewed and generated, the files its patches changed and the files its
/// answers link to.
pub(crate) fn inventory(thread: &ThreadModel, cwd: &str) -> Vec<File> {
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    let mut add = |file: Option<File>| {
        let Some(file) = file else { return };
        let key = absolute(&file.path, cwd).unwrap_or_else(|| file.path.clone());
        if seen.insert(key) {
            files.push(file);
        }
    };
    for (_, item) in thread.transcript().iter() {
        match item {
            Item::ImageView { path, .. } => add(File::literal(path)),
            Item::Generated(image) if !image.failed => {
                add(image.saved_path.as_deref().and_then(File::literal));
            }
            Item::Patch(patch) => {
                for change in &patch.changes {
                    use codex_tui_core::threads::PatchKind;
                    match &change.kind {
                        PatchKind::Delete => {}
                        PatchKind::Update {
                            move_path: Some(moved),
                        } => add(File::literal(moved)),
                        _ => add(File::literal(&change.path)),
                    }
                }
            }
            Item::Agent { text, .. } => {
                for destination in link_destinations(text) {
                    add(File::parse(&destination));
                }
            }
            _ => {}
        }
    }
    files
}

/// The row of `file` in the chooser: its name, and the folder it is in.
pub(crate) fn file_label(file: &File) -> String {
    let name = File::name(&file.path);
    let folder = file
        .path
        .strip_suffix(name)
        .unwrap_or_default()
        .trim_end_matches('/');
    strings::file_row(name, folder)
}

/// The destinations of the inline links `[label](destination)` in Markdown `text`, outside
/// fenced code and code spans, in order.
fn link_destinations(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut code = false;
        let mut rest = line;
        while let Some(at) = rest.find(['`', ']']) {
            let after = &rest[at..];
            if let Some(stripped) = after.strip_prefix('`') {
                code = !code;
                rest = stripped;
                continue;
            }
            rest = &after[1..];
            if code {
                continue;
            }
            let Some(inner) = rest.strip_prefix('(') else {
                continue;
            };
            let mut depth = 1usize;
            let mut end = None;
            for (index, ch) in inner.char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(index);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(end) = end {
                let destination = inner[..end].trim();
                let destination = destination
                    .split_once(" \"")
                    .map_or(destination, |(path, _)| path);
                let destination = destination
                    .strip_prefix('<')
                    .and_then(|inner| inner.strip_suffix('>'))
                    .unwrap_or(destination);
                if !destination.is_empty() {
                    found.push(destination.to_owned());
                }
                rest = &inner[end + 1..];
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::link_destinations;

    #[test]
    fn links_are_read_in_order_outside_code() {
        let text = "See [a](src/a.rs:3) and `[no](x.rs)`.\n```\n[no](y.rs)\n```\n[b](<./b c.md> \"t\") [w](https://e.org/x_(y))";
        assert_eq!(
            link_destinations(text),
            ["src/a.rs:3", "./b c.md", "https://e.org/x_(y)"]
        );
    }
}
