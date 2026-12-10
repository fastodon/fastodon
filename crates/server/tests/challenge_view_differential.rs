use std::collections::HashMap;

use mastodon::app::views::auth::challenges::new::{self, New};
use mastodon::app::views::auth::shared::links::{self, Links};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/challenge_view.json")).expect("fixture parses")
}

struct Case {
    request_method: &'static str,
    return_to: Option<&'static str>,
    errors: &'static [&'static str],
    user_signed_in: bool,
    confirmed: bool,
    controller_name: &'static str,
}

const BASE: Case = Case {
    request_method: "get",
    return_to: None,
    errors: &[],
    user_signed_in: false,
    confirmed: true,
    controller_name: "home",
};

fn page(case: &Case) -> String {
    let footer = links::render(&Links {
        locale: "en",
        user_signed_in: case.user_signed_in,
        confirmed: case.confirmed,
        unconfirmed_email: false,
        controller_name: case.controller_name,
        login_link: "<a href=\"/auth/sign_in\">Log in</a>",
        edit_user_registration_path: "/auth/edit",
        available_sign_up_url: "/auth/sign_up",
        new_user_password_path: "/auth/password/new",
        new_user_confirmation_path: "/auth/confirmation/new",
        destroy_user_session_path: "/auth/sign_out",
    });
    let errors: Vec<String> = case
        .errors
        .iter()
        .map(|error| (*error).to_owned())
        .collect();
    new::render(&New {
        locale: "en",
        request_method: case.request_method,
        auth_challenge_path: "/auth/challenge",
        authenticity_token: None,
        return_to: case.return_to,
        current_password_errors: &errors,
        links: &footer,
    })
}

#[test]
fn the_challenge_form_matches_the_simple_form_oracle() {
    let cases = oracle();

    assert_eq!(page(&BASE), cases["blank"]);
    assert_eq!(
        page(&Case {
            return_to: Some("https://example.test/settings/profile"),
            ..BASE
        }),
        cases["filled"]
    );
    assert_eq!(
        page(&Case {
            errors: &["is invalid"],
            ..BASE
        }),
        cases["invalid"]
    );
    assert_eq!(
        page(&Case {
            request_method: "post",
            return_to: Some("https://example.test/settings/profile"),
            ..BASE
        }),
        cases["post"]
    );
    assert_eq!(
        page(&Case {
            request_method: "delete",
            return_to: Some("https://example.test/settings/profile"),
            ..BASE
        }),
        cases["delete"]
    );
    assert_eq!(
        page(&Case {
            user_signed_in: true,
            ..BASE
        }),
        cases["signed_in"]
    );
    assert_eq!(
        page(&Case {
            user_signed_in: true,
            confirmed: false,
            ..BASE
        }),
        cases["unconfirmed"]
    );
    assert_eq!(
        page(&Case {
            controller_name: "sessions",
            ..BASE
        }),
        cases["sessions"]
    );
    assert_eq!(
        page(&Case {
            controller_name: "registrations",
            ..BASE
        }),
        cases["registrations"]
    );
    assert_eq!(
        page(&Case {
            controller_name: "confirmations",
            ..BASE
        }),
        cases["confirmations"]
    );
}
