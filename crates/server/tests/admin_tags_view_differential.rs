use std::collections::HashMap;

use mastodon::app::views::admin::tags::index::{self, Index};
use mastodon::app::views::admin::tags::show::{self, Show};
use mastodon::app::views::admin::tags::tag::{self, Tag};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_tags.json")).expect("fixture parses")
}

const NOTHING_HERE: &str =
    "<div class=\"nothing-here nothing-here--under-tabs nothing-here--no-toolbar\">NOTHING</div>";
const TAG_URL: &str = "https://cb6e6126.ngrok.io/tags/mastodon";

const TAGS: [(i64, &str, bool, bool, bool, bool); 4] = [
    (1, "mastodon", true, true, false, false),
    (2, "spam", false, false, false, false),
    (3, "pending", true, false, true, false),
    (4, "requested", true, false, true, true),
];

fn none(_: &str) -> Vec<String> {
    Vec::new()
}

fn items() -> Vec<String> {
    TAGS.iter()
        .map(
            |(id, name, usable, trendable, requires_review, requested_review)| {
                tag::render(&Tag {
                    locale: "en",
                    id: *id,
                    formatted_name: &format!("#{name}"),
                    usable: *usable,
                    trendable: *trendable,
                    requires_review: *requires_review,
                    requested_review: *requested_review,
                    tag_path: &format!("/admin/tags/{id}"),
                })
            },
        )
        .collect()
}

fn page(items: &[String], status: Option<&str>, order: Option<&str>, name: Option<&str>) -> String {
    index::render(&Index {
        locale: "en",
        search_url: "https://cb6e6126.ngrok.io/admin/tags",
        reset_path: "/admin/tags",
        status,
        order,
        name,
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

#[test]
fn the_admin_tags_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(page(&[], None, None, None), empty.body);
    assert_eq!(page(&items(), None, None, None), cases["index"].body);
    assert_eq!(
        page(&items(), Some("usable"), Some("oldest"), Some("mast")),
        cases["index_filtered"].body
    );

    let show_case = &cases["show"];
    assert_eq!(show::page_title("#mastodon"), show_case.page_title);
    assert_eq!(
        show::heading_actions("en", true, "2026-07-31 - 2026-08-06", TAG_URL),
        show_case.heading_actions
    );
    assert_eq!(
        show::render(&Show {
            locale: "en",
            tag_id: 1,
            formatted_name: "#mastodon",
            display_name: None,
            usable: true,
            trendable: true,
            listable: true,
            tag_path: "/admin/tags/1",
            tag_url: TAG_URL,
            start_at: "2026-07-31",
            end_at: "2026-08-06",
            dashboard: true,
            assets: crate::support::views::assets_class_first(),
            url: "/admin/tags/1",
            authenticity_token: None,
            error_messages: "",
            errors: &none,
            action_logs: &[],
            action_logs_path: "/admin/action_logs?target_tag=%23mastodon",
        }),
        show_case.body
    );

    assert_eq!(
        show::render(&Show {
            locale: "en",
            tag_id: 2,
            formatted_name: "#spam",
            display_name: None,
            usable: false,
            trendable: false,
            listable: false,
            tag_path: "/admin/tags/2",
            tag_url: "https://cb6e6126.ngrok.io/tags/spam",
            start_at: "2026-07-31",
            end_at: "2026-08-06",
            dashboard: false,
            assets: crate::support::views::assets_class_first(),
            url: "/admin/tags/2",
            authenticity_token: None,
            error_messages: "",
            errors: &none,
            action_logs: &[],
            action_logs_path: "/admin/action_logs?target_tag=%23mastodon",
        }),
        cases["show_no_dashboard"].body
    );
}
