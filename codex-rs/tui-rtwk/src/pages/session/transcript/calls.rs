//! What a run of tool calls says of itself behind one summary row (oracle `ToolGroup::label`):
//! `Ran 2 commands`, `Explored files`, or `3 tool calls · <the last call>`. The words of one call
//! are the cell's own (`cells/` strings); the counts are core's (`Item::call_count`,
//! `Item::shell_class`).

use codex_tui_core::threads::{
    ExplorationAction, Item, ShellClass, ToolActivity, ToolKind, ToolStatus, Transcript,
};

use super::plan::Row;
use crate::oracle_strings::transcript::{
    TURN_DETAILS_EXPLORED_FILES_RAN as EXPLORED_RAN, TURN_DETAILS_RAN as RAN,
    TURN_DETAILS_TOOL_CALLS as MANY,
};
use crate::pages::session::cells::exec::command_text;
use crate::pages::session::cells::strings::Strings;
use crate::pages::session::cells::web;

/// The summary of the calls in `rows` (cells of one turn that hold calls).
pub fn label(t: &Transcript, rows: &[Row], strings: &Strings) -> String {
    let items = items_of(t, rows);
    let labels: Vec<String> = items.iter().filter_map(|i| one(i, strings)).collect();
    let (mut explored, mut ran) = (0, 0);
    for class in items.iter().filter_map(|i| i.shell_class()) {
        match class {
            ShellClass::Explored => explored += 1,
            ShellClass::Ran => ran += 1,
        }
    }
    let count = labels.len();
    if count > 1 && explored + ran == count {
        let noun = if ran == 1 {
            strings.calls_command
        } else {
            strings.calls_commands
        };
        let ran_of = |template: &str| {
            template
                .replace("{ran}", &ran.to_string())
                .replace("{noun}", noun)
        };
        return match (explored, ran) {
            (0, _) => ran_of(RAN),
            (_, 0) => strings.calls_explored_files.to_owned(),
            _ => ran_of(EXPLORED_RAN),
        };
    }
    let last = labels.last().map_or("", String::as_str);
    let mut lines = last.lines();
    let mut label = lines
        .next()
        .unwrap_or_default()
        .replace(char::is_control, " ");
    if lines.next().is_some() {
        label.push_str(" …");
    }
    if count > 1 {
        return MANY
            .replacen("{}", &count.to_string(), 1)
            .replace("{label}", &label);
    }
    label
}

/// What each call of `rows` is called, one entry each: the lines an open run lists.
pub fn labels(t: &Transcript, rows: &[Row], strings: &Strings) -> Vec<String> {
    items_of(t, rows)
        .iter()
        .filter_map(|item| one(item, strings))
        .collect()
}

fn items_of<'t>(t: &'t Transcript, rows: &[Row]) -> Vec<&'t Item> {
    rows.iter()
        .flat_map(Row::items)
        .filter_map(|at| t.get(at.index).filter(|(k, _)| **k == at.key))
        .map(|(_, item)| item)
        .collect()
}

/// What one call is called, as it reads now (a running call in the present tense).
fn one(item: &Item, s: &Strings) -> Option<String> {
    Some(match item {
        Item::Tool(tool) => match &tool.kind {
            ToolKind::Shell {
                user_shell: true, ..
            } => return None,
            ToolKind::Shell { .. } => shell(tool, s),
            ToolKind::Mcp(call) => {
                let verb = match &call.result {
                    None => s.calling_tool,
                    Some(Ok(result)) if !result.is_error => s.called_tool,
                    Some(_) => s.failed_tool,
                };
                format!("{verb} {}.{}", call.server, call.tool)
            }
            ToolKind::Dynamic(call) => {
                let verb = match call.status {
                    _ if call.interrupted => s.interrupted_tool,
                    ToolStatus::Running => s.calling_tool,
                    ToolStatus::Completed => s.called_tool,
                    ToolStatus::Failed | ToolStatus::Declined => s.failed_tool,
                };
                format!("{verb} {}", call.name)
            }
        },
        Item::Patch(activity) => match activity.changes.as_slice() {
            [one] => format!(
                "{} {}",
                s.edited,
                one.path.rsplit('/').next().unwrap_or(&one.path)
            ),
            _ => format!("{} {}", s.edited, s.files),
        },
        Item::Web(activity) => web::texts(activity, s, true)
            .into_iter()
            .find(|part| !part.gutter)
            .map(|part| part.text)?,
        Item::ImageView { name, .. } => [s.viewed_image, name].concat(),
        Item::Generated(image) if image.failed => s.generated_failed.to_owned(),
        Item::Generated(_) => s.generated_heading.to_owned(),
        Item::PlanUpdate(_) => s.calls_updated_plan.to_owned(),
        _ => return None,
    })
}

/// `Searching for x in y`, `Read file`, `Ran cmd (exit 2)`: oracle `ExecCell::tool_call_labels`.
fn shell(tool: &ToolActivity, s: &Strings) -> String {
    let ToolKind::Shell {
        command,
        actions,
        exit_code,
        ..
    } = &tool.kind
    else {
        return String::new();
    };
    let active = tool.status == ToolStatus::Running;
    let (running, finished, target) = match actions.as_slice() {
        [ExplorationAction::Read(names)] if names.len() == 1 => {
            (s.reading, s.explore_read, names[0].clone())
        }
        [ExplorationAction::Search { query, path }] => (
            s.searching_for,
            s.searched_for,
            match path {
                Some(path) => format!("{query}{}{path}", s.explore_in),
                None => query.clone(),
            },
        ),
        [ExplorationAction::List(path)] => (s.listing_files_in, s.listed_files_in, path.clone()),
        _ => (
            s.running_command,
            s.ran_command,
            command_text(command).into_owned(),
        ),
    };
    let mut label = format!("{} {target}", if active { running } else { finished });
    if let Some(code) = exit_code.filter(|code| *code != 0) {
        label.push_str(&s.label(s.explore_exit, &code.to_string()));
    }
    label
}
