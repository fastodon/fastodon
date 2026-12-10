use crate::support::views::assets_without_role;
use std::collections::HashMap;

use mastodon::app::views::admin::accounts::remote_account;

#[derive(serde::Deserialize)]
struct Case {
    body: String,
}

fn oracle() -> HashMap<String, Case> {
    serde_json::from_str(include_str!("fixtures/admin_accounts.json")).expect("fixture parses")
}

fn table_link(icon: &str, label: &str, path: &str) -> String {
    mastodon::app::helpers::admin_helpers::filter_helper::table_link_to(
        assets_without_role(),
        icon,
        label,
        path,
        &[],
    )
}

#[test]
fn remote_account_rows_match_the_haml_oracle() {
    let cases = oracle();
    let domain = table_link(
        "search",
        "View summary for domain",
        "/admin/instances/remote.example",
    );
    let add = table_link(
        "hide_source",
        "Add new domain block",
        "/admin/domain_blocks/new?_domain=remote.example",
    );
    assert_eq!(
        remote_account::render(&remote_account::RemoteAccount {
            locale: "en",
            inbox_url: "https://remote.example/inbox",
            shared_inbox_url: "https://remote.example/shared",
            inbox_available: true,
            shared_inbox_available: true,
            assets: assets_without_role(),
            domain_link: &domain,
            add_domain_block_link: Some(&add),
        }),
        cases["remote_account"].body
    );

    let blocked = table_link(
        "search",
        "View domain block",
        "/admin/instances/blocked.example",
    );
    assert_eq!(
        remote_account::render(&remote_account::RemoteAccount {
            locale: "en",
            inbox_url: "https://down.example/inbox",
            shared_inbox_url: "https://down.example/shared",
            inbox_available: false,
            shared_inbox_available: false,
            assets: assets_without_role(),
            domain_link: &blocked,
            add_domain_block_link: None,
        }),
        cases["remote_account_blocked"].body
    );
}
