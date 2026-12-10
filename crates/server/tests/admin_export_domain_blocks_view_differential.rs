use std::collections::HashMap;

use mastodon::app::views::admin::export_domain_allows::new::New;
use mastodon::app::views::admin::export_domain_blocks::domain_block::{self, DomainBlock};
use mastodon::app::views::admin::export_domain_blocks::import::{self, Import};
use mastodon::app::views::admin::export_domain_blocks::new as new_view;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_export_domain_blocks.json"))
        .expect("fixture parses")
}

const NOTHING_HERE: &str = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";

fn items() -> Vec<String> {
    vec![
        domain_block::render(&DomainBlock {
            locale: "en",
            index: 0,
            domain: "evil.example",
            severity: "suspend",
            reject_media: false,
            reject_reports: false,
            obfuscate: false,
            private_comment: Some("Imported"),
            public_comment: Some("Spam"),
            policies: "Suspend",
            existing_relationships: false,
            assets: crate::support::views::assets_class_first(),
        }),
        domain_block::render(&DomainBlock {
            locale: "en",
            index: 1,
            domain: "noisy.example",
            severity: "silence",
            reject_media: true,
            reject_reports: false,
            obfuscate: false,
            private_comment: Some("Imported"),
            public_comment: None,
            policies: "Limit · Reject media",
            existing_relationships: true,
            assets: crate::support::views::assets_class_first(),
        }),
    ]
}

#[test]
fn the_admin_export_domain_blocks_views_match_the_haml_oracle() {
    let cases = oracle();

    let new_case = &cases["new"];
    assert_eq!(new_view::page_title("en"), new_case.page_title);
    assert_eq!(
        new_view::render(&New {
            locale: "en",
            url: "/admin/export_domain_blocks/import",
            authenticity_token: None,
        }),
        new_case.body
    );

    let empty = &cases["import_empty"];
    assert_eq!(import::page_title("en"), empty.page_title);
    assert_eq!(
        import::render(&Import {
            locale: "en",
            batch_path: "/admin/domain_blocks/batch",
            authenticity_token: None,
            global_private_comment: None,
            assets: crate::support::views::assets_class_first(),
            items: &[],
            nothing_here: NOTHING_HERE,
        }),
        empty.body
    );

    assert_eq!(
        import::render(&Import {
            locale: "en",
            batch_path: "/admin/domain_blocks/batch",
            authenticity_token: None,
            global_private_comment: Some("Imported from blocklist.csv on 2026-08-06"),
            assets: crate::support::views::assets_class_first(),
            items: &items(),
            nothing_here: NOTHING_HERE,
        }),
        cases["import"].body
    );
}
