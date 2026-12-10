use std::collections::HashMap;

use mastodon::app::views::admin::domain_allows::new::{self, New};
use mastodon::app::views::admin::export_domain_allows::new as export_new;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_domain_allows.json")).expect("fixture parses")
}

#[test]
fn the_admin_domain_allow_forms_match_the_haml_oracle() {
    let cases = oracle();

    let blank = &cases["new"];
    assert_eq!(new::page_title("en"), blank.page_title);
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/admin/domain_allows",
            authenticity_token: None,
            domain: None,
            domain_errors: &[],
            error_messages: "",
        }),
        blank.body
    );

    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/admin/domain_allows",
            authenticity_token: None,
            domain: Some("friend.example"),
            domain_errors: &[],
            error_messages: "",
        }),
        cases["new_prefilled"].body
    );

    let export = &cases["export_new"];
    assert_eq!(
        export_new::page_title("en", export_new::TITLE_KEY),
        export.page_title
    );
    assert_eq!(
        export_new::render(&export_new::New {
            locale: "en",
            url: "/admin/export_domain_allows/import",
            authenticity_token: None,
        }),
        export.body
    );
}
