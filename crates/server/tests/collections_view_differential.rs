use std::collections::HashMap;

use mastodon::app::views::collections::show::{self, Show};
use mastodon::app::views::shared::web_app::{self, WebApp};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    header_tags: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/collections.json")).expect("fixture parses")
}

fn shared(props: &serde_json::Value) -> WebApp<'_> {
    WebApp {
        signed_in: false,
        path: "/collections/41",
        application_server_key: "VAPID<&",
        initial_state: "<script id=\"initial-state\">STATE</script>",
        application_tag: "<script src=\"/packs/application.ts\"></script>",
        default_props: props,
        logo_path: "/packs/images/logo.svg",
        noscript: "You need JavaScript. <a href=\"https://joinmastodon.org/apps\">Get an app</a>",
    }
}

#[test]
fn collection_show_matches_the_haml_oracle() {
    let cases = oracle();
    let props = serde_json::json!({ "locale": "en" });
    let public = Show {
        id: 41,
        account_id: 7,
        name: "Frequent <posters>",
        description: Some("Amazing & quick"),
        language: Some("en"),
        sensitive: false,
        site_title: "Mastodon Test",
        collection_url: "https://cb6e6126.ngrok.io/collections/41",
        ap_url: "https://cb6e6126.ngrok.io/ap/users/7/collections/41",
    };
    let shell = shared(&props);
    assert_eq!(show::page_title(&public), cases["public"].page_title);
    assert_eq!(
        format!(
            "{}{}",
            show::header_tags(&public),
            web_app::header_tags(&shell)
        ),
        cases["public"].header_tags
    );
    assert_eq!(
        format!("{}\n", web_app::render(&shell)),
        cases["public"].body
    );

    let sensitive = Show {
        id: 42,
        name: "Private picks",
        description: Some("Hidden description"),
        language: None,
        sensitive: true,
        collection_url: "https://cb6e6126.ngrok.io/collections/42",
        ap_url: "https://cb6e6126.ngrok.io/ap/users/7/collections/42",
        ..public
    };
    assert_eq!(show::page_title(&sensitive), cases["sensitive"].page_title);
    assert_eq!(
        format!(
            "{}{}",
            show::header_tags(&sensitive),
            web_app::header_tags(&shell)
        ),
        cases["sensitive"].header_tags
    );

    let without_description = Show {
        id: 43,
        name: "No summary",
        description: None,
        sensitive: false,
        collection_url: "https://cb6e6126.ngrok.io/collections/43",
        ap_url: "https://cb6e6126.ngrok.io/ap/users/7/collections/43",
        ..sensitive
    };
    assert_eq!(
        format!(
            "{}{}",
            show::header_tags(&without_description),
            web_app::header_tags(&shell)
        ),
        cases["without_description"].header_tags
    );
}
