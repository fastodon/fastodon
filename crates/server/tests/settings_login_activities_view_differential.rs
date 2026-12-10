use std::collections::HashMap;

use mastodon::app::views::settings::login_activities::index::{self, Index};
use mastodon::app::views::settings::login_activities::login_activity::{self, LoginActivity};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    #[serde(default)]
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_login_activities.json"))
        .expect("fixture parses")
}

const PAGINATION: &str = "<!-- pagination -->";

fn at(seconds: i64) -> chrono::NaiveDateTime {
    chrono::DateTime::from_timestamp(seconds, 0)
        .expect("timestamp")
        .naive_utc()
}

fn entry(success: bool, title: &str, seconds: i64) -> String {
    login_activity::render(&LoginActivity {
        locale: "en",
        success,
        title,
        created_at: at(seconds),
        assets: crate::support::views::assets_class_first(),
    })
}

#[test]
fn the_settings_login_activities_views_match_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(
        entry(true, "title-1", 1_700_000_000),
        cases["activity_success"].body
    );
    assert_eq!(
        entry(false, "title-2", 1_700_003_600),
        cases["activity_failure"].body
    );

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            items: &[],
            pagination: PAGINATION,
        }),
        empty.body
    );

    let items = vec![
        entry(true, "title-1", 1_700_000_000),
        entry(false, "title-2", 1_700_003_600),
    ];
    assert_eq!(
        index::render(&Index {
            locale: "en",
            items: &items,
            pagination: PAGINATION,
        }),
        cases["index"].body
    );
}
