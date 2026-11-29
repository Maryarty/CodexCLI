//! The rate-limit facts of the `/status` card: the raw snapshots the backend sent (oracle
//! `RateLimitSnapshotDisplay`) and the moment the card read them. Which rows they make, how they
//! are named and spelled is the view's (`src/pages/session/cells/status/limits.rs`).

/// Maximum age before a snapshot is stale in the card (oracle
/// `RATE_LIMIT_STALE_THRESHOLD_MINUTES`).
pub const STALE_AFTER_SECS: i64 = 15 * 60;

/// One usage window of a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Window {
    pub used_percent: i32,
    #[serde(default)]
    pub window_minutes: Option<i64>,
    /// Unix seconds.
    #[serde(default)]
    pub resets_at: Option<i64>,
}

/// The credits of an account as the backend reports them.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Credits {
    pub has_credits: bool,
    pub unlimited: bool,
    /// The balance text as sent (`"12.5"`).
    #[serde(default)]
    pub balance: Option<String>,
}

/// The effective monthly credit limit of a workspace (spend controls).
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct SpendLimit {
    /// When this usage value was read, unix seconds; the snapshot's when absent.
    #[serde(default)]
    pub captured_at: Option<i64>,
    pub remaining_percent: i32,
    pub used: String,
    pub limit: String,
    pub resets_at: i64,
}

/// One bucket of limits (oracle `RateLimitSnapshotDisplay`), raw.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Snapshot {
    /// The bucket's name; `codex` is the plan's own usage.
    #[serde(default = "codex_bucket")]
    pub name: String,
    /// Unix seconds.
    pub captured_at: i64,
    #[serde(default)]
    pub primary: Option<Window>,
    #[serde(default)]
    pub secondary: Option<Window>,
    #[serde(default)]
    pub credits: Option<Credits>,
    #[serde(default)]
    pub individual_limit: Option<SpendLimit>,
}

fn codex_bucket() -> String {
    "codex".to_string()
}

/// The limit facts of a card: the snapshots and the moment the card read them.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct Limits {
    #[serde(default)]
    pub snapshots: Vec<Snapshot>,
    /// Unix seconds when the card was made (`Local::now()` of the oracle).
    #[serde(default)]
    pub now: i64,
    /// The local time zone's offset from UTC, seconds east.
    #[serde(default)]
    pub utc_offset_secs: i32,
}

/// The kind of a window's name: `5h`, `daily`, ... or the generic one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowName {
    FiveHours,
    Daily,
    Weekly,
    Monthly,
    Annual,
    /// A length that is none of the above: the primary one is `usage`, the
    /// secondary `secondary usage`.
    Generic {
        secondary: bool,
    },
}

// oracle: chatwidget/rate_limits.rs fn limit_label_for_window / get_limits_duration
pub fn window_name(window_minutes: Option<i64>, secondary: bool) -> WindowName {
    const HOUR: i64 = 60;
    const DAY: i64 = 24 * HOUR;
    let approximately = |minutes: i64, expected: i64| {
        let (minutes, expected) = (minutes as f64, expected as f64);
        minutes >= expected * 0.95 && minutes <= expected * 1.05
    };
    let Some(minutes) = window_minutes.map(|minutes| minutes.max(0)) else {
        return WindowName::Generic { secondary };
    };
    if approximately(minutes, 5 * HOUR) {
        WindowName::FiveHours
    } else if approximately(minutes, DAY) {
        WindowName::Daily
    } else if approximately(minutes, 7 * DAY) {
        WindowName::Weekly
    } else if approximately(minutes, 30 * DAY) {
        WindowName::Monthly
    } else if approximately(minutes, 365 * DAY) {
        WindowName::Annual
    } else {
        WindowName::Generic { secondary }
    }
}
