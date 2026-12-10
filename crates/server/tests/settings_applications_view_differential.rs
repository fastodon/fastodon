use std::collections::HashMap;

use mastodon::app::controllers::settings::applications_controller::scope_groups;
use mastodon::app::views::settings::applications::form::{scope_description, Form as FormFields};
use mastodon::app::views::settings::applications::index::{self, Entry, Index};
use mastodon::app::views::settings::applications::new::{self, New};
use mastodon::app::views::settings::applications::show::{self, Show};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_applications.json"))
        .expect("fixture parses")
}

const NATIVE: &str = "urn:ietf:wg:oauth:2.0:oob";
const PAGINATION: &str = "<!-- pagination -->";

fn delete_link(id: i64) -> String {
    format!(
        "<a data-confirm=\"Are you sure?\" class=\"table-action-link\" rel=\"nofollow\" \
         data-method=\"delete\" href=\"/settings/applications/{id}\">\
         <svg class=\"icon material-close\"></svg> Delete</a>"
    )
}

#[test]
fn the_settings_applications_pages_match_the_haml_oracle() {
    let cases = oracle();
    let groups = scope_groups();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::heading_actions("en", "/settings/applications/new"),
        empty.heading_actions
    );
    assert_eq!(
        index::render(&Index {
            locale: "en",
            entries: &[],
            pagination: PAGINATION,
        }),
        empty.body
    );

    let alpha_delete = delete_link(3);
    let beta_delete = delete_link(4);
    let described = |scopes: &[&str]| -> Vec<(String, String)> {
        scopes
            .iter()
            .map(|scope| ((*scope).to_owned(), scope_description("en", scope)))
            .collect()
    };
    let alpha_scopes = described(&["read", "write"]);
    let beta_scopes = described(&["profile"]);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            entries: &[
                Entry {
                    name: "Alpha",
                    path: "/settings/applications/3",
                    scopes: &alpha_scopes,
                    delete_link: &alpha_delete,
                },
                Entry {
                    name: "Beta",
                    path: "/settings/applications/4",
                    scopes: &beta_scopes,
                    delete_link: &beta_delete,
                },
            ],
            pagination: PAGINATION,
        }),
        cases["index"].body
    );

    let profile = vec!["profile".to_owned()];
    let new_fields = FormFields {
        locale: "en",
        name: None,
        website: None,
        redirect_uri: Some(NATIVE),
        native_redirect_uri: NATIVE,
        scope_groups: &groups,
        selected_scopes: &profile,
        name_errors: &[],
        redirect_uri_errors: &[],
        scopes_errors: &[],
    };
    let new_page = &cases["new"];
    assert_eq!(new::page_title("en"), new_page.page_title);
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/settings/applications",
            authenticity_token: None,
            fields: &new_fields,
        }),
        new_page.body
    );

    let saved = vec!["read".to_owned(), "write".to_owned()];
    let show_fields = FormFields {
        locale: "en",
        name: Some("Test app"),
        website: Some("https://app.example"),
        redirect_uri: Some("https://app.example/callback"),
        native_redirect_uri: NATIVE,
        scope_groups: &groups,
        selected_scopes: &saved,
        name_errors: &[],
        redirect_uri_errors: &[],
        scopes_errors: &[],
    };
    let regenerate = "<a class=\"table-action-link\" rel=\"nofollow\" data-method=\"post\" \
                      href=\"/settings/applications/3/regenerate\">\
                      <svg class=\"icon material-refresh\"></svg> \
                      Regenerate access token</a>";
    let show_page = &cases["show"];
    assert_eq!(show::page_title("en", "Test app"), show_page.page_title);
    assert_eq!(
        show::render(&Show {
            locale: "en",
            url: "/settings/applications/3",
            application_id: 3,
            authenticity_token: None,
            uid: "UID123",
            secret: "SECRET456",
            token: "TOKEN789",
            regenerate_link: regenerate,
            fields: &show_fields,
        }),
        show_page.body
    );
}
