use std::collections::HashMap;

use mastodon::app::views::admin::accounts::field;

use crate::support::views::assets_without_role;

#[derive(serde::Deserialize)]
struct Case {
    body: String,
}

fn oracle() -> HashMap<String, Case> {
    serde_json::from_str(include_str!("fixtures/admin_accounts.json")).expect("fixture parses")
}

#[test]
fn account_fields_match_the_haml_oracle() {
    let cases = oracle();
    assert_eq!(
        field::render(&field::Field {
            name: "Website",
            formatted_name: "Website",
            value: "https://example.com",
            verified: true,
            verified_title: "Ownership of this link was checked on Nov 14, 2023",
            assets: assets_without_role(),
            formatted_value: "https://example.com",
        }),
        cases["field_verified"].body
    );
    assert_eq!(
        field::render(&field::Field {
            name: "Pronouns",
            formatted_name: "Pronouns",
            value: "they/them",
            verified: false,
            verified_title: "",
            assets: assets_without_role(),
            formatted_value: "they/them",
        }),
        cases["field_unverified"].body
    );
}
