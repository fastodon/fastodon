use crate::support::views::assets_without_role;
use std::collections::HashMap;

use mastodon::app::views::admin::accounts::index;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    #[serde(default)]
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_accounts.json")).expect("fixture parses")
}

fn render(params: HashMap<String, String>, items: Vec<String>, total_count: i64) -> String {
    let moderation_options = vec![
        ("Active".to_owned(), "active"),
        ("Silenced".to_owned(), "silenced"),
        ("Disabled".to_owned(), "disabled"),
        ("Suspended".to_owned(), "suspended"),
        ("Pending (2)".to_owned(), "pending"),
    ];
    let roles = vec![(2, "Moderator".to_owned()), (3, "Helper".to_owned())];
    index::render(&index::Index {
        locale: "en",
        search_url: "/admin/accounts",
        reset_path: "/admin/accounts",
        batch_path: "/admin/accounts/batch",
        authenticity_token: None,
        params: &params,
        moderation_options: &moderation_options,
        roles: &roles,
        any_pending: items.iter().any(|item| item.contains("id=\"7\"")),
        total_count,
        items: &items,
        nothing_here: "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>",
        pagination: "<pagination></pagination>",
        assets: assets_without_role(),
    })
}

#[test]
fn account_index_pages_match_the_haml_oracle() {
    let cases = oracle();
    assert_eq!(index::page_title("en"), cases["index_empty"].page_title);
    assert_eq!(
        render(HashMap::new(), Vec::new(), 0),
        cases["index_empty"].body
    );
    assert_eq!(
        render(
            HashMap::new(),
            vec![
                "<account-row id=\"7\"></account-row>".to_owned(),
                "<account-row id=\"8\"></account-row>".to_owned(),
            ],
            2,
        ),
        cases["index_populated"].body,
    );
    let params = [
        ("origin", "remote"),
        ("status", "silenced"),
        ("role_ids", "2"),
        ("order", "active"),
        ("by_domain", "remote.example"),
        ("username", "alice"),
        ("display_name", "Alice A"),
        ("email", "alice@example.com"),
        ("ip", "192.0.2.1"),
        ("page", "3"),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect();
    assert_eq!(
        render(
            params,
            vec!["<account-row id=\"9\"></account-row>".to_owned()],
            81,
        ),
        cases["index_filtered_paginated"].body,
    );
}
