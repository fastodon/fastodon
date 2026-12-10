use std::collections::HashMap;

use mastodon::app::views::admin::change_emails::show::{self as change_email, Show as ChangeEmail};
use mastodon::app::views::admin::users::roles::show::{self as role_view, Show as RoleShow};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_user_forms.json")).expect("fixture parses")
}

fn roles() -> Vec<(String, String)> {
    vec![
        ("Moderator".to_owned(), "3".to_owned()),
        ("Admin".to_owned(), "4".to_owned()),
    ]
}

#[test]
fn the_admin_user_forms_match_the_haml_oracle() {
    let cases = oracle();

    let blank = &cases["change_email"];
    assert_eq!(change_email::page_title("en", "alice"), blank.page_title);
    assert_eq!(
        change_email::render(&ChangeEmail {
            locale: "en",
            url: "/admin/accounts/9/change_email",
            authenticity_token: None,
            user_id: 1,
            email: "alice@example.test",
            unconfirmed_email: None,
            unconfirmed_email_errors: &[],
        }),
        blank.body
    );

    assert_eq!(
        change_email::render(&ChangeEmail {
            locale: "en",
            url: "/admin/accounts/9/change_email",
            authenticity_token: None,
            user_id: 1,
            email: "alice@example.test",
            unconfirmed_email: Some("new@example.test"),
            unconfirmed_email_errors: &[],
        }),
        cases["change_email_pending"].body
    );

    let none = &cases["role_none"];
    assert_eq!(role_view::page_title("en", "alice"), none.page_title);
    assert_eq!(
        role_view::render(&RoleShow {
            locale: "en",
            url: "/admin/users/1/role",
            authenticity_token: None,
            user_id: 1,
            role_id: None,
            roles: &roles(),
            admin_roles_path: "/admin/roles",
        }),
        none.body
    );

    assert_eq!(
        role_view::render(&RoleShow {
            locale: "en",
            url: "/admin/users/1/role",
            authenticity_token: None,
            user_id: 1,
            role_id: Some(4),
            roles: &roles(),
            admin_roles_path: "/admin/roles",
        }),
        cases["role_selected"].body
    );
}
