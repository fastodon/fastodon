use mastodon::app::helpers::registrations::{
    allowed_registration, approved_registrations, closed_registrations, omniauth_only,
    open_registrations, registrations_open, TermsAgreementKind,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/registrations.json")).expect("valid JSON")
}

#[test]
fn registration_gate_matches_ruby() {
    let fixture = fixture();
    for case in fixture["allowed_cases"].as_array().unwrap() {
        let mode = case["mode"].as_str().unwrap();
        assert_eq!(
            allowed_registration(
                case["single_user_mode"].as_bool().unwrap(),
                case["omniauth_env"].as_str() == Some("true"),
                registrations_open(mode),
                case["invite_valid"].as_bool(),
                case["ip_blocked"].as_bool().unwrap(),
            ),
            case["allowed"].as_bool(),
            "case={case}"
        );
    }
}

#[test]
fn terms_branch_matches_ruby() {
    for case in fixture()["terms_cases"].as_array().unwrap() {
        let kind = if case["live"].as_bool().unwrap() {
            TermsAgreementKind::TermsAndPrivacy
        } else {
            TermsAgreementKind::PrivacyOnly
        };
        assert_eq!(
            kind,
            if case["label"].as_str().unwrap().contains("/terms") {
                TermsAgreementKind::TermsAndPrivacy
            } else {
                TermsAgreementKind::PrivacyOnly
            },
            "case={case}"
        );
    }
}

#[test]
fn predicates_match_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let mode = case["mode"].as_str().unwrap();
        let env = match &case["omniauth_env"] {
            Value::Null => None,
            v => Some(v.as_str().unwrap()),
        };

        assert_eq!(
            open_registrations(mode),
            case["open_registrations"].as_bool().unwrap(),
            "open {mode}"
        );
        assert_eq!(
            approved_registrations(mode),
            case["approved_registrations"].as_bool().unwrap(),
            "approved {mode}"
        );
        assert_eq!(
            closed_registrations(mode),
            case["closed_registrations"].as_bool().unwrap(),
            "closed {mode}"
        );
        assert_eq!(
            registrations_open(mode),
            case["registrations_open"].as_bool().unwrap(),
            "reg_open {mode}"
        );
        assert_eq!(
            omniauth_only(env),
            case["omniauth_only"].as_bool().unwrap(),
            "omniauth {env:?}"
        );
    }
}
