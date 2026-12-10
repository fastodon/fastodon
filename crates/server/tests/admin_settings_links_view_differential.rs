use std::collections::HashMap;

use mastodon::app::views::admin::settings::links::{self, Links};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/admin_settings_links.json"))
        .expect("fixture parses")
}

#[test]
fn the_admin_settings_links_match_the_haml_oracle() {
    let cases = oracle();
    for (key, expected) in cases {
        assert_eq!(
            links::render(&Links {
                locale: "en",
                current_path: &links::path(&key),
                assets: crate::support::views::assets_class_first(),
            }),
            expected,
            "{key}"
        );
    }
}
