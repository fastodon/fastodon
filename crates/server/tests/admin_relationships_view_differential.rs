use std::collections::HashMap;

use mastodon::app::views::admin::accounts::account;
use mastodon::app::views::admin::relationships::index;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_relationships.json")).expect("fixture parses")
}

const NOTHING_HERE: &str = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";
const TIMESTAMP: &str =
    "<time class=\"relative-formatted\" datetime=\"2023-11-14T22:13:20Z\">Nov 14</time>";

fn account_link(id: i64, acct: &str) -> String {
    format!("<a class=\"name-tag\" href=\"/admin/accounts/{id}\">{acct}</a>")
}

fn email_link(domain: &str, email: &str) -> String {
    format!("<a title=\"{email}\" href=\"/admin/accounts?email=%25%40{domain}\">{domain}</a>")
}

fn items() -> Vec<String> {
    vec![
        account::render(&account::Account {
            locale: "en",
            id: 1,
            selectable: true,
            unavailable: false,
            user_pending: false,
            user_unconfirmed: false,
            local: true,
            account_link: &account_link(1, "alice"),
            statuses_count: 42,
            followers_count: 7,
            timestamp: TIMESTAMP,
            email_link: Some(&email_link("example.test", "alice@example.test")),
            ip: "203.0.113.5",
            invite_request_text: None,
            friendly_statuses_count: "42",
            friendly_followers_count: "7",
        }),
        account::render(&account::Account {
            locale: "en",
            id: 2,
            selectable: true,
            unavailable: false,
            user_pending: false,
            user_unconfirmed: false,
            local: false,
            account_link: &account_link(2, "bob@remote.example"),
            statuses_count: 3,
            followers_count: 1,
            timestamp: TIMESTAMP,
            email_link: None,
            ip: "203.0.113.5",
            invite_request_text: None,
            friendly_statuses_count: "3",
            friendly_followers_count: "1",
        }),
        account::render(&account::Account {
            locale: "en",
            id: 3,
            selectable: true,
            unavailable: false,
            user_pending: true,
            user_unconfirmed: false,
            local: true,
            account_link: &account_link(3, "pending"),
            statuses_count: 0,
            followers_count: 0,
            timestamp: TIMESTAMP,
            email_link: Some(&email_link("example.test", "pending@example.test")),
            ip: "203.0.113.5",
            invite_request_text: Some("Please let me in"),
            friendly_statuses_count: "0",
            friendly_followers_count: "0",
        }),
        account::render(&account::Account {
            locale: "en",
            id: 4,
            selectable: true,
            unavailable: true,
            user_pending: false,
            user_unconfirmed: false,
            local: true,
            account_link: &account_link(4, "suspended"),
            statuses_count: 5,
            followers_count: 2,
            timestamp: TIMESTAMP,
            email_link: None,
            ip: "203.0.113.5",
            invite_request_text: None,
            friendly_statuses_count: "5",
            friendly_followers_count: "2",
        }),
    ]
}

fn relationship_links() -> Vec<String> {
    vec![
        "<a href=\"?\">Following</a>".to_owned(),
        "<a href=\"?relationship=followed_by\">Followers</a>".to_owned(),
        "<a href=\"?relationship=mutual\">Mutual</a>".to_owned(),
        "<a href=\"?relationship=invited\">Invited</a>".to_owned(),
    ]
}

fn location_links() -> Vec<String> {
    vec![
        "<a href=\"?\">All</a>".to_owned(),
        "<a href=\"?location=local\">Local</a>".to_owned(),
        "<a href=\"?location=remote\">Remote</a>".to_owned(),
    ]
}

fn page(items: &[String]) -> String {
    index::render(&index::Index {
        locale: "en",
        batch_path: "/admin/accounts/batch",
        authenticity_token: None,
        relationship_links: &relationship_links(),
        location_links: &location_links(),
        back_path: "/admin/accounts/9",
        assets: crate::support::views::assets(),
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

#[test]
fn the_admin_relationships_views_match_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(
        index::page_title("en", "target"),
        cases["index_empty"].page_title
    );
    assert_eq!(page(&[]), cases["index_empty"].body);
    assert_eq!(page(&items()), cases["index"].body);
    assert_eq!(page(&items()), cases["index_filtered"].body);
}
