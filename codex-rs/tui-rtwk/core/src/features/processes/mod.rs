//! `/ps` as a feature slice (ADR-012; oracle `chatwidget.rs` `add_ps_output`,
//! `history_cell/exec.rs` `new_unified_exec_processes_output`): the background terminals of the
//! thread in use, said as one note of its transcript. The thread keeps them
//! (`threads::processes`: the commands that run as unified-exec sessions, the last lines each
//! printed); this feature reads them at the moment of the command, so the cell is a snapshot, as
//! the oracle's is. The cell's layout (the first 16 processes, a command cut to 80 graphemes and
//! to the width, the `... and N more running` line) and its words are the UI's
//! (`src/features/processes/`). `/stop` stays the thread's own intent.

use super::{AppCx, Slash, ThreadView};
use crate::commands::SlashCommand;
use crate::threads::Terminal;

/// The marker type of the feature.
pub struct Processes;

/// The thread's background terminals (unified-exec sessions still running), oldest first.
pub fn terminals<'a>(thread: ThreadView<'a>) -> &'a [Terminal] {
    thread.core().terminals()
}

/// What `/ps` says in the transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The terminals that ran when the command was typed, oldest first; none is
    /// `No background terminals running.`
    pub terminals: Vec<Terminal>,
}

feature! {
    impl Feature for Processes {
        const NAME: &'static str = "processes";
        const RUNS: &'static [SlashCommand] = &[SlashCommand::Ps];
        type Note = Note;
        {
            /// `/ps`, typed in the thread `slash.source` (none before the session has started:
            /// no terminals). A verb, no sheet: the queue goes on past it, as the oracle's does.
            fn slash(_state: &mut (), slash: Slash, cx: &mut AppCx<'_>) {
                let source = slash.source;
                let terminals = source
                    .as_ref()
                    .and_then(|id| cx.view().thread(id))
                    .map(|thread| terminals(thread).to_vec())
                    .unwrap_or_default();
                cx.note(source, Note { terminals });
            }
        }
    }
}
