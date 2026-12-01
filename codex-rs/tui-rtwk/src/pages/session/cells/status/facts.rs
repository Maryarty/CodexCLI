//! What the card says of the session's own facts (oracle `status/card.rs`, `status/helpers.rs`):
//! the model's details, the directory, the permissions, the instruction files and the account,
//! each from the snapshot's data to the text of its row, with the templates of `strings.rs`.

use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use rtwk::l10n::{Arg, Fmt};

use codex_tui_core::screens::status::{
    Account, AgentsSource, Approval, Permissions, Reasoning, SandboxKind,
};

use super::strings::Strings;

/// The parenthesis of the model row: the reasoning effort, then the summaries
/// (oracle `compose_model_display`).
pub(super) fn model_details(s: &Strings, reasoning: &Reasoning) -> Vec<String> {
    let mut details = vec![
        s.reasoning(&reasoning.effort.to_ascii_lowercase())
            .to_string(),
    ];
    if let Some(summary) = reasoning.summary.as_deref().map(str::trim) {
        if summary.eq_ignore_ascii_case("none") || summary.eq_ignore_ascii_case("off") {
            details.push(s.summaries_off.to_string());
        } else if !summary.is_empty() {
            details.push(s.summaries(&summary.to_ascii_lowercase()).to_string());
        }
    }
    details
}

/// The account row (oracle `status_account_display`).
pub(super) fn account(s: &Strings, account: &Account) -> String {
    let Account::ChatGpt { email, plan, .. } = account else {
        return s.account_api_key.to_string();
    };
    match (email, plan.map(|plan| s.plan(plan))) {
        (Some(email), Some(plan)) => Fmt::new(
            s.account_with_plan,
            [Arg::Text(email), Arg::Text(plan)],
            &s.num,
        )
        .to_string(),
        (Some(email), None) => email.clone(),
        (None, Some(plan)) => plan.to_string(),
        (None, None) => s.account_chatgpt.to_string(),
    }
}

/// The permissions row (oracle `status_permissions_label`): which profile or sandbox the session
/// runs in, and when approvals are asked.
pub(super) fn permissions(s: &Strings, p: &Permissions) -> String {
    let approval = match (p.approval, p.auto_review) {
        (Approval::OnRequest, true) => s.approval_auto,
        (Approval::OnRequest, false) => s.approval_ask,
        (Approval::Never, _) => s.policy_never,
        (Approval::OnFailure, _) => s.policy_on_failure,
        (Approval::UnlessTrusted, _) => s.policy_untrusted,
        (Approval::Granular, _) => s.policy_granular,
    };
    let workspace = p.sandbox == SandboxKind::Workspace;
    let roots = if p.extra_roots.is_empty() {
        String::new()
    } else {
        let joined = p.extra_roots.join(s.roots_separator);
        Fmt::new(s.roots, [Arg::Text(&joined)], &s.num).to_string()
    };
    // a sandbox as the profile and custom labels spell it; the roots follow a workspace one only
    let sandbox = || {
        let name = match (p.sandbox, p.network) {
            (SandboxKind::ReadOnly, false) => s.sandbox_read_only,
            (SandboxKind::ReadOnly, true) => s.sandbox_read_only_network,
            (SandboxKind::Workspace, false) => s.sandbox_workspace,
            (SandboxKind::Workspace, true) => s.sandbox_workspace_network,
            (SandboxKind::Custom, false) => s.sandbox_custom,
            (SandboxKind::Custom, true) => s.sandbox_custom_network,
            (SandboxKind::DangerFullAccess, _) => s.sandbox_danger,
            (SandboxKind::ExternalSandbox, _) => s.sandbox_external,
        };
        [name, if workspace { &roots } else { "" }].concat()
    };
    let read_only = |network: bool| {
        let msg = if network {
            s.permissions_read_only_network
        } else {
            s.permissions_read_only
        };
        Fmt::new(msg, [Arg::Text(approval)], &s.num).to_string()
    };
    let in_workspace = |network: bool| {
        let msg = if network {
            s.permissions_workspace_network
        } else {
            s.permissions_workspace
        };
        Fmt::new(msg, [Arg::Text(&roots), Arg::Text(approval)], &s.num).to_string()
    };
    let plain = |kind| !p.network && p.sandbox == kind;
    match p.profile.as_deref() {
        Some(":read-only") => return read_only(p.sandbox == SandboxKind::ReadOnly && p.network),
        Some(":workspace") if workspace => return in_workspace(p.network),
        Some(":workspace") => {}
        Some(":danger-full-access") if p.disabled => {
            return if p.approval == Approval::Never {
                s.permissions_full_access.to_string()
            } else {
                Fmt::new(s.permissions_no_sandbox, [Arg::Text(approval)], &s.num).to_string()
            };
        }
        Some(id) => {
            return Fmt::new(
                s.permissions_profile,
                [Arg::Text(id), Arg::Text(&sandbox()), Arg::Text(approval)],
                &s.num,
            )
            .to_string();
        }
        None => {}
    }
    if plain(SandboxKind::ReadOnly) {
        read_only(false)
    } else if p.approval == Approval::OnRequest && plain(SandboxKind::Workspace) {
        in_workspace(false)
    } else if p.approval == Approval::Never && p.disabled {
        s.permissions_full_access.to_string()
    } else {
        Fmt::new(
            s.permissions_custom,
            [Arg::Text(&sandbox()), Arg::Text(approval)],
            &s.num,
        )
        .to_string()
    }
}

// oracle: status/helpers.rs fn format_directory_display (the card never passes a `max_width`:
// the cut belongs to rtwk's `Text`; see G48 for narrow-terminal wrapping differences)
/// The directory with the home collapsed to `~`.
pub(super) fn directory(directory: &str, home: Option<&str>) -> String {
    match home.and_then(|home| Path::new(directory).strip_prefix(home).ok()) {
        Some(rel) if rel.as_os_str().is_empty() => "~".to_string(),
        Some(rel) => format!("~{MAIN_SEPARATOR}{}", rel.display()),
        None => directory.to_string(),
    }
}

// oracle: status/helpers.rs fn compose_agents_summary: the loaded instruction files as the oracle
// spells them against the session directory; empty when none was loaded.
pub(super) fn agents(cwd: &str, home: Option<&str>, sources: &[AgentsSource]) -> Vec<String> {
    let cwd = Path::new(cwd);
    let normalize = |path: &Path| directory(&path.display().to_string(), home);
    sources
        .iter()
        .map(|source| {
            let path = match source {
                AgentsSource::Foreign(text) => return text.clone(),
                AgentsSource::Native(path) => Path::new(path),
            };
            let file_name = path.file_name().map_or_else(
                || "<unknown>".to_string(),
                |name| name.to_string_lossy().to_string(),
            );
            let Some(parent) = path.parent() else {
                return normalize(path);
            };
            if parent == cwd {
                return file_name;
            }
            // how many directories up from the session's is the file's (the root has no name to
            // go up to)
            let above = cwd.ancestors().take_while(|above| above.parent().is_some());
            match above.clone().position(|above| above == parent) {
                Some(ups) => {
                    let mut relative: PathBuf = std::iter::repeat_n("..", ups).collect();
                    relative.push(file_name);
                    relative.display().to_string()
                }
                None => match path.strip_prefix(cwd) {
                    Ok(stripped) => normalize(stripped),
                    Err(_) => normalize(path),
                },
            }
        })
        .collect()
}
