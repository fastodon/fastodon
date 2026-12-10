use std::collections::HashMap;

use mastodon::app::views::admin::email_domain_blocks::email_domain_block::{
    self, EmailDomainBlock,
};
use mastodon::app::views::admin::email_domain_blocks::index::{self, Index};
use mastodon::app::views::admin::email_domain_blocks::new::{self, New};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_email_domain_blocks.json"))
        .expect("fixture parses")
}

const NOTHING_HERE: &str = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";

fn accounts_path(domain: &str) -> String {
    format!(
        "/admin/accounts?email={}",
        mastodon::vendor::action_view::url_encode(&format!("%@{domain}"))
    )
}

fn row(id: i64, domain: &str, parent: Option<&str>, attempts: i64, allow: bool) -> String {
    email_domain_block::render(&EmailDomainBlock {
        locale: "en",
        id,
        domain,
        accounts_path: &accounts_path(domain),
        parent_domain: parent,
        attempts,
        allow_with_approval: allow,
    })
}

fn page(items: &[String], domain: Option<&str>, page: &str) -> String {
    index::render(&Index {
        locale: "en",
        search_path: "/admin/email_domain_blocks",
        batch_path: "/admin/email_domain_blocks/batch",
        authenticity_token: None,
        domain,
        page,
        assets: crate::support::views::assets_class_first(),
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

#[test]
fn the_admin_email_domain_blocks_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::heading_actions("en", "/admin/email_domain_blocks/new"),
        empty.heading_actions
    );
    assert_eq!(page(&[], None, "1"), empty.body);

    let listed = vec![
        row(1, "spam.example", None, 7, false),
        row(2, "mx.spam.example", Some("spam.example"), 7, false),
        row(3, "approval.example", None, 0, true),
    ];
    assert_eq!(page(&listed, None, "1"), cases["index"].body);

    let filtered = vec![
        row(1, "spam.example", None, 7, false),
        row(2, "mx.spam.example", Some("spam.example"), 7, false),
    ];
    assert_eq!(
        page(&filtered, Some("spam"), "2"),
        cases["index_filtered"].body
    );

    let new_case = &cases["new"];
    assert_eq!(new::page_title("en"), new_case.page_title);
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/admin/email_domain_blocks",
            authenticity_token: None,
            domain: None,
            allow_with_approval: false,
            domain_errors: &[],
            error_messages: "",
            resolved_records: None,
        }),
        new_case.body
    );

    let records = vec!["mx1.spam.example".to_owned(), "mx2.spam.example".to_owned()];
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/admin/email_domain_blocks",
            authenticity_token: None,
            domain: Some("spam.example"),
            allow_with_approval: false,
            domain_errors: &[],
            error_messages: "",
            resolved_records: Some(&records),
        }),
        cases["new_resolved"].body
    );

    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/admin/email_domain_blocks",
            authenticity_token: None,
            domain: Some("spam.example"),
            allow_with_approval: false,
            domain_errors: &[],
            error_messages: "",
            resolved_records: Some(&[]),
        }),
        cases["new_resolved_empty"].body
    );
}
