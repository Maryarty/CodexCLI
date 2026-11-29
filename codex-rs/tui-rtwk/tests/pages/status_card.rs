// test root: pages
//! The words of the `/status` card (S3): core hands over the facts of the snapshot, the card
//! names them. The tests of the oracle's helpers (`status/helpers.rs`, `status/rate_limits.rs`,
//! `status/tests.rs`) that returned typed labels read the rows the card draws instead, named as
//! the oracle's tests.

#![allow(clippy::expect_used)]

use serde_json::{Value, json};

use crate::kit::{Owner, Screen};

/// 2024-01-02 03:04:05 UTC.
const CAPTURED: i64 = 1_704_164_645;

/// The card of a snapshot with `patch`'s keys set over a plain workspace one.
fn show(patch: Value) -> Vec<String> {
    let mut event = json!({
        "kind": "status_card",
        "version": "0.0.0",
        "model": "gpt-5.1-codex",
        "directory": "/workspace",
        "permissions": {"sandbox": "workspace", "network": true, "approval": "on_request"},
        "tokens": {"input": 0, "cached_input": 0, "output": 0, "total": 0},
        "hour24": true,
    });
    for (key, value) in patch.as_object().expect("an object of keys") {
        event[key] = value.clone();
    }
    let script = format!(
        "{}\n{}\n",
        r#"{"step":"seed","seed":"session","thread":"thread-1"}"#,
        json!({"step": "screen", "dir": "status", "ev": event})
    );
    let s = Screen::build(Owner::UiPane)
        .size(200, 60)
        .script(Box::leak(script.into_boxed_str()))
        .open();
    s.text().lines().map(|row| row.trim().to_string()).collect()
}

/// What the row of `label` says.
fn value(rows: &[String], label: &str) -> Option<String> {
    rows.iter()
        .find_map(|row| row.strip_prefix(label))
        .map(|rest| rest.trim().to_string())
}

fn permissions(profile: Option<&str>, sandbox: &str, network: bool, extra: Value) -> String {
    let mut p = json!({"sandbox": sandbox, "network": network, "approval": "on_request"});
    if let Some(profile) = profile {
        p["profile"] = json!(profile);
    }
    for (key, value) in extra.as_object().expect("keys") {
        p[key] = value.clone();
    }
    value(&show(json!({"permissions": p})), "Permissions:").expect("a permissions row")
}

fn with_limits(snapshots: &Value, now: i64) -> Vec<String> {
    show(json!({"limits": {"now": now, "snapshots": snapshots}}))
}

/// The labels of the rows of the limits section, in the card's order.
fn limit_labels(rows: &[String]) -> Vec<String> {
    rows.iter()
        .filter_map(|row| {
            let label = row.split("  ").next()?;
            (label.ends_with(" limit:") || label == "Credits:").then(|| label.to_string())
        })
        .collect()
}

// ORACLE status/helpers.rs plan_type_display_name_remaps_display_labels
#[test]
fn plan_type_display_name_remaps_display_labels() {
    let cases = [
        ("free", "Free"),
        ("go", "Go"),
        ("plus", "Plus"),
        ("pro", "Pro 200"),
        ("prolite", "Pro 100"),
        ("promax", "Pro 500"),
        ("team", "Business"),
        ("self_serve_business_usage_based", "Business"),
        ("business", "Enterprise"),
        ("enterprise_cbp_automation", "Enterprise (Automation)"),
        ("enterprise_cbp_usage_based", "Enterprise"),
        ("enterprise", "Enterprise"),
        ("edu", "Edu"),
        ("edu_plus", "Edu Plus"),
        ("edu_pro", "Edu Pro"),
        ("self_serve_business_prolite", "Business Premium"),
        ("sci", "Academic Researchers"),
        ("sci_plus", "Academic Researchers Plus"),
        ("something-new", "Unknown"),
    ];
    for (plan, name) in cases {
        let rows = show(json!({"account": {"chat_gpt": {"plan": plan}}}));
        assert_eq!(value(&rows, "Account:").as_deref(), Some(name), "{plan}");
    }
}

// ORACLE status/helpers.rs
// compose_agents_summary_collapses_home_and_preserves_project_relative_paths
#[test]
fn compose_agents_summary_collapses_home_and_preserves_project_relative_paths() {
    let rows = show(json!({
        "directory": "/home/me/workspace/project",
        "home": "/home/me",
        "agents": [
            {"native": "/home/me/.codex/AGENTS.md"},
            {"native": "/home/me/workspace/AGENTS.md"},
            {"native": "/home/me/workspace/project/AGENTS.md"},
            {"native": "/home/me/workspace/project/nested/AGENTS.md"},
        ],
    }));
    assert_eq!(
        value(&rows, "Agents.md:").as_deref(),
        Some("~/.codex/AGENTS.md, ../AGENTS.md, AGENTS.md, nested/AGENTS.md")
    );
}

// ORACLE status/helpers.rs
// compose_agents_summary_shows_relative_native_and_full_foreign_paths
#[test]
fn compose_agents_summary_shows_relative_native_and_full_foreign_paths() {
    let rows = show(json!({
        "directory": "/work",
        "agents": [
            {"native": "/work/AGENTS.md"},
            {"foreign": r"C:\remote workspace\AGENTS.md"},
        ],
    }));
    assert_eq!(
        value(&rows, "Agents.md:").as_deref(),
        Some(r"AGENTS.md, C:\remote workspace\AGENTS.md")
    );
}

// ORACLE status/helpers.rs compose_agents_summary_includes_global_agents_path
// and compose_agents_summary_names_global_agents_override
#[test]
fn compose_agents_summary_includes_global_agents_path() {
    for name in ["global.md", "override.md"] {
        let path = format!("/codex/{name}");
        let rows = show(json!({"directory": "/work", "agents": [{"native": path}]}));
        assert_eq!(value(&rows, "Agents.md:"), Some(path));
    }
    let rows = show(json!({"directory": "/work", "agents": []}));
    assert_eq!(value(&rows, "Agents.md:").as_deref(), Some("<none>"));
}

// ORACLE status/helpers.rs compose_agents_summary_orders_global_before_project_agents
#[test]
fn compose_agents_summary_orders_global_before_project_agents() {
    let rows = show(json!({
        "directory": "/work",
        "agents": [{"native": "/codex/global.md"}, {"native": "/work/project.md"}],
    }));
    assert_eq!(
        value(&rows, "Agents.md:").as_deref(),
        Some("/codex/global.md, project.md")
    );
}

// ORACLE status/rate_limits.rs non_codex_single_limit_renders_combined_row
#[test]
fn non_codex_single_limit_renders_combined_row() {
    let credits = |balance: u32| json!({"has_credits": true, "unlimited": false, "balance": balance.to_string()});
    let snapshots = json!([
        {"name": "codex", "captured_at": CAPTURED, "credits": credits(25),
         "primary": {"used_percent": 10, "window_minutes": 300}},
        {"name": "codex-other", "captured_at": CAPTURED, "credits": credits(99),
         "primary": {"used_percent": 20, "window_minutes": 300}},
    ]);
    assert_eq!(
        limit_labels(&with_limits(&snapshots, CAPTURED)),
        ["5h limit:", "Credits:", "codex-other 5h limit:", "Credits:"]
    );
}

// ORACLE status/rate_limits.rs non_codex_multi_limit_keeps_group_row
#[test]
fn non_codex_multi_limit_keeps_group_row() {
    let snapshots = json!([{
        "name": "codex-other", "captured_at": CAPTURED,
        "primary": {"used_percent": 20, "window_minutes": 60},
        "secondary": {"used_percent": 40, "window_minutes": 120},
    }]);
    assert_eq!(
        limit_labels(&with_limits(&snapshots, CAPTURED)),
        [
            "codex-other limit:",
            "Usage limit:",
            "Secondary usage limit:"
        ]
    );
}

// ORACLE status/tests.rs stale_monthly_limit_marks_fresh_rolling_snapshot_stale
#[test]
fn stale_monthly_limit_marks_fresh_rolling_snapshot_stale() {
    let snapshots = json!([{
        "captured_at": CAPTURED,
        "primary": {"used_percent": 20, "window_minutes": 300},
        "individual_limit": {
            "captured_at": CAPTURED - 20 * 60, "remaining_percent": 68,
            "used": "8000", "limit": "25000", "resets_at": CAPTURED + 3600,
        },
    }]);
    let rows = with_limits(&snapshots, CAPTURED);
    assert!(
        value(&rows, "Warning:").is_some_and(|text| text.starts_with("limits may be stale")),
        "{rows:#?}"
    );
}

// ORACLE status/tests.rs status_snapshot_shows_stale_limits_message,
// _missing_limits_message, _unavailable_limits_message
#[test]
fn a_snapshot_older_than_fifteen_minutes_is_stale_and_none_is_missing() {
    let one = json!([{"captured_at": 1000, "primary": {"used_percent": 1, "window_minutes": 300}}]);
    let stale = |now| value(&with_limits(&one, now), "Warning:");
    assert_eq!(stale(1000 + 15 * 60), None);
    assert!(stale(1000 + 15 * 60 + 1).is_some());
    assert_eq!(
        value(&with_limits(&json!([]), 0), "Limits:").as_deref(),
        Some("data not available yet")
    );
    assert_eq!(
        value(
            &with_limits(&json!([{"captured_at": 1000}]), 1000),
            "Limits:"
        )
        .as_deref(),
        Some("not available for this account")
    );
}

fn credit_row(balance: Option<&str>, has_credits: bool, unlimited: bool) -> Option<String> {
    let mut credits = json!({"has_credits": has_credits, "unlimited": unlimited});
    if let Some(balance) = balance {
        credits["balance"] = json!(balance);
    }
    let snapshots = json!([{"captured_at": CAPTURED, "credits": credits}]);
    value(&with_limits(&snapshots, CAPTURED), "Credits:")
}

// ORACLE status/tests.rs status_snapshot_shows_unlimited_credits and
// status_snapshot_respects_unlimited_without_has_credits_flag
#[test]
fn unlimited_credits_show_without_the_has_credits_flag() {
    for has_credits in [true, false] {
        assert_eq!(
            credit_row(None, has_credits, true).as_deref(),
            Some("Unlimited")
        );
    }
}

// ORACLE status/tests.rs status_snapshot_shows_positive_credits
#[test]
fn status_snapshot_shows_positive_credits() {
    assert_eq!(
        credit_row(Some("12.5"), true, false).as_deref(),
        Some("13 credits")
    );
    assert_eq!(
        credit_row(Some(" 7 "), true, false).as_deref(),
        Some("7 credits")
    );
}

// ORACLE status/tests.rs status_snapshot_shows_available_credits_without_display_balance
#[test]
fn status_snapshot_shows_available_credits_without_display_balance() {
    for balance in [None, Some(""), Some("0"), Some("NaN"), Some("inf")] {
        assert_eq!(
            credit_row(balance, true, false).as_deref(),
            Some("Available"),
            "{balance:?}"
        );
    }
}

// ORACLE status/tests.rs status_snapshot_cached_limits_hide_credits_without_flag
#[test]
fn status_snapshot_cached_limits_hide_credits_without_flag() {
    assert_eq!(credit_row(Some("40"), false, false), None);
}

// ORACLE status/tests.rs status_snapshot_includes_enterprise_monthly_credit_limit
#[test]
fn status_snapshot_includes_enterprise_monthly_credit_limit() {
    let snapshots = json!([{
        "captured_at": CAPTURED,
        "individual_limit": {
            "remaining_percent": 68, "used": "8000", "limit": "25000",
            "resets_at": CAPTURED + 3 * 86_400,
        },
    }]);
    let rows = with_limits(&snapshots, CAPTURED);
    assert_eq!(limit_labels(&rows), ["Monthly credit limit:"]);
    let row = value(&rows, "Monthly credit limit:").expect("the monthly row");
    assert!(row.contains("68% left"), "{row}");
    assert!(row.contains("(resets 03:04 on 5 Jan)"), "{row}");
    assert!(
        rows.iter().any(|row| row == "8,000 of 25,000 credits used"),
        "{rows:#?}"
    );
}

// ORACLE status/tests.rs status_permissions_non_default_workspace_write_uses_workspace_label
#[test]
fn status_permissions_non_default_workspace_write_uses_workspace_label() {
    assert_eq!(
        permissions(None, "workspace", true, json!({})),
        "Custom (workspace with network access, Ask for approval)"
    );
}

// ORACLE status/tests.rs status_permissions_named_read_only_profile_shows_builtin_label
// and _read_only_profile_shows_additional_writable_roots
#[test]
fn status_permissions_named_read_only_profile_shows_builtin_label() {
    let read_only = Some(":read-only");
    assert_eq!(
        permissions(
            read_only,
            "read_only",
            false,
            json!({"extra_roots": ["/workspace/extra"]})
        ),
        "Read Only (Ask for approval)",
        "the roots stay out of the built-in read-only label"
    );
    assert_eq!(
        permissions(read_only, "read_only", true, json!({})),
        "Read Only with network access (Ask for approval)"
    );
    assert_eq!(
        permissions(read_only, "workspace", false, json!({})),
        "Read Only (Ask for approval)"
    );
}

// ORACLE status/tests.rs status_permissions_named_workspace_profile_shows_builtin_label,
// _broadened_workspace_profile_shows_builtin_label
#[test]
fn status_permissions_named_workspace_profile_shows_builtin_label() {
    let workspace = Some(":workspace");
    assert_eq!(
        permissions(workspace, "workspace", false, json!({})),
        "Workspace (Ask for approval)"
    );
    assert_eq!(
        permissions(workspace, "workspace", true, json!({})),
        "Workspace with network access (Ask for approval)"
    );
}

// ORACLE status/tests.rs status_permissions_workspace_auto_review_shows_reviewer_label
#[test]
fn status_permissions_workspace_auto_review_shows_reviewer_label() {
    assert_eq!(
        permissions(
            Some(":workspace"),
            "workspace",
            false,
            json!({"auto_review": true})
        ),
        "Workspace (Approve for me)"
    );
}

// ORACLE status/tests.rs status_permissions_workspace_roots_show_additional_directories
// and _workspace_roots_include_profile_defined_directories
#[test]
fn status_permissions_workspace_roots_show_additional_directories() {
    assert_eq!(
        permissions(
            Some(":workspace"),
            "workspace",
            false,
            json!({"extra_roots": ["/workspace/shared"]})
        ),
        "Workspace [/workspace/shared] (Ask for approval)"
    );
    assert_eq!(
        permissions(
            None,
            "workspace",
            false,
            json!({"extra_roots": ["/workspace/extra"]})
        ),
        "Workspace [/workspace/extra] (Ask for approval)"
    );
}

// ORACLE status/tests.rs status_permissions_user_defined_profile_shows_name
#[test]
fn status_permissions_user_defined_profile_shows_name() {
    assert_eq!(
        permissions(Some("locked"), "read_only", false, json!({})),
        "Profile locked (read-only, Ask for approval)"
    );
}

// ORACLE status/tests.rs status_permissions_named_profile_shows_additional_writable_roots
#[test]
fn status_permissions_named_profile_shows_additional_writable_roots() {
    assert_eq!(
        permissions(
            Some("mine"),
            "workspace",
            false,
            json!({"extra_roots": ["/a", "/b"]})
        ),
        "Profile mine (workspace [/a, /b], Ask for approval)"
    );
    // a read-only sandbox has no workspace to add the roots to
    assert_eq!(
        permissions(
            Some("mine"),
            "read_only",
            false,
            json!({"extra_roots": ["/a"]})
        ),
        "Profile mine (read-only, Ask for approval)"
    );
}

// ORACLE status/tests.rs status_permissions_include_executor_profile_root: the root of another
// system arrives spelled by the host.
#[test]
fn status_permissions_include_executor_profile_root() {
    assert_eq!(
        permissions(
            Some("executor"),
            "workspace",
            false,
            json!({"extra_roots": [r"\\server\share\foreign"]})
        ),
        r"Profile executor (workspace [\\server\share\foreign], Ask for approval)"
    );
}

// ORACLE status/tests.rs status_permissions_full_disk_managed_with_network_is_danger_full_access
// and _without_network_is_external_sandbox
#[test]
fn status_permissions_full_disk_managed_is_a_custom_sandbox() {
    assert_eq!(
        permissions(None, "danger_full_access", true, json!({})),
        "Custom (danger-full-access, Ask for approval)"
    );
    assert_eq!(
        permissions(None, "external_sandbox", false, json!({})),
        "Custom (external-sandbox, Ask for approval)"
    );
}

#[test]
fn the_disabled_profile_is_full_access_or_no_sandbox() {
    let named = Some(":danger-full-access");
    let off = json!({"disabled": true});
    assert_eq!(
        permissions(named, "danger_full_access", false, off),
        "No Sandbox (Ask for approval)"
    );
    let never = json!({"disabled": true, "approval": "never"});
    assert_eq!(
        permissions(named, "danger_full_access", false, never.clone()),
        "Full Access"
    );
    // without a named profile, `never` over no sandbox is full access too
    assert_eq!(
        permissions(None, "danger_full_access", false, never),
        "Full Access"
    );
}

// ORACLE status/card.rs status_approval_label
#[test]
fn a_policy_other_than_on_request_names_itself() {
    assert_eq!(
        permissions(
            None,
            "workspace",
            true,
            json!({"approval": "unless_trusted"})
        ),
        "Custom (workspace with network access, untrusted)"
    );
}

// ORACLE status/helpers.rs compose_model_display
#[test]
fn the_model_details_name_the_effort_and_the_summaries() {
    let model = |reasoning: Value| {
        let rows = show(json!({"model": "m", "reasoning": reasoning}));
        value(&rows, "Model:").expect("a model row")
    };
    assert_eq!(
        model(json!({"effort": "High", "summary": "detailed"})),
        "m (reasoning high, summaries detailed)"
    );
    assert_eq!(
        model(json!({"effort": "none", "summary": " OFF "})),
        "m (reasoning none, summaries off)"
    );
    // a remote session leaves the summaries to the server
    assert_eq!(model(json!({"effort": "medium"})), "m (reasoning medium)");
    // a model with no reasoning settings has no parenthesis
    assert_eq!(
        value(&show(json!({"model": "m"})), "Model:").as_deref(),
        Some("m")
    );
}

// ORACLE status/card.rs: no token row for a ChatGPT account; the fork row needs the session's
// own id.
#[test]
fn the_card_hides_token_usage_for_chatgpt_accounts_and_forks_need_a_session() {
    let tokens = |patch: Value| value(&show(patch), "Token usage:").is_some();
    assert!(tokens(json!({})));
    assert!(!tokens(json!({"account": {"chat_gpt": {"plan": "pro"}}})));
    assert!(tokens(json!({"account": "api_key"})));
    let fork = |patch: Value| value(&show(patch), "Forked from:");
    assert_eq!(fork(json!({"forked_from": "a"})), None);
    assert_eq!(
        fork(json!({"session_id": "s", "forked_from": "a"})).as_deref(),
        Some("a")
    );
}
