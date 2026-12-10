use crate::support::views::{assets_class_first, symbol_class_first};
use std::collections::HashMap;

use mastodon::app::views::admin::relays::index::{self, Index};
use mastodon::app::views::admin::relays::new::{self, New};
use mastodon::app::views::admin::relays::relay::{self, Relay, Status};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_relays.json")).expect("fixture parses")
}

fn link(icon: &str, label: &str, path: &str, method: &str) -> String {
    format!(
        "<a data-confirm=\"Are you sure?\" class=\"table-action-link\" rel=\"nofollow\" \
         data-method=\"{method}\" href=\"{path}\">{}{label}</a>",
        symbol_class_first(icon)
    )
}

struct Row {
    id: i64,
    name: &'static str,
    uri: &'static str,
    status: Status,
    bidirectional: bool,
    requires_opt_in: bool,
}

fn items() -> Vec<String> {
    let rows = [
        Row {
            id: 1,
            name: "Relay & friends",
            uri: "https://relay.example/actor",
            status: Status::Accepted,
            bidirectional: true,
            requires_opt_in: false,
        },
        Row {
            id: 2,
            name: "Pending relay",
            uri: "https://pending.example/actor",
            status: Status::Pending,
            bidirectional: false,
            requires_opt_in: false,
        },
        Row {
            id: 3,
            name: "",
            uri: "https://idle.example/actor",
            status: Status::Other,
            bidirectional: true,
            requires_opt_in: true,
        },
        Row {
            id: 4,
            name: "Rejected <relay>",
            uri: "https://rejected.example/actor",
            status: Status::Other,
            bidirectional: false,
            requires_opt_in: true,
        },
    ];
    rows.iter()
        .map(|row| {
            let id = row.id;
            let toggle = match row.status {
                Status::Accepted => link(
                    "power_off",
                    "Disable",
                    &format!("/admin/relays/{id}/disable"),
                    "post",
                ),
                Status::Pending => String::new(),
                Status::Other => link(
                    "power_off",
                    "Enable",
                    &format!("/admin/relays/{id}/enable"),
                    "post",
                ),
            };
            relay::render(&Relay {
                locale: "en",
                display_name: row.name,
                uri: row.uri,
                bidirectional: row.bidirectional,
                requires_opt_in: row.requires_opt_in,
                status: row.status,
                assets: assets_class_first(),
                toggle_link: &toggle,
                delete_link: &link("close", "Delete", &format!("/admin/relays/{id}"), "delete"),
            })
        })
        .collect()
}

fn new_form(
    acct: Option<&str>,
    errors: &[String],
    direction: &str,
    requires_opt_in: bool,
) -> String {
    let messages = mastodon::app::views::shared::error_messages::render("en", errors.len(), &[]);
    new::render(&New {
        locale: "en",
        url: "/admin/relays",
        authenticity_token: None,
        acct,
        acct_errors: errors,
        direction,
        requires_opt_in,
        error_messages: if errors.is_empty() { "" } else { &messages },
    })
}

#[test]
fn the_admin_relays_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            items: &[]
        }),
        empty.body
    );
    assert_eq!(
        index::heading_actions("en", true, "/admin/relays/new"),
        "<a class=\"button button--block\" href=\"/admin/relays/new\">Setup a relay connection</a>\n"
    );
    assert_eq!(
        index::render(&Index {
            locale: "en",
            items: &items()
        }),
        cases["index"].body
    );

    let new_case = &cases["new"];
    assert_eq!(new::page_title("en"), new_case.page_title);
    assert_eq!(new_form(None, &[], "bidirectional", false), new_case.body);
    assert_eq!(
        new_form(
            Some(""),
            &["can't be blank".to_owned()],
            "bidirectional",
            false
        ),
        cases["new_blank"].body
    );
    assert_eq!(
        new_form(
            Some("relay@relay.example"),
            &["Could not resolve relay actor from handle".to_owned()],
            "broadcast",
            true
        ),
        cases["new_unresolved"].body
    );
}
