use std::collections::HashMap;

use mastodon::app::views::auth::registrations::session::{self, Session};
use mastodon::app::views::auth::registrations::sessions::{self, Sessions};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_sessions_table.json")).expect("fixture parses")
}

const REVOKE: &str = "<a class=\"table-action-link\" rel=\"nofollow\" data-method=\"delete\" href=\"/settings/sessions/other\"><svg class=\"icon material-close\"></svg> Revoke</a>";

fn updated_at() -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 4)
        .and_then(|date| date.and_hms_opt(5, 6, 7))
        .expect("valid timestamp")
}

fn current_row() -> String {
    session::render(&Session {
        locale: "en",
        user_agent: "Mozilla/5.0",
        assets: crate::support::views::assets_without_role(),
        device: "desktop_mac",
        browser: "chrome",
        platform: "mac",
        ip: "198.51.100.7",
        updated_at: updated_at(),
        current: true,
        revoke_link: None,
    })
}

fn other_row(revoke: Option<&str>) -> String {
    session::render(&Session {
        locale: "en",
        user_agent: "Other/1.0",
        assets: crate::support::views::assets_without_role(),
        device: "smartphone",
        browser: "firefox",
        platform: "android",
        ip: "203.0.113.9",
        updated_at: updated_at(),
        current: false,
        revoke_link: revoke,
    })
}

#[test]
fn the_session_table_matches_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(current_row(), cases["session_current"]);
    assert_eq!(other_row(Some(REVOKE)), cases["session_other"]);
    assert_eq!(other_row(None), cases["session_other_suspended"]);

    let rows = [current_row(), other_row(Some(REVOKE))];
    assert_eq!(
        sessions::render(&Sessions {
            locale: "en",
            login_activities_link:
                "<a href=\"/settings/login_activities\">View authentication history of your account</a>",
            rows: &rows,
        }),
        cases["sessions"]
    );
}
