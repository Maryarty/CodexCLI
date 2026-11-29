//! The words of the document reader (oracle `sidebar_document.rs`, `open_error.rs`,
//! `sidebar_chooser.rs`).

pub(crate) const OPENING: &str = "Opening…";
pub(crate) const NOT_FOUND: &str = "File not found";
pub(crate) const NOT_FOUND_HINT: &str = "This file may have moved since the link was added.";
pub(crate) const DENIED: &str = "Permission denied";
pub(crate) const DENIED_HINT: &str = "Check your read access, then reopen the link.";
pub(crate) const NO_WORKSPACE: &str = "File previews require a workspace on the app-server host";
pub(crate) const WINDOWS_HOST: &str = "File previews on Windows hosts are unavailable";
pub(crate) const NO_HOST_PATH: &str = "File previews require a path on the app-server host";
pub(crate) const CHANGED: &str = "Workspace changed. Reopen the file to try again.";
pub(crate) const CONNECTION: &str = "Connection changed. Reopen this file to try again.";
pub(crate) const MISMATCH: &str = "The server answered another request.";
pub(crate) const NOT_UTF8: &str = "Not a UTF-8 text file";
pub(crate) const NOT_TEXT: &str = "Not a text file";
pub(crate) const COULD_NOT_OPEN: &str = "Could not open file";
/// The hint row under a document that read. The oracle's also names find, link and select: those
/// are not ported (docs/rtwk-port/rtwk-gaps.md, "Document reader"), so the row does not name them.
pub(crate) const HINT_READ: &str = "↑/↓ read · Esc close";
pub(crate) const HINT_FAILED: &str = "esc close";
pub(crate) const HINT_IMAGE: &str = "←/→ tabs · Esc close";
pub(crate) const FILES: &str = "Files";
pub(crate) const MARKDOWN_FILES: &str = "Markdown files";
/// The folder of a file at the top of the workspace.
pub(crate) const PROJECT_ROOT: &str = "Project root";
pub(crate) const SOURCE_LIMIT_BYTES: &str = "Source preview limit is 1 MiB";
pub(crate) const SOURCE_LIMIT_LINES: &str = "Source preview limit is 10000 lines";

/// The folder a file is in, under its name (oracle `open_error::lines`).
pub(crate) fn in_folder(directory: &str) -> String {
    format!("in {directory}/")
}

/// The text of a file row of the chooser (oracle `sidebar_chooser`: a dot, the name, then the folder).
pub(crate) fn file_row(name: &str, folder: &str) -> String {
    format!("· {name}  {folder}")
}

/// The heading over the files of the chooser, with how many there are.
pub(crate) fn files_heading(group: &str, total: usize) -> String {
    format!("{group}  {total}")
}
