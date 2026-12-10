use crate::support::views::assets_without_role;
use std::collections::HashMap;

use mastodon::app::views::auth::registrations::account_warning::{
    self, AccountWarning, AppealState,
};
use mastodon::app::views::auth::rule_translations::rule_translation::{self, RuleTranslation};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_registrations.json")).expect("fixture parses")
}

fn created_at() -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 4)
        .and_then(|date| date.and_hms_opt(5, 6, 7))
        .expect("valid timestamp")
}

fn warning(id: i64, action: &str, overruled: bool, appeal: AppealState) -> String {
    account_warning::render(&AccountWarning {
        locale: "en",
        path: &format!("/disputes/strikes/{id}"),
        action,
        overruled,
        appeal,
        created_at: created_at(),
        assets: assets_without_role(),
    })
}

#[test]
fn the_registration_partials_match_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(
        rule_translation::render(&RuleTranslation {
            locale: "en",
            text: "Be nice",
            hint: None,
            assets: assets_without_role(),
        }),
        cases["rule_translation"]
    );
    assert_eq!(
        rule_translation::render(&RuleTranslation {
            locale: "en",
            text: "Be nice & kind",
            hint: Some("Really <nice>"),
            assets: assets_without_role(),
        }),
        cases["rule_translation_hint"]
    );

    assert_eq!(
        warning(1, "suspend", false, AppealState::None),
        cases["account_warning_none"]
    );
    assert_eq!(
        warning(2, "silence", true, AppealState::None),
        cases["account_warning_overruled"]
    );
    assert_eq!(
        warning(3, "disable", false, AppealState::Pending),
        cases["account_warning_pending"]
    );
    assert_eq!(
        warning(4, "none", false, AppealState::Rejected),
        cases["account_warning_rejected"]
    );
}
