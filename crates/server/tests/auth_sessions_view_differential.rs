use std::collections::HashMap;

use mastodon::app::views::auth::sessions::new::{self, New};
use mastodon::app::views::auth::sessions::sign_in_token::{self, SignInToken};
use mastodon::app::views::auth::sessions::two_factor::{self, TwoFactor};
use mastodon::app::views::auth::shared::links::{self, Links};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_sessions.json")).expect("fixture parses")
}

const TWO_FACTOR_TAG: &str = "<script src=\"/packs/two_factor_authentication.ts\"></script>";

fn footer() -> String {
    links::render(&Links {
        locale: "en",
        user_signed_in: false,
        confirmed: true,
        unconfirmed_email: false,
        controller_name: "sessions",
        login_link: "",
        edit_user_registration_path: "/auth/edit",
        available_sign_up_url: "/auth/sign_up",
        new_user_password_path: "/auth/password/new",
        new_user_confirmation_path: "/auth/confirmation/new",
        destroy_user_session_path: "/auth/sign_out",
    })
}

fn provider_link(provider: &str) -> String {
    mastodon::app::helpers::application_helper::provider_sign_in_link(
        &format!("{}{}", provider[..1].to_uppercase(), &provider[1..]),
        &format!("/auth/auth/{provider}"),
        provider,
    )
}

#[test]
fn the_sign_in_and_two_factor_pages_match_the_haml_oracle() {
    let cases = oracle();
    let links = footer();

    let base = New {
        locale: "en",
        url: "/auth/sign_in",
        authenticity_token: None,
        domain: "example.test",
        email: "",
        omniauth_only: false,
        omniauthable: false,
        provider_links: &[],
        seamless_external_login: false,
        within_authorization_flow: false,
        links: &links,
    };
    assert_eq!(new::render(&base), cases["new"]);
    assert_eq!(
        new::render(&New {
            seamless_external_login: true,
            ..base
        }),
        cases["new_seamless"]
    );

    let two = [provider_link("cas"), provider_link("saml")];
    assert_eq!(
        new::render(&New {
            omniauthable: true,
            provider_links: &two,
            ..base
        }),
        cases["new_omniauth"]
    );

    let one = [provider_link("cas")];
    assert_eq!(
        new::render(&New {
            omniauth_only: true,
            omniauthable: true,
            provider_links: &one,
            ..base
        }),
        cases["new_omniauth_only"]
    );

    assert_eq!(
        new::render(&New {
            within_authorization_flow: true,
            ..base
        }),
        cases["new_authorization_flow"]
    );

    let two_factor = TwoFactor {
        locale: "en",
        url: "/auth/sign_in",
        authenticity_token: None,
        webauthn_enabled: false,
        scheme_type: "totp",
        site_contact_email: None,
        two_factor_tag: TWO_FACTOR_TAG,
    };
    assert_eq!(two_factor::render(&two_factor), cases["two_factor_totp"]);
    assert_eq!(
        two_factor::render(&TwoFactor {
            webauthn_enabled: true,
            scheme_type: "webauthn",
            ..two_factor
        }),
        cases["two_factor_webauthn"]
    );
    assert_eq!(
        two_factor::render(&TwoFactor {
            site_contact_email: Some("admin@example.test"),
            ..two_factor
        }),
        cases["two_factor_totp_contact"]
    );
}

#[test]
fn the_sign_in_token_page_matches_the_haml_oracle() {
    let cases = oracle();
    for (name, site_contact_email) in [
        ("sign_in_token", None),
        ("sign_in_token_contact", Some("admin@example.test")),
    ] {
        assert_eq!(
            sign_in_token::render(&SignInToken {
                locale: "en",
                url: "/auth/sign_in",
                authenticity_token: None,
                user_id: 7,
                site_contact_email,
            }),
            cases[name],
            "{name}"
        );
    }
}
