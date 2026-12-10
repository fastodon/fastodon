use std::collections::HashMap;

use mastodon::app::views::admin::domain_blocks::form::Fields;
use mastodon::app::views::admin::domain_blocks::{confirm_suspension, edit, form, new};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_domain_blocks.json")).expect("fixture parses")
}

fn none(_: &str) -> Vec<String> {
    Vec::new()
}

#[test]
fn the_admin_domain_blocks_views_match_the_haml_oracle() {
    let cases = oracle();

    let blank = Fields {
        locale: "en",
        persisted: false,
        domain: None,
        severity: "silence",
        reject_media: false,
        reject_reports: false,
        obfuscate: false,
        private_comment: None,
        public_comment: None,
        errors: &none,
    };
    let new_case = &cases["new"];
    assert_eq!(new::page_title("en"), new_case.page_title);
    assert_eq!(
        new::render(&new::New {
            url: "/admin/domain_blocks",
            authenticity_token: None,
            error_messages: "",
            fields: &blank,
        }),
        new_case.body
    );

    let prefilled = Fields {
        domain: Some("prefill.example"),
        ..blank
    };
    assert_eq!(
        new::render(&new::New {
            url: "/admin/domain_blocks",
            authenticity_token: None,
            error_messages: "",
            fields: &prefilled,
        }),
        cases["new_prefilled"].body
    );

    let existing = Fields {
        locale: "en",
        persisted: true,
        domain: Some("blocked.example"),
        severity: "suspend",
        reject_media: true,
        reject_reports: false,
        obfuscate: true,
        private_comment: Some("internal note"),
        public_comment: Some("spam"),
        errors: &none,
    };
    let edit_case = &cases["edit"];
    assert_eq!(edit::page_title("en"), edit_case.page_title);
    assert_eq!(
        edit::render(&edit::Edit {
            id: 3,
            url: "/admin/domain_blocks/3",
            authenticity_token: None,
            error_messages: "",
            fields: &existing,
        }),
        edit_case.body
    );

    let values: Vec<(&str, String)> = vec![
        ("domain", "blocked.example".to_owned()),
        ("severity", "suspend".to_owned()),
        ("reject_media", "true".to_owned()),
        ("reject_reports", "false".to_owned()),
        ("obfuscate", "true".to_owned()),
        ("private_comment", "internal note".to_owned()),
        ("public_comment", "spam".to_owned()),
    ];
    let confirm_case = &cases["confirm_suspension"];
    assert_eq!(
        confirm_suspension::page_title("en", "blocked.example"),
        confirm_case.page_title
    );
    assert_eq!(
        confirm_suspension::render(&confirm_suspension::ConfirmSuspension {
            locale: "en",
            id: Some(3),
            url: "/admin/domain_blocks",
            cancel_path: "/admin/instances",
            authenticity_token: None,
            unicode_domain: "blocked.example",
            values: &values,
            impact_report: "<div data-admin-component=\"ImpactReport\" \
                            data-props=\"{&quot;domain&quot;:&quot;blocked.example&quot;}\"></div>",
        }),
        confirm_case.body
    );

    assert!(form::render(&blank).contains("domain_block[domain]"));
}
