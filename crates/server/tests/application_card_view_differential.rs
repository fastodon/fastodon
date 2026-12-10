use std::collections::HashMap;

use mastodon::app::views::application::card::{self, Card};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/application_card.json")).expect("fixture parses")
}

const HEADER: &str = "https://local.example/headers/original/missing.png";
const AVATAR: &str = "https://local.example/avatars/original/missing.png";

fn base<'a>() -> Card<'a> {
    Card {
        url: "https://local.example/@alice",
        compact: false,
        header_url: HEADER,
        avatar_url: AVATAR,
        display_name: "Alice &lt;3",
        acct: "@alice@local.example",
        locked: false,
        assets: crate::support::views::assets_class_first(),
    }
}

#[test]
fn the_account_card_partial_matches_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(card::render(&base()), cases["local"]);
    assert_eq!(
        card::render(&Card {
            compact: true,
            ..base()
        }),
        cases["local_compact"]
    );
    assert_eq!(
        card::render(&Card {
            locked: true,
            ..base()
        }),
        cases["locked"]
    );
    assert_eq!(
        card::render(&Card {
            url: "https://other.example/@alice",
            display_name: "alice",
            acct: "@alice@other.example",
            ..base()
        }),
        cases["remote"]
    );
    assert_eq!(
        card::render(&Card {
            url: "https://other.example/@alice",
            compact: true,
            acct: "@alice@other.example",
            ..base()
        }),
        cases["remote_compact"]
    );
}
