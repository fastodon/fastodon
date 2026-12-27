use std::collections::HashMap;

use mastodon::app::helpers::admin_helpers::disputes_helper;
use mastodon::app::views::admin::disputes::appeals::appeal::{self, Appeal, Status};
use mastodon::app::views::admin::disputes::appeals::index::{self, Index};
use mastodon::app::views::views_i18n::t;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_appeals.json")).expect("fixture parses")
}

fn items() -> Vec<String> {
    let rows: [(i64, Status, bool, &str); 3] = [
        (10, Status::Pending, false, "suspend"),
        (20, Status::Approved, true, "silence"),
        (30, Status::Rejected, false, "disable"),
    ];
    rows.iter()
        .map(|(strike_id, status, has_report, action)| {
            let label = disputes_helper::render_label(
                t("en", &format!("admin.strikes.actions.{action}")),
                "alice",
                "bob",
            );
            appeal::render(&Appeal {
                locale: "en",
                strike_path: &format!("/admin/disputes/strikes/{strike_id}"),
                avatar_url: "/avatars/original/missing.png",
                action_label: &label,
                created_at_iso: "2023-11-14T22:13:20Z",
                created_at: "Nov 14, 2023, 22:13",
                has_report: *has_report,
                status: *status,
            })
        })
        .collect()
}

fn filter_links(count: &str) -> Vec<String> {
    vec![
        format!(
            "<a href=\"/admin/disputes/appeals?status=pending\">{}</a>",
            mastodon::app::views::admin::trends::pending_label("en", count)
        ),
        "<a href=\"/admin/disputes/appeals?status=approved\">Approved</a>".to_owned(),
        "<a href=\"/admin/disputes/appeals?status=rejected\">Rejected</a>".to_owned(),
    ]
}

#[test]
fn the_admin_appeals_index_matches_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            filter_links: &filter_links("0"),
            items: &[],
            pagination: "<!-- pagination -->",
        }),
        empty.body
    );

    assert_eq!(
        index::render(&Index {
            locale: "en",
            filter_links: &filter_links("1"),
            items: &items(),
            pagination: "<!-- pagination -->",
        }),
        cases["index"].body
    );
}
