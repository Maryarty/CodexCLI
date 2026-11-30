//! The transcript's plain vocabulary, with no rtwk: the document of a static pager and the
//! `/diff` git step machine. The view is `src/pages/session/transcript/`. A plain module: the
//! transcript's own state is the thread's (`ThreadModel`) and the widgets', so it is no entry of
//! `screen_list!`.

pub mod diff;

/// What a static pager offers besides closing (oracle `pager_overlay.rs`
/// `PagerAction`): the key and label are the view's, the effect is the
/// opener's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagerAction {
    /// Enter: "Edit configuration" (provider details).
    EditConfiguration,
}

/// The document of a static pager (oracle `StaticOverlay`): a title and the
/// text of a program, with its ANSI escapes, one line per `\n`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PagerDoc {
    pub title: String,
    pub text: String,
    pub action: Option<PagerAction>,
}
