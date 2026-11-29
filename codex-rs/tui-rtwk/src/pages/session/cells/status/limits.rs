//! The limit section of the card: the rows the backend's snapshots make, and the notice that
//! stands for them (oracle `status/rate_limits.rs` `compose_rate_limit_data_many`,
//! `credit_status_row`). The bucket order, the labels, the credits and the stale check are the
//! view's decisions over the snapshots; `now` and the offset are facts of the snapshot.

use rtwk::l10n::{Arg, Fmt};
use rtwk::style::Span;

use codex_tui_core::screens::status::{
    Credits, STALE_AFTER_SECS, Snapshot, StatusSnapshot, reset_time, window_name,
};

use super::cell::{Entry, Look, Value};
use super::strings::Strings;

/// The rows of the limit section, in the oracle's order: the plan's own bucket first, then the
/// models' buckets; a notice instead when there is nothing to show, a warning after rows that
/// are older than the threshold.
pub(super) fn entries(snapshot: &StatusSnapshot, refreshing: bool, look: &Look) -> Vec<Entry> {
    let s = look.s;
    let limits = &snapshot.limits;
    let notice = |label: &str, text: &str| {
        vec![Entry::Row {
            label: label.to_owned(),
            value: Value::Spans(vec![Span::styled(text.to_owned(), look.faint.clone())]),
        }]
    };
    if limits.snapshots.is_empty() {
        return notice(
            s.limits,
            if refreshing {
                s.limits_missing_refreshing
            } else {
                s.limits_missing
            },
        );
    }
    let mut rows = Vec::new();
    let mut stale = false;
    let mut ordered: Vec<&Snapshot> = limits.snapshots.iter().collect();
    ordered.sort_by_key(|bucket| !bucket.name.eq_ignore_ascii_case("codex"));
    for bucket in ordered {
        let credits = bucket
            .credits
            .as_ref()
            .and_then(|credits| credits_text(s, credits));
        // a bucket with nothing visible leaves no empty heading
        if bucket.primary.is_none()
            && bucket.secondary.is_none()
            && credits.is_none()
            && bucket.individual_limit.is_none()
        {
            continue;
        }
        stale |= limits.now - bucket.captured_at > STALE_AFTER_SECS;
        let name = if bucket.name.eq_ignore_ascii_case("gpt-reserve") {
            s.bucket_reserve
        } else {
            &bucket.name
        };
        let prefixed = !name.eq_ignore_ascii_case("codex");
        let windows =
            usize::from(bucket.primary.is_some()) + usize::from(bucket.secondary.is_some());
        let combined = prefixed && windows == 1;
        let reset = |at: i64| {
            let when = reset_time(at, bucket.captured_at, limits.utc_offset_secs);
            s.reset(&when, snapshot.hour24)
        };
        let window_row =
            |label: String, used: i32, reset: Option<String>, details: Option<String>| Entry::Row {
                label,
                value: Value::Window {
                    percent_left: 100 - used.clamp(0, 100),
                    reset,
                    details,
                },
            };
        let heading = |label: String| Entry::Row {
            label,
            value: Value::Spans(Vec::new()),
        };
        if prefixed && !combined {
            rows.push(heading(one(s, s.limit_label, name)));
        }
        for (window, secondary) in [(bucket.primary, false), (bucket.secondary, true)] {
            let Some(window) = window else { continue };
            let kind = s.window_name(window_name(window.window_minutes, secondary));
            let label = if combined {
                Fmt::new(
                    s.bucket_limit_label,
                    [Arg::Text(name), Arg::Text(kind)],
                    &s.num,
                )
                .to_string()
            } else {
                one(s, s.limit_label, kind)
            };
            rows.push(window_row(
                label,
                window.used_percent,
                window.resets_at.map(reset),
                None,
            ));
        }
        if let Some(text) = credits {
            rows.push(Entry::Row {
                label: s.credits.to_owned(),
                value: Value::Spans(vec![Span::new(text)]),
            });
        }
        if let Some(limit) = &bucket.individual_limit {
            stale |=
                limits.now - limit.captured_at.unwrap_or(bucket.captured_at) > STALE_AFTER_SECS;
            if let (Some(used), Some(max)) = (amount(&limit.used), amount(&limit.limit)) {
                let details = Fmt::new(
                    s.spend_used,
                    [Arg::Grouped(used), Arg::Grouped(max)],
                    &s.num,
                )
                .to_string();
                let used_percent = 100 - limit.remaining_percent.clamp(0, 100);
                rows.push(window_row(
                    s.monthly_credit_limit.to_owned(),
                    used_percent,
                    Some(reset(limit.resets_at)),
                    Some(details),
                ));
            }
        }
    }
    if rows.is_empty() {
        return notice(s.limits, s.limits_unavailable);
    }
    if stale {
        let warning = if refreshing {
            s.limits_stale_refreshing
        } else {
            s.limits_stale
        };
        rows.extend(notice(s.warning, warning));
    }
    rows
}

fn one(s: &Strings, msg: rtwk::l10n::Msg<1>, text: &str) -> String {
    Fmt::new(msg, [Arg::Text(text)], &s.num).to_string()
}

/// A credit figure rounded to whole credits; none for a negative or a non-number.
fn amount(raw: &str) -> Option<u64> {
    let value = raw.trim().parse::<f64>().ok()?;
    (value.is_finite() && value >= 0.0).then(|| value.round() as u64)
}

/// What a credits row says; none when the backend says there are no credits.
fn credits_text(s: &Strings, credits: &Credits) -> Option<String> {
    if credits.unlimited {
        return Some(s.credits_unlimited.to_owned());
    }
    if !credits.has_credits {
        return None;
    }
    // a balance of zero, less or no number says nothing: the row is the plain `available`
    let balance = credits
        .balance
        .as_deref()
        .and_then(|raw| raw.trim().parse::<f64>().ok())
        .filter(|balance| balance.is_finite() && *balance > 0.0)
        .map(|balance| balance.round() as u64);
    Some(match balance {
        Some(balance) => Fmt::new(s.credits_balance, [Arg::Int(balance)], &s.num).to_string(),
        None => s.credits_available.to_owned(),
    })
}
