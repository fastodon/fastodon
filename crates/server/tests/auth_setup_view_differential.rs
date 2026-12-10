use std::collections::HashMap;

use mastodon::app::views::auth::setup::show::{self, Show};
use mastodon::app::views::auth::shared::progress;
use mastodon::app::views::shared::error_messages;

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_setup.json")).expect("fixture parses")
}

const SIGN_UP_TAG: &str = "<script src=\"/packs/sign_up.ts\"></script>";

fn page(email: &str, errors: &[String], approved: bool) -> String {
    page_with(email, errors, approved, false)
}

fn page_with(email: &str, errors: &[String], approved: bool, mails_disabled: bool) -> String {
    let messages = if errors.is_empty() {
        String::new()
    } else {
        error_messages::render("en", errors.len(), &[])
    };
    show::render(&Show {
        locale: "en",
        user_id: 1,
        url: "/auth/setup",
        authenticity_token: None,
        email,
        mails_disabled,
        email_errors: errors,
        error_messages: &messages,
        approved_registrations: approved,
        assets: crate::support::views::assets(),
        sign_up_tag: SIGN_UP_TAG,
    })
}

#[test]
fn the_setup_page_and_progress_tracker_match_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(page("alice@example.test", &[], false), cases["show"]);
    assert_eq!(
        page("nope", &["is invalid".to_owned()], false),
        cases["show_invalid"]
    );
    assert_eq!(
        page("alice@example.test", &[], true),
        cases["show_approved"]
    );
    assert_eq!(
        page_with("alice@example.test", &[], true, true),
        cases["show_mails_disabled"]
    );
    assert_eq!(show::page_title("en", false), cases["title"]);
    assert_eq!(show::page_title("en", true), cases["title_mails_disabled"]);

    for stage in progress::STAGES {
        assert_eq!(
            progress::render("en", stage, false, crate::support::views::assets()),
            cases[&format!("progress_{stage}")],
            "progress {stage}"
        );
        assert_eq!(
            progress::render("en", stage, true, crate::support::views::assets()),
            cases[&format!("progress_{stage}_approved")],
            "progress {stage} approved"
        );
    }
}
