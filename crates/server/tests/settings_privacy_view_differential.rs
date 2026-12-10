use std::collections::HashMap;

use mastodon::app::views::settings::privacy::show::{self, EmailSubscriptions, Show};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_privacy.json")).expect("fixture parses")
}

const ERROR_MESSAGES: &str = "<div class=\"errors-stub\"></div>\n";

fn view<'a>() -> Show<'a> {
    Show {
        locale: "en",
        url: "/settings/privacy",
        account_id: 1,
        authenticity_token: None,
        error_messages: ERROR_MESSAGES,
        discoverable: true,
        unlocked: true,
        indexable: false,
        setting_indexable: true,
        show_application: true,
        opt_in_relays: false,
        assets: crate::support::views::assets_class_first(),
        email_subscriptions: None,
    }
}

#[test]
fn the_settings_privacy_page_matches_the_haml_oracle() {
    let cases = oracle();

    let page = &cases["show"];
    assert_eq!(show::page_title("en"), page.page_title);
    assert_eq!(show::heading("en"), page.heading);
    assert_eq!(show::render(&view()), page.body);

    assert_eq!(
        show::render(&Show {
            discoverable: false,
            unlocked: false,
            indexable: true,
            ..view()
        }),
        cases["show_locked"].body
    );

    assert_eq!(
        show::render(&Show {
            opt_in_relays: true,
            ..view()
        }),
        cases["show_relays"].body
    );

    assert_eq!(
        show::render(&Show {
            email_subscriptions: Some(EmailSubscriptions {
                enabled: false,
                count: 0,
                setting: false,
                locale: "en",
            }),
            ..view()
        }),
        cases["show_subscriptions_empty"].body
    );

    assert_eq!(
        show::render(&Show {
            email_subscriptions: Some(EmailSubscriptions {
                enabled: true,
                count: 1234,
                setting: true,
                locale: "en",
            }),
            ..view()
        }),
        cases["show_subscriptions"].body
    );
}
