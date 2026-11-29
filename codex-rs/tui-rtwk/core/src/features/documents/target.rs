//! File and web destinations in conversation Markdown, before any backend work (oracle
//! `markdown_render/local_links.rs` `sidebar_file_link`, `FileLink`, `SourceLocation`).

use std::path::Path;

use crate::commands::resolve_directory;
use crate::data::links::web_destination;
use crate::threads::citations::{colon_location_suffix, normalize, percent_decode, target};

/// A position a link names: one-based line and column.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Location {
    pub line: usize,
    pub column: usize,
}

/// A file a link names, as written (relative, absolute, or from a `file://` URL).
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct File {
    pub path: String,
    pub location: Option<Location>,
}

impl File {
    /// `sidebar_file_link`: the file of a Markdown link destination, or none for a destination
    /// that is not a file this reader opens (another host, a query, a URI scheme, a folder, a
    /// home path, a fragment that is no location).
    pub fn parse(destination: &str) -> Option<Self> {
        if destination.len() > 8 * 1024
            || destination.contains('?')
            || destination.chars().any(char::is_control)
            || (destination.starts_with("file://") && url::Url::parse(destination).ok()?.has_host())
        {
            return None;
        }
        let (path, location) = split(destination)?;
        let readable = !path.is_empty()
            && path.len() <= 4096
            && !path.ends_with('/')
            && !path.starts_with(['~', '\\'])
            && !path.starts_with("//")
            && !path.chars().any(char::is_control)
            && (path.starts_with('/') || url::Url::parse(&path).is_err());
        readable.then_some(Self { path, location })
    }

    /// A file the server itself named (a patch's path, a generated image): a literal path, with
    /// no Markdown URL syntax, so a name such as `README:22` stays what it is.
    pub fn literal(path: &str) -> Option<Self> {
        let readable = !path.is_empty()
            && path.len() <= 4096
            && !path.ends_with('/')
            && !path.starts_with(['~', '\\'])
            && !path.starts_with("//")
            && !path.chars().any(char::is_control);
        readable.then(|| Self {
            path: path.to_owned(),
            location: None,
        })
    }

    /// The absolute path of the file under the workspace `cwd` of the thread, `.` and `..`
    /// folded away; none for a workspace or a path that names no file on a POSIX host.
    pub fn resolve(&self, cwd: &str) -> Option<String> {
        absolute(&self.path, cwd)
    }

    /// The name the tab shows.
    pub fn name(path: &str) -> &str {
        path.rsplit_once('/').map_or(path, |(_, name)| name)
    }

    /// An image the reader draws: no location asked and a name of a supported picture.
    pub fn is_image(&self) -> bool {
        self.location.is_none() && supports_image(&self.path)
    }
}

/// `path` under `cwd` as one absolute POSIX path.
pub fn absolute(path: &str, cwd: &str) -> Option<String> {
    if !cwd.starts_with('/') || cwd.starts_with("//") || cwd.chars().any(char::is_control) {
        return None;
    }
    let resolved = resolve_directory(path, cwd, None);
    if resolved.starts_with("//") {
        return None;
    }
    Path::new(&resolved).file_name()?;
    Some(resolved)
}

/// Whether a file name is one of the pictures the reader draws (oracle
/// `sidebar_image::supports_path`).
pub fn supports_image(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, extension)| {
        ["png", "jpg", "jpeg", "gif", "webp"]
            .iter()
            .any(|supported| extension.eq_ignore_ascii_case(supported))
    })
}

/// Whether a file is Markdown, drawn as a document and not as source (oracle
/// `markdown_render::is_markdown_file`).
pub fn is_markdown(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, extension)| {
        extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
    })
}

/// What a link of the transcript opens.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Destination {
    File(File),
    Web(String),
}

impl Destination {
    pub fn parse(link: &str) -> Option<Self> {
        web_destination(link)
            .map(Self::Web)
            .or_else(|| File::parse(link).map(Self::File))
    }
}

/// The path text of a destination and the position it names (oracle `parse_local_link_target`).
fn split(destination: &str) -> Option<(String, Option<Location>)> {
    if destination.starts_with("file://") {
        let (url, fragment) = destination
            .split_once('#')
            .map_or((destination, None), |(url, fragment)| (url, Some(fragment)));
        let path = normalize(&target(url)?);
        let location = match fragment {
            Some(fragment) => Some(hash_location(fragment)?),
            None => None,
        };
        return Some((path, location));
    }
    let mut path = destination;
    let mut location = None;
    // `#L..` wins when both forms are present, so `path#L10` is not a path ending in `:10`.
    if let Some((candidate, fragment)) = destination.rsplit_once('#') {
        location = Some(hash_location(fragment)?);
        path = candidate;
    }
    if location.is_none()
        && let Some(suffix) = colon_location_suffix(path)
    {
        path = &path[..path.len() - suffix.len()];
        location = colon_location(suffix);
    }
    Some((normalize(&percent_decode(path)), location))
}

/// `L12`, `L12C3`, `L12C3-L14C9`: the first position. Any other fragment is no location.
fn hash_location(fragment: &str) -> Option<Location> {
    let (start, end) = match fragment.split_once('-') {
        Some((start, end)) => (start, Some(end)),
        None => (fragment, None),
    };
    let first = hash_point(start)?;
    if let Some(end) = end {
        hash_point(end)?;
    }
    Some(first)
}

fn hash_point(text: &str) -> Option<Location> {
    let rest = text.strip_prefix('L')?;
    let (line, column) = match rest.split_once('C') {
        Some((line, column)) => (line, Some(column)),
        None => (rest, None),
    };
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(line) || column.is_some_and(|column| !digits(column)) {
        return None;
    }
    Some(Location {
        line: line.parse::<usize>().ok()?.max(1),
        column: column
            .map_or(Some(1), |column| column.parse::<usize>().ok())?
            .max(1),
    })
}

/// `:12`, `:12:3`, `:12:3-14:9`: the first position.
fn colon_location(suffix: &str) -> Option<Location> {
    let start = suffix.strip_prefix(':')?.split(['-', '–']).next()?;
    let (line, column) = start.split_once(':').unwrap_or((start, "1"));
    Some(Location {
        line: line.parse::<usize>().ok()?.max(1),
        column: column.parse::<usize>().ok()?.max(1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_targets_keep_encoded_names_and_the_first_location() {
        let file = File::parse("file:///workspace/a%20b.md#L12C5-L13C7")
            .unwrap_or_else(|| panic!("file destination"));
        assert_eq!(file.path, "/workspace/a b.md");
        assert_eq!(
            file.location,
            Some(Location {
                line: 12,
                column: 5
            })
        );
        let file =
            File::parse("./docs/../README.md:6").unwrap_or_else(|| panic!("relative destination"));
        assert_eq!(
            file.resolve("/workspace").as_deref(),
            Some("/workspace/README.md")
        );
        assert_eq!(file.location, Some(Location { line: 6, column: 1 }));
        let file = File::literal("README:22").unwrap_or_else(|| panic!("literal citation"));
        assert_eq!(file.path, "README:22");
        assert_eq!(file.location, None);
    }

    #[test]
    fn document_targets_reject_unsupported_host_and_path_forms() {
        for destination in [
            "file://another-host/a",
            "C:/a",
            "~/a",
            "//elsewhere/a",
            "/foo/",
            "notes.md#misleading",
            "notes.md?query",
            "notes%00.md",
            "javascript:bad",
        ] {
            assert!(File::parse(destination).is_none(), "{destination:?}");
        }
        assert!(matches!(
            Destination::parse("https://example.org/page#part"),
            Some(Destination::Web(_))
        ));
    }

    #[test]
    fn pictures_and_documents_are_told_by_their_names() {
        assert!(supports_image("/w/figure.PNG"));
        assert!(!supports_image("/w/figure"));
        assert!(is_markdown("/w/guide.md"));
        assert!(!is_markdown("/w/lib.rs"));
        let picture = File::parse("./figure.png").unwrap_or_else(|| panic!("picture"));
        assert!(picture.is_image());
        let located = File::parse("./figure.png:3").unwrap_or_else(|| panic!("located"));
        assert!(!located.is_image());
        assert_eq!(File::name("/w/src/lib.rs"), "lib.rs");
    }
}
