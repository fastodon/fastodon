use std::collections::HashMap;

use mastodon::app::views::auth::confirmations::captcha::{self, Captcha};
use mastodon::app::views::auth::confirmations::new::{self, AlreadyConfirmed, New};
use mastodon::app::views::auth::shared::links::{self, Links};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_confirmations.json")).expect("fixture parses")
}

const LOGIN_LINK: &str = "<a href=\"/auth/sign_in\">log in</a>";
const CONTACT: &str = "<a href=\"mailto:admin@example.test\">admin@example.test</a>";

fn footer(signed_in: bool) -> String {
    links::render(&Links {
        locale: "en",
        user_signed_in: signed_in,
        confirmed: true,
        unconfirmed_email: false,
        controller_name: "confirmations",
        login_link: "<a href=\"/auth/sign_in\">Log in</a>",
        edit_user_registration_path: "/auth/edit",
        available_sign_up_url: "/auth/sign_up",
        new_user_password_path: "/auth/password/new",
        new_user_confirmation_path: "/auth/confirmation/new",
        destroy_user_session_path: "/auth/sign_out",
    })
}

fn base<'a>(links: &'a str) -> New<'a> {
    New {
        locale: "en",
        url: "/auth/confirmation",
        authenticity_token: None,
        domain: "example.test",
        email: None,
        email_errors: &[],
        error_messages: "",
        signed_in: false,
        already_confirmed: None,
        approved_registrations: false,
        assets: crate::support::views::assets(),
        links,
    }
}

#[test]
fn the_confirmation_pages_match_the_haml_oracle() {
    let cases = oracle();
    let anonymous = footer(false);
    let authenticated = footer(true);

    assert_eq!(new::render(&base(&anonymous)), cases["new"]);
    assert_eq!(
        new::render(&New {
            signed_in: true,
            links: &authenticated,
            ..base(&anonymous)
        }),
        cases["new_signed_in"]
    );

    let approved = AlreadyConfirmed {
        approved: true,
        username: "alice",
        app_redirect: None,
        login_link: LOGIN_LINK,
    };
    assert_eq!(
        new::render(&New {
            already_confirmed: Some(&approved),
            ..base(&anonymous)
        }),
        cases["already_confirmed_approved"]
    );

    let pending = AlreadyConfirmed {
        approved: false,
        ..approved
    };
    assert_eq!(
        new::render(&New {
            already_confirmed: Some(&pending),
            ..base(&anonymous)
        }),
        cases["already_confirmed_pending"]
    );

    let via_app = AlreadyConfirmed {
        app_redirect: Some((
            "Tusky",
            "<a href=\"https://app.example/callback\">clicking this link</a>",
        )),
        ..approved
    };
    assert_eq!(
        new::render(&New {
            already_confirmed: Some(&via_app),
            ..base(&anonymous)
        }),
        cases["already_confirmed_app"]
    );

    assert_eq!(
        captcha::render(&Captcha {
            locale: "en",
            url: "/auth/captcha_confirmation",
            confirmation_token: Some("token-1"),
            redirect_to_app: None,
            captcha: "<div class=\"captcha-stub\"></div>",
            contact_email_link: CONTACT,
            approved_registrations: false,
            assets: crate::support::views::assets(),
        }),
        cases["captcha"]
    );
}
