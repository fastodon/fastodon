use std::collections::HashMap;

use mastodon::app::views::admin::follow_recommendations::account::{self, Account};
use mastodon::app::views::admin::follow_recommendations::show::{self, Show};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_follow_recommendations.json"))
        .expect("fixture parses")
}

const NOTHING_HERE: &str = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";
const PATH: &str = "/admin/follow_recommendations";

fn items() -> Vec<String> {
    vec![
        account::render(&Account {
            locale: "en",
            id: 1,
            account_link: "<div class=\"account account--minimal\">ACCOUNT 1</div>",
            statuses_count: 120,
            followers_count: 4500,
            statuses_display: "120",
            followers_display: "4500",
            last_status_at: Some(("2023-11-14", "Nov 14, 2023")),
        }),
        account::render(&Account {
            locale: "en",
            id: 2,
            account_link: "<div class=\"account account--minimal\">ACCOUNT 2</div>",
            statuses_count: 3,
            followers_count: 12,
            statuses_display: "3",
            followers_display: "12",
            last_status_at: None,
        }),
    ]
}

fn languages() -> Vec<(String, String)> {
    vec![
        ("English".to_owned(), "en".to_owned()),
        ("French".to_owned(), "fr".to_owned()),
    ]
}

fn status_links() -> Vec<String> {
    vec![
        "<a href=\"/admin/follow_recommendations?\">Active</a>".to_owned(),
        "<a href=\"/admin/follow_recommendations?status=suppressed\">Suppressed</a>".to_owned(),
    ]
}

fn page(
    items: &[String],
    carried: &[(String, String)],
    language: &str,
    suppressed: bool,
    can: bool,
) -> String {
    show::render(&Show {
        locale: "en",
        path: PATH,
        authenticity_token: None,
        carried,
        languages: &languages(),
        language,
        status_links: &status_links(),
        suppressed,
        can_suppress: can,
        can_unsuppress: can,
        assets: crate::support::views::assets_class_first(),
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

#[test]
fn the_admin_follow_recommendations_view_matches_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["empty"];
    assert_eq!(show::page_title("en"), empty.page_title);
    assert_eq!(page(&[], &[], "en", false, true), empty.body);
    assert_eq!(page(&items(), &[], "en", false, true), cases["active"].body);

    let carried = vec![
        ("status".to_owned(), "suppressed".to_owned()),
        ("order".to_owned(), "active".to_owned()),
    ];
    assert_eq!(
        page(&items(), &carried, "fr", true, true),
        cases["suppressed"].body
    );
    assert_eq!(
        page(&items(), &[], "en", false, false),
        cases["read_only"].body
    );
}
