use std::collections::HashMap;

use mastodon::app::views::severed_relationships::download;
use mastodon::app::views::severed_relationships::event::{self, Event};
use mastodon::app::views::severed_relationships::index::{self, Index};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/severed_relationships.json"))
        .expect("fixture parses")
}

#[test]
fn severed_relationships_index_matches_the_haml_oracle() {
    let cases = oracle();
    assert_eq!(index::page_title("en"), cases["empty"].page_title);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            events: &[],
        }),
        cases["empty"].body
    );

    let following = download::render(
        "en",
        crate::support::views::assets(),
        3,
        "/severed_relationships/11/following.csv",
    );
    let no_followers = download::render(
        "en",
        crate::support::views::assets(),
        0,
        "/severed_relationships/11/followers.csv",
    );
    let events = vec![
        event::render(&Event {
            locale: "en",
            iso8601: "2023-11-16T02:00:00Z",
            formatted: "Nov 16, 2023, 02:00",
            event_type: "domain_block",
            target_name: "bad.example",
            purged: false,
            following_download: &following,
            followers_download: &no_followers,
        }),
        event::render(&Event {
            locale: "en",
            iso8601: "2023-11-16T02:00:00Z",
            formatted: "Nov 16, 2023, 02:00",
            event_type: "account_suspension",
            target_name: "gone.example",
            purged: true,
            following_download: "",
            followers_download: "",
        }),
    ];
    assert_eq!(
        index::render(&Index {
            locale: "en",
            events: &events,
        }),
        cases["events"].body
    );
}
