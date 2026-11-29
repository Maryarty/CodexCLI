//! The pure helpers of the `/status` facts, carried from the oracle's `status/helpers.rs`: a
//! reset time in the local zone, the credits and dollars of a thread's usage. They return values,
//! never words; `now` and the time zone are facts passed in.

use codex_protocol::account::PlanType;

/// An instruction file (`AGENTS.md`) the session loaded: a path of this
/// machine, or the display text of a path that belongs to another system
/// (the host makes it from the path URI, `inferred_native_path_string`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentsSource {
    Native(String),
    Foreign(String),
}

/// A day of the calendar and its month (1 to 12): the date a reset falls on
/// when it is not the day the limit was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResetDate {
    pub day: u8,
    pub month: u8,
}

/// A reset in the user's local time: the clock reading, and the date when it
/// is not the day of the capture (oracle `format_reset_timestamp`; the view
/// spells it in the clock preference).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResetTime {
    pub hour: u8,
    pub minute: u8,
    pub date: Option<ResetDate>,
}

const DAY: i64 = 86_400;

/// Days since 1970-01-01 to the (month, day) of the civil calendar (Hinnant's
/// `civil_from_days`).
fn civil(days: i64) -> (u8, u8) {
    let z = days + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (month as u8, day as u8)
}

// oracle: ../status/helpers.rs fn format_reset_timestamp, over unix seconds
// and the offset of the local time zone from UTC.
pub fn reset_time(at: i64, captured_at: i64, utc_offset_secs: i32) -> ResetTime {
    let local = at + i64::from(utc_offset_secs);
    let captured = captured_at + i64::from(utc_offset_secs);
    let seconds = local.rem_euclid(DAY);
    let (month, day) = civil(local.div_euclid(DAY));
    ResetTime {
        hour: (seconds / 3_600) as u8,
        minute: (seconds % 3_600 / 60) as u8,
        date: (local.div_euclid(DAY) != captured.div_euclid(DAY))
            .then_some(ResetDate { day, month }),
    }
}

/// Credits as `1.5K`, `12M` (oracle `status/thread_usage.rs` `format_credit_micros`): what the
/// status line, the terminal title and the card spell a figure of credits with.
pub fn format_credit_micros(micros: i64) -> String {
    let micros = i128::from(micros.max(0));
    let (unit_micros, suffix) = [
        (1_000_000_000_000_000_000_i128, "T"),
        (1_000_000_000_000_000_i128, "B"),
        (1_000_000_000_000_i128, "M"),
        (1_000_000_000_i128, "K"),
    ]
    .into_iter()
    .find(|(unit, _)| micros >= *unit)
    .unwrap_or((1_000_000, ""));
    let tenths = (micros * 10 + unit_micros / 2) / unit_micros;
    let whole = tenths / 10;
    let fraction = tenths % 10;
    if fraction == 0 {
        format!("{whole}{suffix}")
    } else {
        format!("{whole}.{fraction}{suffix}")
    }
}

/// Dollars as `~$0.0123` (oracle `format_estimated_usd_micros`); none for a negative figure.
pub fn format_estimated_usd_micros(micros: i64) -> Option<String> {
    if micros < 0 {
        return None;
    }
    if micros > 0 && micros < 100 {
        return Some(format!("~$0.{micros:06}"));
    }
    if micros > 0 && micros < 10_000 {
        let ten_thousandths = micros.saturating_add(50) / 100;
        return Some(format!("~$0.{ten_thousandths:04}"));
    }
    let cents = micros.saturating_add(5_000) / 10_000;
    Some(format!("~${}.{:02}", cents / 100, cents % 100))
}

/// ENT26 is billed directly in dollars; a missing native usage is not a zero estimate (oracle
/// `status/thread_usage.rs` `thread_cost_micros`).
pub fn thread_cost_micros(
    usage: &codex_app_server_protocol::ThreadUsage,
    plan: Option<PlanType>,
) -> Option<i64> {
    if plan == Some(PlanType::Ent26) {
        usage.native_usage_usd_micros
    } else {
        usage.estimated_usage_usd_micros
    }
}
