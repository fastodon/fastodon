use std::collections::HashMap;

use mastodon::app::views::auth::registrations::edit::{self, Edit, Errors};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_account_settings.json"))
        .expect("fixture parses")
}

const STATUS: &str = "<div class=\"status-stub\">alice@example.test</div>\n";
const SESSIONS: &str = "<div class=\"sessions-stub\">[]</div>\n";
const MIGRATION: &str = "If you wish to redirect this account to a different one, you can <a href=\"/settings/migration\">configure it here</a>.";
const ALIASES: &str = "To move from another account to this one, first you need to <a href=\"/settings/aliases\">create an account alias</a>.";
const DELETE: &str = "If you wish to delete your account, you can <a href=\"/settings/delete\">proceed here</a>. You will be asked for confirmation.";

fn base<'a>(errors: &'a Errors<'a>) -> Edit<'a> {
    Edit {
        locale: "en",
        user_id: 1,
        url: "/auth",
        authenticity_token: None,
        domain: "example.test",
        self_destruct: false,
        status: STATUS,
        sessions: SESSIONS,
        error_messages: "",
        email: Some("alice@example.test"),
        suspended: false,
        seamless_external_login: false,
        has_encrypted_password: true,
        omniauth_only: false,
        sso_account_settings: None,
        migration_link: MIGRATION,
        aliases_link: ALIASES,
        delete_link: DELETE,
        errors,
    }
}

#[test]
fn the_account_settings_page_matches_the_simple_form_oracle() {
    let cases = oracle();
    let empty = Errors::default();

    assert_eq!(edit::render(&base(&empty)), cases["edit"]);

    let current_password_errors = ["is invalid".to_owned()];
    let invalid = Errors {
        current_password: &current_password_errors,
        ..Errors::default()
    };
    assert_eq!(
        edit::render(&Edit {
            email: Some("nope"),
            status: "<div class=\"status-stub\">nope</div>\n",
            error_messages: &mastodon::app::views::shared::error_messages::render("en", 1, &[]),
            ..base(&invalid)
        }),
        cases["edit_errors"]
    );

    assert_eq!(
        edit::render(&Edit {
            suspended: true,
            ..base(&empty)
        }),
        cases["edit_suspended"]
    );
    assert_eq!(
        edit::render(&Edit {
            self_destruct: true,
            ..base(&empty)
        }),
        cases["edit_self_destruct"]
    );
    assert_eq!(
        edit::render(&Edit {
            seamless_external_login: true,
            has_encrypted_password: false,
            ..base(&empty)
        }),
        cases["edit_seamless_external"]
    );
    assert_eq!(
        edit::render(&Edit {
            omniauth_only: true,
            sso_account_settings: Some("https://sso.example/account"),
            ..base(&empty)
        }),
        cases["edit_sso"]
    );
    assert_eq!(
        edit::render(&Edit {
            omniauth_only: true,
            ..base(&empty)
        }),
        cases["edit_omniauth_only"]
    );
}
