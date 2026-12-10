use std::collections::HashMap;

use mastodon::app::views::settings::verifications::show::{self, Show};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading: String,
    one_year_ago: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_verifications.json"))
        .expect("fixture parses")
}

const ERROR_MESSAGES: &str = "<div class=\"errors-stub\"></div>\n";
const NAVIGATION: &str = "<div class=\"nav-stub\"></div>\n";
const NOTICE: &str = "<div class=\"notice-stub\"></div>\n";
const LOGO: &str = "<svg class=\"logo logo--icon\"></svg>";

fn view<'a>(page: &'a Page, domains: &'a [String], links: &'a [String]) -> Show<'a> {
    Show {
        locale: "en",
        url: "/settings/verification",
        account_id: 7,
        authenticity_token: None,
        error_messages: ERROR_MESSAGES,
        profile_new_notice: NOTICE,
        account_url: "https://cb6e6126.ngrok.io/@alice",
        local_username_and_domain: "alice@cb6e6126.ngrok.io",
        display_name: "alice",
        attribution_name: "ATTRIBUTION",
        attribution_domains: domains,
        verified_links: links,
        assets: crate::support::views::assets_class_first(),
        preview_url: "/packs/images/preview.png",
        logo: LOGO,
        one_year_ago: &page.one_year_ago,
    }
}

#[test]
fn the_settings_verifications_page_matches_the_haml_oracle() {
    let cases = oracle();

    let page = &cases["show"];
    assert_eq!(show::page_title("en"), page.page_title);
    assert_eq!(show::heading("en", NAVIGATION), page.heading);
    assert_eq!(show::render(&view(page, &[], &[])), page.body);

    let verified = &cases["show_verified"];
    let domains = vec!["example.com".to_owned(), "example.org".to_owned()];
    let links = vec!["<a href=\"https://blog.example\">blog.example</a>".to_owned()];
    assert_eq!(
        show::render(&view(verified, &domains, &links)),
        verified.body
    );
}
