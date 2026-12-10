use std::collections::HashMap;

use mastodon::app::views::settings::statuses_cleanup::{self, Show};
use mastodon::models::account_statuses_cleanup_policy::CleanupPolicy;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/statuses_cleanup.json")).expect("fixture parses")
}

fn policy(enabled: bool) -> CleanupPolicy {
    CleanupPolicy {
        account_id: 1,
        enabled,
        min_status_age: 1_209_600,
        min_favs: Some(3),
        min_reblogs: None,
        keep_direct: true,
        keep_pinned: true,
        keep_polls: false,
        keep_media: false,
        keep_self_fav: true,
        keep_self_bookmark: true,
    }
}

fn render(enabled: bool, errors: bool) -> String {
    let policy = policy(enabled);
    let age_errors = if errors {
        vec!["is not included in the list".to_owned()]
    } else {
        Default::default()
    };
    let fav_errors = if errors {
        vec!["must be greater than or equal to 1".to_owned()]
    } else {
        Default::default()
    };
    let reblog_errors = fav_errors.clone();
    statuses_cleanup::render(&Show {
        locale: "en",
        token: None,
        policy: &policy,
        min_status_age_errors: &age_errors,
        min_favs_errors: &fav_errors,
        min_reblogs_errors: &reblog_errors,
    })
}

#[test]
fn the_statuses_cleanup_page_matches_the_haml_oracle() {
    let cases = oracle();
    assert_eq!(render(true, false), cases["enabled"].body);
    assert_eq!(render(false, false), cases["disabled"].body);
    assert_eq!(render(true, true), cases["invalid"].body);
    assert_eq!(cases["enabled"].page_title, "Automated post deletion\n");
    assert_eq!(
        cases["enabled"].heading_actions,
        "<button name=\"button\" type=\"submit\" class=\"button\" form=\"edit_policy\">Save changes</button>\n"
    );
}
