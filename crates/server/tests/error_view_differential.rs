use std::collections::HashMap;

use mastodon::app::views::errors;
use mastodon::app::views::layouts::error::{render, Layout};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/errors.json")).expect("fixture parses")
}

#[test]
fn every_error_page_matches_the_haml_oracle() {
    let cases = oracle();

    for code in errors::CODES {
        let page_title = errors::page_title("en", code);
        let content = errors::content("en", code);
        let rendered = render(&Layout {
            locale: "en",
            page_title: &page_title,
            site_title: "Mastodon",
            vite_polyfills_tag: Some("<script src=\"/packs/polyfills.js\"></script>"),
            vite_theme_selection_tag: "<script src=\"/packs/theme-selection.ts\"></script>",
            theme_style_tags: "<link rel=\"stylesheet\" href=\"/packs/default.css\" />",
            vite_error_tag: "<script src=\"/packs/error.ts\"></script>",
            content: &content,
        });
        assert_eq!(rendered, cases[&code.to_string()], "errors/{code}");
    }
}
