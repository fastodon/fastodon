use mastodon::vendor::redcarpet::{self, Flags};
use serde_json::Value;

fn fixture() -> Value {
    let raw = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/redcarpet.json"
    ))
    .expect("the fixture is readable");
    serde_json::from_str(&raw).expect("the fixture is valid JSON")
}

#[test]
fn the_mastodon_renderer_matches_redcarpet() {
    let fixture = fixture();

    for case in fixture["cases"].as_array().expect("cases") {
        let input = case["input"].as_str().expect("input");
        let rendered = redcarpet::render(input.as_bytes(), Flags::default());

        assert_eq!(
            String::from_utf8_lossy(&rendered),
            case["plain"].as_str().expect("plain"),
            "Render::HTML for {input:?}"
        );
    }
}

#[test]
fn the_policy_renderer_matches_redcarpet_with_escape_html_and_no_images() {
    let fixture = fixture();
    let strict = mastodon::app::lib::markdown::strict_flags();

    for case in fixture["cases"].as_array().expect("cases") {
        let input = case["input"].as_str().expect("input");
        let rendered = redcarpet::render(input.as_bytes(), strict);

        assert_eq!(
            String::from_utf8_lossy(&rendered),
            case["strict"].as_str().expect("strict"),
            "Render::HTML.new(escape_html:, no_images:) for {input:?}"
        );
    }
}
