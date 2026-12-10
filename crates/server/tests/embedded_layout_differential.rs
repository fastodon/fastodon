use std::collections::HashMap;

use mastodon::app::views::layouts::embedded::{render, Layout};
use mastodon::app::views::layouts::helper_frame;

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/embedded_layouts.json")).expect("fixture parses")
}

fn base<'a>() -> Layout<'a> {
    Layout {
        locale: "en",
        cdn_host: None,
        storage_host: None,
        javascript_inline_tag: "<script type=\"text/javascript\">INLINE</script>",
        vite_polyfills_tag: Some("<script src=\"/packs/polyfills.js\"></script>"),
        theme_style_tags: "<link rel=\"stylesheet\" href=\"/packs/default.css\" />",
        vite_preload_locale: "<link rel=\"modulepreload\" href=\"/packs/en.json\">",
        initial_state: "<script id=\"initial-state\" type=\"application/json\">STATE</script>",
        vite_embed_tag: "<script src=\"/packs/embed.tsx\"></script>",
        content: "<div class=\"status\">EMBED</div>\n",
        csp_nonce: "NONCE123",
    }
}

#[test]
fn the_embedded_and_helper_frame_layouts_match_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(render(&base()), cases["embedded"]);
    assert_eq!(
        render(&Layout {
            cdn_host: Some("https://cdn.example"),
            storage_host: Some("https://files.example"),
            ..base()
        }),
        cases["embedded_hosts"]
    );
    assert_eq!(
        mastodon::app::views::statuses::embed::render("en", 42),
        cases["status_embed"]
    );

    assert_eq!(helper_frame::render(""), cases["helper_frame"]);
    assert_eq!(
        helper_frame::render("<meta name=\"extra\">"),
        cases["helper_frame_tags"]
    );
}
