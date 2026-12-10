use std::collections::HashMap;

use mastodon::app::views::redirects::show::{self, Show};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/redirects.json")).expect("fixture parses")
}

const LOGO: &str = "<img alt=\"Mastodon\" class=\"logo logo--icon\" src=\"/packs/logo.svg\">";

fn page(path: &str) -> String {
    show::render(&Show {
        locale: "en",
        domain: "example.test",
        redirect_path: path,
        root_path: "/",
        logo: LOGO,
    })
}

#[test]
fn the_redirect_interstitial_matches_the_haml_oracle() {
    let cases = oracle();

    for (name, path) in [
        ("show", "https://remote.example/@alice"),
        ("show_escaped", "https://remote.example/@alice?a=1&b=2"),
    ] {
        assert_eq!(page(path), cases[name], "{name}");
        assert_eq!(
            show::header_tags(path),
            cases[&format!("{name}_header_tags")],
            "{name} header tags"
        );
        assert_eq!(show::BODY_CLASSES, cases[&format!("{name}_body_classes")]);
    }
}
