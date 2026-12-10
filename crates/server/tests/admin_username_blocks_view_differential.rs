use std::collections::HashMap;

use mastodon::app::views::admin::username_blocks::edit::{self, Edit};
use mastodon::app::views::admin::username_blocks::form::{self, FormFields};
use mastodon::app::views::admin::username_blocks::index::{self, Index};
use mastodon::app::views::admin::username_blocks::new::{self, New};
use mastodon::app::views::admin::username_blocks::username_block::{self, UsernameBlock};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_username_blocks.json"))
        .expect("fixture parses")
}

const NOTHING_HERE: &str = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";

fn items() -> Vec<String> {
    let rows: [(i64, &str, bool, bool); 2] = [(1, "admin", true, false), (2, "spam", false, true)];
    rows.iter()
        .map(|(id, username, exact, allow)| {
            username_block::render(&UsernameBlock {
                locale: "en",
                id: *id,
                username,
                exact: *exact,
                allow_with_approval: *allow,
                edit_path: &format!("/admin/username_blocks/{id}/edit"),
            })
        })
        .collect()
}

fn page(items: &[String]) -> String {
    index::render(&Index {
        locale: "en",
        batch_path: "/admin/username_blocks/batch",
        authenticity_token: None,
        page: "1",
        assets: crate::support::views::assets_class_first(),
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

#[test]
fn the_admin_username_blocks_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::heading_actions("en", "/admin/username_blocks/new"),
        empty.heading_actions
    );
    assert_eq!(page(&[]), empty.body);
    assert_eq!(page(&items()), cases["index"].body);

    let blank = form::render(&FormFields {
        locale: "en",
        username: None,
        comparison: "equals",
        allow_with_approval: false,
        username_errors: &[],
    });
    let new_case = &cases["new"];
    assert_eq!(new::page_title("en"), new_case.page_title);
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/admin/username_blocks",
            authenticity_token: None,
            error_messages: "",
            fields: &blank,
        }),
        new_case.body
    );

    let filled = form::render(&FormFields {
        locale: "en",
        username: Some("admin"),
        comparison: "equals",
        allow_with_approval: false,
        username_errors: &[],
    });
    let edit_case = &cases["edit"];
    assert_eq!(edit::page_title("en"), edit_case.page_title);
    assert_eq!(
        edit::render(&Edit {
            locale: "en",
            url: "/admin/username_blocks/1",
            authenticity_token: None,
            persisted_id: 1,
            error_messages: "",
            fields: &filled,
        }),
        edit_case.body
    );
}
