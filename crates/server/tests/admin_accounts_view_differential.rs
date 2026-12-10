use std::collections::HashMap;

use mastodon::app::views::admin::accounts::counters;

#[derive(serde::Deserialize)]
struct Case {
    body: String,
}

fn oracle() -> HashMap<String, Case> {
    serde_json::from_str(include_str!("fixtures/admin_accounts.json")).expect("fixture parses")
}

fn render(local: bool, status: &str) -> String {
    counters::render(&counters::Counters {
        locale: "en",
        account_id: if local { 4 } else { 5 },
        statuses_count: if local { "9" } else { "2" },
        media_size: if local { "1 MB" } else { "2 MB" },
        followers_count: if local { "8" } else { "3" },
        reports_count: if local { "2" } else { "4" },
        targeted_reports_count: if local { "3" } else { "5" },
        login_status: status,
        local,
    })
}

fn state(user: Option<(bool, bool, bool)>) -> counters::LoginState {
    counters::LoginState {
        suspended: false,
        deleted: false,
        local: true,
        memorial: false,
        silenced: false,
        sensitized: false,
        user,
    }
}

fn status(state: &counters::LoginState) -> &'static str {
    mastodon::app::views::views_i18n::t("en", counters::login_status_key(state))
}

#[test]
fn account_counters_match_the_haml_oracle() {
    let cases = oracle();
    assert_eq!(
        render(true, status(&state(Some((true, false, true))))),
        cases["active"].body
    );
    let remote = counters::LoginState {
        suspended: true,
        local: false,
        ..state(None)
    };
    assert_eq!(
        render(false, status(&remote)),
        cases["remote_suspended"].body
    );
    let deleted = counters::LoginState {
        deleted: true,
        ..state(Some((true, false, true)))
    };
    assert_eq!(render(true, status(&deleted)), cases["deleted_local"].body);
}

#[test]
fn an_unapproved_disabled_account_is_pending() {
    let pending = counters::render(&counters::Counters {
        locale: "en",
        account_id: 6,
        statuses_count: "0",
        media_size: "0 Bytes",
        followers_count: "0",
        reports_count: "0",
        targeted_reports_count: "0",
        login_status: status(&state(Some((false, true, false)))),
        local: true,
    });
    assert_eq!(pending, oracle()["pending_disabled"].body);
}
