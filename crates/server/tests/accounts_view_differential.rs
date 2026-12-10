use std::collections::HashMap;

use mastodon::app::helpers::statuses_helper::{self, SeoObject};
use mastodon::app::serializers::seo::person_serializer::Person;
use mastodon::app::serializers::seo::profile_page_serializer::ProfilePage;
use mastodon::app::views::accounts::show::{self, Show};
use mastodon::app::views::shared::web_app::{self, WebApp};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    header_tags: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/accounts.json")).expect("fixture parses")
}

fn shell(props: &serde_json::Value) -> WebApp<'_> {
    WebApp {
        signed_in: false,
        path: "/@alice",
        application_server_key: "VAPID<&",
        initial_state: "<script id=\"initial-state\" type=\"application/json\">STATE</script>",
        application_tag: "<script src=\"/packs/application.ts\"></script>",
        default_props: props,
        logo_path: "/packs/images/logo.svg",
        noscript: "To use the Mastodon web application, please enable JavaScript. Alternatively, try \
                   one of the <a href=\"https://joinmastodon.org/apps\">native apps</a> for Mastodon \
                   for your platform.",
    }
}

const HOST: &str = "https://cb6e6126.ngrok.io";
const DESCRIPTION: &str = "1.23K Posts, 5 Following, 1.5M Followers · ";

#[test]
fn account_show_metadata_matches_the_haml_oracle() {
    let cases = oracle();
    let props = serde_json::json!({ "locale": "en" });
    let avatar_url = format!("{HOST}/avatars/original/missing.png");
    let url = format!("{HOST}/@alice");
    let page = ProfilePage {
        date_published: "2024-04-30T01:02:03Z".to_owned(),
        date_modified: "2024-05-01T01:03:03Z".to_owned(),
        main_entity: Person {
            display_name: "Alice".to_owned(),
            username: "alice".to_owned(),
            local_username_and_domain: "alice@cb6e6126.ngrok.io".to_owned(),
            url: Some(url.clone()),
            followers_count: 1_500_000,
            following_count: 5,
            statuses_count: 1234,
            note: "Hello <world>".to_owned(),
            image: avatar_url.clone(),
        },
    };
    let seo_schema =
        statuses_helper::render_seo_schema(SeoObject::Account(&page)).expect("schema renders");
    let public_urls = vec!["https://alice.example".to_owned()];
    let rss_url = format!("{url}.rss");
    let actor_url = format!("{HOST}/ap/users/21");
    let description = format!("{DESCRIPTION}Hello <world>");
    let public = Show {
        page_title: "Alice (@alice@cb6e6126.ngrok.io)",
        noindex: false,
        seo_schema: Some(&seo_schema),
        rss_url: &rss_url,
        actor_url: &actor_url,
        verifiable_urls: &public_urls,
        description: &description,
        url: &url,
        site_title: "Mastodon Test",
        avatar_url: &avatar_url,
        acct_without_at: "alice@cb6e6126.ngrok.io",
    };
    let public_shell = shell(&props);
    assert_eq!(
        format!(
            "{}{}",
            show::header_tags(&public),
            web_app::header_tags(&public_shell)
        ),
        cases["normal"].header_tags
    );
    assert_eq!(
        format!("{}\n", web_app::render(&public_shell)),
        cases["normal"].body
    );
    assert_eq!(public.page_title, cases["normal"].page_title);

    let noindex_actor_url = format!("{HOST}/ap/users/22");
    let noindex = Show {
        page_title: "alice (@alice@cb6e6126.ngrok.io)",
        noindex: true,
        seo_schema: None,
        actor_url: &noindex_actor_url,
        verifiable_urls: &[],
        description: DESCRIPTION,
        ..public
    };
    assert_eq!(
        format!(
            "{}{}",
            show::header_tags(&noindex),
            web_app::header_tags(&public_shell)
        ),
        cases["noindex"].header_tags
    );
    assert_eq!(noindex.page_title, cases["noindex"].page_title);
}
