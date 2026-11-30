//! The composer's pure rules, with no rtwk: what a draft may hold, the shell line, the popup
//! trigger, paste cleaning, mention sources and the clipboard and restriction vocabularies. The
//! view is `src/pages/session/composer/`. A plain module: the composer has no model of its own
//! (its draft is the widget's), so it is no entry of `screen_list!`.

pub mod clipboard;
pub mod mentions;
pub mod restricted;

pub use crate::kit::paste::{
    LARGE_PASTE_CHAR_THRESHOLD, blockquote_paste, large_paste, sanitize_paste,
};

/// The longest message the backend takes, in characters
/// (`MAX_USER_INPUT_TEXT_CHARS`, `chat_composer.rs`).
pub const MAX_INPUT_CHARS: usize = codex_protocol::user_input::MAX_USER_INPUT_TEXT_CHARS;

/// The size of a message over the limit, or none for one the backend takes
/// (`prepare_submission_text`: Enter refuses it and keeps the draft).
pub fn too_large(text: &str) -> Option<usize> {
    let chars = text.chars().count();
    (chars > MAX_INPUT_CHARS).then_some(chars)
}

/// What a line submitted from a draft in shell mode asks of the shell
/// (`submit_shell_command`, `chatwidget/input_submission.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellLine {
    /// Nothing after the `!`: the help line (`Prefix a command with ! to run it locally`).
    Help,
    /// The command to run, trimmed.
    Run(String),
}

/// The shell command of `line` when the draft is in shell mode (the user
/// typed or recalled the `!`). A line that merely starts with `!` (a large
/// paste whose payload does, `hidden_shell_paste_submits_literal_prompt`)
/// is a prompt for the model, whole.
pub fn shell_line(line: &str, shell_mode: bool) -> Option<ShellLine> {
    let command = line.strip_prefix('!').filter(|_| shell_mode)?.trim();
    Some(if command.is_empty() {
        ShellLine::Help
    } else {
        ShellLine::Run(command.to_string())
    })
}

/// What the text before the caret asks a popup for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub kind: TriggerKind,
    /// Byte index of the sigil in the text.
    pub start: usize,
    /// What is typed after the sigil.
    pub query: String,
}

/// Which popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerKind {
    /// `/` at the start of the text: the commands.
    Slash,
    /// `$` at the start of a word: skills.
    Skill,
    /// `@` at the start of a word: files and plugins.
    Mention,
}

/// The popup the text before the caret asks for, if any: a `/` command name
/// not yet followed by a blank (`slash_input.rs`), or a word that starts with
/// `$` or `@`. A blank after the word closes the popup.
pub fn trigger(before_caret: &str) -> Option<Trigger> {
    if let Some(query) = before_caret.strip_prefix('/')
        && !query.contains(char::is_whitespace)
    {
        return Some(Trigger {
            kind: TriggerKind::Slash,
            start: 0,
            query: query.to_string(),
        });
    }
    let start = before_caret.rfind(char::is_whitespace).map_or(0, |at| {
        at + before_caret[at..].chars().next().map_or(1, char::len_utf8)
    });
    let word = &before_caret[start..];
    let kind = match word.chars().next()? {
        '$' => TriggerKind::Skill,
        '@' => TriggerKind::Mention,
        _ => return None,
    };
    Some(Trigger {
        kind,
        start,
        query: word[1..].to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::{MAX_INPUT_CHARS, ShellLine, sanitize_paste, shell_line, too_large};

    #[test]
    fn a_message_over_the_limit_is_too_large_by_its_characters() {
        assert_eq!(too_large(&"x".repeat(MAX_INPUT_CHARS)), None);
        assert_eq!(
            too_large(&"x".repeat(MAX_INPUT_CHARS + 1)),
            Some(MAX_INPUT_CHARS + 1)
        );
        // characters, not bytes
        assert_eq!(too_large(&"é".repeat(MAX_INPUT_CHARS)), None);
    }

    #[test]
    fn only_a_draft_in_shell_mode_runs_a_bang_line() {
        assert_eq!(
            shell_line("!  ls -la ", true),
            Some(ShellLine::Run("ls -la".into()))
        );
        assert_eq!(shell_line("!   ", true), Some(ShellLine::Help));
        // a paste whose payload starts with `!` is a literal prompt
        assert_eq!(shell_line("!echo xxx", false), None);
        assert_eq!(shell_line("ls", true), None);
    }

    #[test]
    fn sanitize_paste_removes_control_sequences_keeping_tabs_and_newlines() {
        for (pasted, expected) in [
            ("clean\ttext\n", "clean\ttext\n"),
            ("\x07before", "before"),
            ("\x1b[31mbefore", "before"),
            ("before\x1b[31", "before"),
            ("\x07[31m", "[31m"),
            ("\x07", ""),
            ("before\x1b[31mafter\x07", "beforeafter"),
            ("é\u{85}中", "é中"),
            ("before\x1bafter", "beforeafter"),
            ("a\r\nb\rc", "a\nb\nc"),
            (
                "_count_r\x1b[13;2:3uows\tindent\n\0two\u{7f}",
                "_count_rows\tindent\ntwo",
            ),
        ] {
            assert_eq!(sanitize_paste(pasted), expected, "{pasted:?}");
        }
    }
}
