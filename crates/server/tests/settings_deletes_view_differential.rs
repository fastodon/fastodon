use std::collections::HashMap;

use mastodon::app::views::settings::deletes::show::{self, Show};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_deletes.json")).expect("fixture parses")
}

fn view<'a>() -> Show<'a> {
    Show {
        locale: "en",
        url: "/settings/delete",
        authenticity_token: None,
        warn: true,
        with_password: true,
        username: "alice",
        edit_registration_path: "/auth/edit",
        new_confirmation_path: "/auth/confirmation/new",
        site_contact_email: "contact@example.test",
        privacy_policy_path: "/privacy-policy",
    }
}

#[test]
fn the_settings_deletes_page_matches_the_haml_oracle() {
    let cases = oracle();

    let page = &cases["show"];
    assert_eq!(
        show::page_title("en", "alice@example.test"),
        page.page_title
    );
    assert_eq!(show::render(&view()), page.body);

    assert_eq!(
        show::render(&Show {
            warn: false,
            ..view()
        }),
        cases["show_unconfirmed"].body
    );

    assert_eq!(
        show::render(&Show {
            with_password: false,
            ..view()
        }),
        cases["show_external"].body
    );
}
