use std::collections::HashMap;

use mastodon::app::views::accounts::show::{self, Collection};
use mastodon::app::views::shared::web_app::{self, WebApp};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    header_tags: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/follow_accounts.json")).expect("fixture parses")
}

fn shell<'a>(path: &'a str, props: &'a serde_json::Value) -> WebApp<'a> {
    WebApp {
        signed_in: false,
        path,
        application_server_key: "VAPID<&",
        initial_state: "<script id=\"initial-state\">STATE</script>",
        application_tag: "<script src=\"/packs/application.ts\"></script>",
        default_props: props,
        logo_path: "/packs/images/logo.svg",
        noscript: "You need JavaScript. <a href=\"https://joinmastodon.org/apps\">Get an app</a>",
    }
}

fn header(url: &str) -> String {
    show::collection_header_tags(&Collection {
        description: "Hello <world>",
        url,
        site_title: "Mastodon Test",
        avatar_url: "https://example.test/avatar.png",
        acct_without_at: "alice@example.test",
    })
}

#[test]
fn the_follow_account_pages_match_the_haml_oracle_with_the_following_url_fixed() {
    let cases = oracle();
    let props = serde_json::json!({ "locale": "en" });
    let followers_shell = shell("/@alice/followers", &props);
    let following_shell = shell("/@alice/following", &props);
    let followers_url = "https://example.test/users/alice/followers";
    let following_url = "https://example.test/users/alice/following";

    assert_eq!(
        format!(
            "{}{}",
            header(followers_url),
            web_app::header_tags(&followers_shell)
        ),
        cases["followers"].header_tags
    );
    assert_eq!(
        format!(
            "{}{}",
            header(following_url),
            web_app::header_tags(&following_shell)
        ),
        cases["following"]
            .header_tags
            .replace(followers_url, following_url)
    );
    assert_eq!(
        format!("{}\n", web_app::render(&followers_shell)),
        cases["followers"].body
    );
    assert_eq!(
        format!("{}\n", web_app::render(&following_shell)),
        cases["following"].body
    );
    assert!(cases.values().all(|page| page.page_title.is_empty()));
}
