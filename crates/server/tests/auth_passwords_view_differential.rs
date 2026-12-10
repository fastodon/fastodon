use std::collections::HashMap;

use mastodon::app::views::auth::passwords::{edit, new};
use mastodon::app::views::auth::shared::links::{self, Links};
use mastodon::app::views::shared::error_messages;

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_passwords.json")).expect("fixture parses")
}

fn footer() -> String {
    links::render(&Links {
        locale: "en",
        user_signed_in: false,
        confirmed: true,
        unconfirmed_email: false,
        controller_name: "passwords",
        login_link: "<a href=\"/auth/sign_in\">Log in</a>",
        edit_user_registration_path: "/auth/edit",
        available_sign_up_url: "/auth/sign_up",
        new_user_password_path: "/auth/password/new",
        new_user_confirmation_path: "/auth/confirmation/new",
        destroy_user_session_path: "/auth/sign_out",
    })
}

#[test]
fn the_password_reset_pages_match_the_simple_form_oracle() {
    let cases = oracle();
    let links = footer();

    let blank = new::render(&new::New {
        locale: "en",
        url: "/auth/password",
        authenticity_token: None,
        domain: "example.test",
        email: None,
        email_errors: &[],
        error_messages: "",
        links: &links,
    });
    assert_eq!(blank, cases["new"]);

    let errors = ["not found".to_owned()];
    let invalid = new::render(&new::New {
        locale: "en",
        url: "/auth/password",
        authenticity_token: None,
        domain: "example.test",
        email: Some("nope"),
        email_errors: &errors,
        error_messages: &error_messages::render("en", 1, &[]),
        links: &links,
    });
    assert_eq!(invalid, cases["new_errors"]);

    let base = edit::Edit {
        locale: "en",
        url: "/auth/password",
        authenticity_token: None,
        reset_password_token: Some("reset-token"),
        password_errors: &[],
        password_confirmation_errors: &[],
        error_messages: "",
        seamless_external_login: false,
        has_encrypted_password: true,
        links: &links,
    };
    assert_eq!(edit::render(&base), cases["edit"]);

    let confirmation_errors = ["doesn't match Password".to_owned()];
    assert_eq!(
        edit::render(&edit::Edit {
            password_confirmation_errors: &confirmation_errors,
            error_messages: &error_messages::render("en", 1, &[]),
            ..base
        }),
        cases["edit_errors"]
    );

    assert_eq!(
        edit::render(&edit::Edit {
            seamless_external_login: true,
            has_encrypted_password: false,
            ..base
        }),
        cases["edit_seamless_external"]
    );
}
