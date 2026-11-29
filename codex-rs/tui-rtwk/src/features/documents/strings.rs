//! The words of the document reader (oracle `sidebar_document.rs`, `open_error.rs`,
//! `sidebar_chooser.rs`).

pub(crate) const OPENING: &str = "Opening…";
pub(crate) const NOT_FOUND: &str = "File not found";
pub(crate) const NOT_FOUND_HINT: &str = "This file may have moved since the link was added.";
pub(crate) const DENIED: &str = "Permission denied";
pub(crate) const DENIED_HINT: &str = "Check your read access, then reopen the link.";
pub(crate) const COULD_NOT_OPEN: &str = "Could not open file";
pub(crate) const CLOSE_HINT: &str = "Esc close";
pub(crate) const FILES: &str = "Files";
pub(crate) const SOURCE_LIMIT_BYTES: &str = "Source preview limit is 1 MiB";
pub(crate) const SOURCE_LIMIT_LINES: &str = "Source preview limit is 10000 lines";

/// The text of a file row of the chooser.
pub(crate) fn file_row(name: &str, folder: &str) -> String {
    if folder.is_empty() {
        format!("{FILES} · {name}")
    } else {
        format!("{FILES} · {name}  {folder}")
    }
}
