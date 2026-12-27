use std::collections::HashMap;

use mastodon::app::views::admin::ip_blocks::index::{self, Index};
use mastodon::app::views::admin::ip_blocks::ip_block::{self, IpBlock};
use mastodon::app::views::admin::ip_blocks::new::{self, New};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_ip_blocks.json")).expect("fixture parses")
}

const NOTHING_HERE: &str = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";

fn items() -> Vec<String> {
    let rows: [(i64, &str, &str, Option<&str>); 2] = [
        (1, "192.0.2.0/24", "no_access", Some("Spam source")),
        (2, "198.51.100.7/32", "sign_up_requires_approval", None),
    ];
    rows.iter()
        .map(|(id, cidr, severity, comment)| {
            ip_block::render(&IpBlock {
                id: *id,
                cidr,
                accounts_path: &format!(
                    "/admin/accounts?ip={}",
                    mastodon::vendor::action_view::url_encode(cidr)
                ),
                comment: *comment,
                severity_label: &ip_block::severity_label("en", severity),
            })
        })
        .collect()
}

fn page(items: &[String], can_destroy: bool) -> String {
    index::render(&Index {
        locale: "en",
        index_path: "/admin/ip_blocks",
        batch_path: "/admin/ip_blocks/batch",
        authenticity_token: None,
        page: "1",
        ip: None,
        can_destroy,
        assets: crate::support::views::assets_class_first(),
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

#[test]
fn the_admin_ip_blocks_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::heading_actions("en", true, "/admin/ip_blocks/new"),
        empty.heading_actions
    );
    assert_eq!(page(&[], true), empty.body);

    assert_eq!(page(&items(), true), cases["index"].body);
    assert_eq!(
        index::heading_actions("en", false, "/admin/ip_blocks/new"),
        cases["index_no_destroy"].heading_actions
    );
    assert_eq!(page(&items(), false), cases["index_no_destroy"].body);

    let new_case = &cases["new"];
    assert_eq!(new::page_title("en"), new_case.page_title);
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/admin/ip_blocks",
            authenticity_token: None,
            ip: Some(""),
            expires_in: Some(31_556_952),
            severity: Some("no_access"),
            comment: None,
            ip_errors: &[],
            severity_errors: &[],
            error_messages: "",
        }),
        new_case.body
    );
}
