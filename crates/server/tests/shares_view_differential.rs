use std::collections::HashMap;

use mastodon::app::views::shares::show;

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/shares.json")).expect("fixture parses")
}

const INITIAL_STATE: &str = "<script id=\"initial-state\" type=\"application/json\">STATE</script>";
const SHARE_TAG: &str = "<script src=\"/packs/share.tsx\"></script>";

#[test]
fn the_share_page_matches_the_haml_oracle() {
    let cases = oracle();

    for (name, locale) in [("show", "en"), ("show_locale", "pt-BR")] {
        assert_eq!(show::render(locale), cases[name], "{name}");
        assert_eq!(
            show::header_tags(INITIAL_STATE, SHARE_TAG),
            cases[&format!("{name}_header_tags")],
            "{name} header tags"
        );
    }
}
