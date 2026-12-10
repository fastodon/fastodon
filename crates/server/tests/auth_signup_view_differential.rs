use std::collections::HashMap;

use mastodon::app::views::auth::registrations::new::{self, Errors, New, Values};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_signup.json")).expect("fixture parses")
}

const CARD: &str = "<div class=\"card-stub\">alice</div>\n";
const TERMS: &str = "I agree to the terms";

fn base<'a>(errors: &'a Errors<'a>, values: &'a Values<'a>) -> New<'a> {
    New {
        locale: "en",
        url: "/auth",
        authenticity_token: None,
        domain: "example.test",
        error_messages: "",
        invited_by_card: None,
        min_age: None,
        date_of_birth_input: None,
        approved_registrations: false,
        invite_bypasses_approval: false,
        require_invite_text: false,
        accept_param: None,
        terms_agreement_label: TERMS,
        submit_label: "Sign up",
        assets: crate::support::views::assets(),
        errors,
        values,
    }
}

#[test]
fn the_sign_up_form_matches_the_simple_form_oracle() {
    let cases = oracle();
    let empty = Errors::default();
    let novalues = Values::default();
    // `build_resource` fills the hidden field from the valid invite.
    let invited_values = Values {
        invite_code: Some("ABCD1234"),
        ..Values::default()
    };

    assert_eq!(new::render(&base(&empty, &novalues)), cases["signup"]);

    let email_errors = ["is invalid".to_owned()];
    let invalid_values = Values {
        email: Some("nope"),
        ..Values::default()
    };
    let invalid = Errors {
        email: &email_errors,
        ..Errors::default()
    };
    assert_eq!(
        new::render(&New {
            error_messages: &mastodon::app::views::shared::error_messages::render("en", 1, &[]),
            ..base(&invalid, &invalid_values)
        }),
        cases["signup_errors"]
    );

    assert_eq!(
        new::render(&New {
            approved_registrations: true,
            ..base(&empty, &novalues)
        }),
        cases["signup_approved"]
    );
    assert_eq!(
        new::render(&New {
            approved_registrations: true,
            require_invite_text: true,
            ..base(&empty, &novalues)
        }),
        cases["signup_approved_required"]
    );
    assert_eq!(
        new::render(&New {
            invited_by_card: Some(CARD),
            invite_bypasses_approval: true,
            submit_label: "Sign up",
            ..base(&empty, &invited_values)
        }),
        cases["signup_invited"]
    );
    assert_eq!(
        new::render(&New {
            accept_param: Some("accept-token"),
            ..base(&empty, &novalues)
        }),
        cases["signup_accept_param"]
    );
}
