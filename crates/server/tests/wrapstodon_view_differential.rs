use mastodon::app::views::views_i18n::t_with;
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
struct Fixture {
    body: String,
    page_title: String,
    header_tags: String,
    force_color_scheme: String,
}

#[test]
fn wrapstodon_metadata_matches_source_fixture_shape() {
    let fixtures: HashMap<String, Fixture> =
        serde_json::from_str(include_str!("fixtures/wrapstodon.json")).unwrap();
    assert_eq!(
        t_with(
            "en",
            "wrapstodon.title",
            &[("name", "Alice"), ("year", "2025")]
        ),
        "Wrapstodon 2025 for Alice"
    );
    assert_eq!(
        t_with("en", "wrapstodon.description", &[("name", "Alice")]),
        "See how Alice used Mastodon this year!"
    );
    assert_eq!(
        mastodon::app::views::wrapstodon::show::body(
            "<script type=\"application/json\" id=\"wrapstodon-data\">{}</script>"
        ),
        fixtures["regular"].body
    );
    assert_eq!(fixtures["regular"].page_title, "Wrapstodon 2025 for Alice");
    assert_eq!(fixtures["regular"].force_color_scheme, "dark");
    assert_eq!(
        mastodon::app::views::wrapstodon::show::header_tags(
            "Wrapstodon 2025 for Alice",
            "See how Alice used Mastodon this year!",
            "Mastodon",
            "alice",
            None,
            "<script src=\"/packs/wrapstodon.tsx\"></script>",
        ),
        fixtures["regular"].header_tags
    );
    assert_eq!(
        mastodon::app::views::wrapstodon::show::header_tags(
            "Wrapstodon 2025 for Alice",
            "See how Alice used Mastodon this year!",
            "Mastodon",
            "alice",
            Some("/packs/images/archetypes/previews/oracle.jpg"),
            "<script src=\"/packs/wrapstodon.tsx\"></script>",
        ),
        fixtures["oracle"].header_tags
    );
}
