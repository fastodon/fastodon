use std::collections::HashMap;

use mastodon::app::views::admin::account_warnings::account_warning::{
    self, AccountWarning, AppealStatus,
};

#[derive(serde::Deserialize)]
struct Case {
    body: String,
}

fn oracle() -> HashMap<String, Case> {
    serde_json::from_str(include_str!("fixtures/admin_accounts.json")).expect("fixture parses")
}

fn warning(
    id: i64,
    action: &'static str,
    author: Option<&'static str>,
    overruled: bool,
    report_id: Option<i64>,
    appeal_status: Option<AppealStatus>,
) -> AccountWarning<'static> {
    AccountWarning {
        locale: "en",
        id,
        action,
        author,
        target: "alice",
        overruled,
        report_id,
        appeal_status,
        created_at_iso8601: "2023-11-15T10:30:00Z",
        created_at_label: "Nov 15, 2023",
        assets: crate::support::views::assets_without_role(),
    }
}

#[test]
fn account_warning_rows_match_the_haml_oracle() {
    let cases = oracle();
    assert_eq!(
        account_warning::render(&warning(
            21,
            "disable",
            Some("moderator"),
            false,
            Some(44),
            None
        )),
        cases["account_warning_report"].body
    );
    assert_eq!(
        account_warning::render(&warning(22, "suspend", Some("moderator"), true, None, None)),
        cases["account_warning_overruled"].body
    );
    assert_eq!(
        account_warning::render(&warning(
            23,
            "silence",
            None,
            false,
            None,
            Some(AppealStatus::Pending),
        )),
        cases["account_warning_pending"].body
    );
    assert_eq!(
        account_warning::render(&warning(
            24,
            "sensitive",
            Some("moderator"),
            false,
            None,
            Some(AppealStatus::Rejected),
        )),
        cases["account_warning_rejected"].body
    );
}
