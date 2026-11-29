//! `StatusSnapshot`: the facts `/status` shows, as they were when the command ran (oracle
//! `StatusHistoryCell::new`, `status/card.rs`): the session's configuration, the account, the
//! token counters and the rate-limit snapshots. Data only; what the card calls each of them, in
//! what order and in which spelling is the view's (`src/pages/session/cells/status`). A snapshot
//! is a value: the limits a refresh read make a new one, it is never changed in place.

use codex_protocol::account::PlanType;

use super::helpers::AgentsSource;
use super::limits::Limits;
use super::{Approval, Context, Tokens};

/// The connection to a server other than the in-process one (oracle
/// `RemoteConnectionStatus`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Remote {
    pub address: String,
    pub version: String,
    /// The local background daemon: the row says so instead of the address.
    #[serde(default)]
    pub local_daemon: bool,
}

/// The reasoning settings the model row details (oracle `config_entries`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Reasoning {
    pub effort: String,
    /// `None` when the connected server owns the setting (remote sessions).
    #[serde(default)]
    pub summary: Option<String>,
}

/// What the sandbox of the session is (oracle `summarize_permission_profile`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxKind {
    ReadOnly,
    Workspace,
    Custom,
    DangerFullAccess,
    ExternalSandbox,
}

/// The permission facts of the session (oracle `status_permissions_label`'s inputs).
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Permissions {
    /// The id of the active permission profile (`:workspace`, a user's own).
    #[serde(default)]
    pub profile: Option<String>,
    pub sandbox: SandboxKind,
    /// The sandbox lets the network through.
    #[serde(default)]
    pub network: bool,
    /// The profile is the disabled one (no sandbox at all).
    #[serde(default)]
    pub disabled: bool,
    pub approval: Approval,
    /// The auto-review reviewer answers approvals.
    #[serde(default)]
    pub auto_review: bool,
    /// Workspace roots other than the directory.
    #[serde(default)]
    pub extra_roots: Vec<String>,
}

/// Who is signed in (oracle `StatusAccountDisplay`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Account {
    /// The workspace is already dropped by the host when the model provider
    /// does not use the first-party auth path.
    ChatGpt {
        #[serde(default)]
        email: Option<String>,
        #[serde(default)]
        plan: Option<PlanType>,
        #[serde(default)]
        workspace: Option<String>,
    },
    ApiKey,
}

/// The facts of one `/status`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct StatusSnapshot {
    pub version: String,
    #[serde(default)]
    pub remote: Option<Remote>,
    /// The model as the server's catalog names it, its slug when the catalog does not know it;
    /// none before the thread said which it runs.
    #[serde(default)]
    pub model: Option<String>,
    /// The model's slug, as the thread runs it: what the copy menu copies.
    #[serde(default)]
    pub model_id: Option<String>,
    /// `None` when the model's wire protocol has no reasoning settings.
    #[serde(default)]
    pub reasoning: Option<Reasoning>,
    /// The model provider's id, when the session names one.
    #[serde(default)]
    pub provider: Option<String>,
    pub directory: String,
    #[serde(default)]
    pub home: Option<String>,
    pub permissions: Permissions,
    #[serde(default)]
    pub agents: Vec<AgentsSource>,
    #[serde(default)]
    pub account: Option<Account>,
    #[serde(default)]
    pub thread_name: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub forked_from: Option<String>,
    #[serde(default)]
    pub collaboration_mode: Option<String>,
    /// The provider needs OpenAI auth: the card links the usage page.
    #[serde(default)]
    pub usage_link: bool,
    pub tokens: Tokens,
    #[serde(default)]
    pub context: Option<Context>,
    #[serde(default)]
    pub limits: Limits,
    /// The 24-hour clock is the user's preference (reset times).
    #[serde(default)]
    pub hour24: bool,
    /// The number of the `/status` that made the card (the request number of its refresh, when
    /// it has one): what the card's thread usage is kept under (`UsageInterest::Card`).
    #[serde(default)]
    pub number: u64,
}
