use std::collections::HashMap;

use mastodon::app::views::admin::software_updates::index::{self, Index};
use mastodon::app::views::admin::software_updates::software_update::{self, SoftwareUpdate};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_software_updates.json"))
        .expect("fixture parses")
}

const UPDATES: [(i64, &str, &str, bool); 3] = [
    (1, "4.6.4", "patch", true),
    (2, "4.7.0", "minor", false),
    (3, "5.0.0", "major", false),
];

fn release_notes(version: &str) -> String {
    format!("https://github.com/mastodon/mastodon/releases/tag/v{version}")
}

fn items() -> Vec<String> {
    UPDATES
        .iter()
        .map(|(id, version, kind, urgent)| {
            let link = format!(
                "<a class=\"table-action-link\" href=\"{}\">\
                 <svg class=\"icon material-link\" role=\"img\"></svg> Release notes</a>",
                release_notes(version)
            );
            software_update::render(&SoftwareUpdate {
                locale: "en",
                id: *id,
                version,
                kind,
                urgent: *urgent,
                end_of_support: None,
                today: chrono::NaiveDate::from_ymd_opt(2026, 8, 21).unwrap(),
                release_notes_link: &link,
            })
        })
        .collect()
}

#[test]
fn the_admin_software_updates_index_matches_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            items: &[],
            deprecation: None,
        }),
        empty.body
    );

    assert_eq!(
        index::render(&Index {
            locale: "en",
            items: &items(),
            deprecation: None,
        }),
        cases["index"].body
    );
}
