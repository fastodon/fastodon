use std::collections::HashMap;

use mastodon::app::views::admin::accounts::show::{self, Show};

#[derive(serde::Deserialize)]
struct Case {
    body: String,
    page_title: Option<String>,
}

fn oracle() -> HashMap<String, Case> {
    serde_json::from_str(include_str!("fixtures/admin_accounts.json")).expect("fixture parses")
}

fn base() -> Show<'static> {
    Show {
        locale: "en",
        account_card: "<card></card>",
        bio: "",
        counters: "<counters></counters>",
        details: "<details></details>",
        buttons: "<buttons></buttons>",
        account: "remote@remote.example",
        instance_actor: false,
        deleted_unblock_link: None,
        warnings: "",
        previous_strikes_count: 0,
        notes: "",
        error_messages: "",
        content_errors: &[],
        authenticity_token: None,
        target_account_id: 28,
        content: "",
        autofocus: false,
        invite_request: None,
        account_link: "",
        registration_app: None,
        discoverable: false,
        trendable: false,
        trends_link: None,
        follow_recommendation_suppressed: false,
        follow_recommendation_link: None,
    }
}

fn confirmed_link(icon: &str, label: &str, path: &str, method: &str) -> String {
    mastodon::app::helpers::admin_helpers::filter_helper::table_link_to(
        crate::support::views::assets_without_role(),
        icon,
        label,
        path,
        &[("method", method), ("data-confirm", "Are you sure?")],
    )
}

fn trends_link(id: i64, trendable: bool) -> String {
    let path = format!("/admin/accounts/{id}/trends/approval");
    if trendable {
        confirmed_link("close", "Disallow", &path, "delete")
    } else {
        confirmed_link("check", "Allow", &path, "post")
    }
}

fn suppression_link(id: i64, suppressed: bool) -> String {
    let path = format!("/admin/accounts/{id}/follow_recommendations/suppression");
    if suppressed {
        confirmed_link(
            "check",
            "Restore any follow recommendation",
            &path,
            "delete",
        )
    } else {
        confirmed_link("close", "Suppress any follow recommendation", &path, "post")
    }
}

#[test]
fn account_show_pages_match_the_haml_oracle() {
    let cases = oracle();
    let remote_trends = trends_link(28, true);
    let remote_suppression = suppression_link(28, true);
    let mut remote = base();
    remote.trendable = true;
    remote.follow_recommendation_suppressed = true;
    assert_eq!(
        show::render(&remote),
        cases["show_remote_unreviewable"].body
    );
    remote.trends_link = Some(&remote_trends);
    remote.follow_recommendation_link = Some(&remote_suppression);
    assert_eq!(show::render(&remote), cases["show_remote_minimal"].body);
    assert_eq!(
        show::page_title(remote.account),
        cases["show_remote_minimal"].page_title.as_deref().unwrap()
    );

    let local_trends = trends_link(27, false);
    let local_suppression = suppression_link(27, false);
    let mut local = base();
    local.registration_app = Some("Tusky <beta>");
    local.discoverable = true;
    local.trends_link = Some(&local_trends);
    local.follow_recommendation_link = Some(&local_suppression);
    local.account = "alice";
    local.target_account_id = 27;
    local.instance_actor = true;
    local.bio = "<div class=\"admin-account-bio\">\n<div>\n<dl class=\"admin-account-bio__fields\">\n<fields></fields>\n</dl>\n</div>\n<div>\n<div class=\"admin-account-bio__content emojify\">\nBIO\n</div>\n</div>\n</div>";
    local.warnings = "<warnings></warnings>";
    local.previous_strikes_count = 2;
    local.notes = "<notes></notes>";
    local.invite_request = Some("I build useful tools");
    local.account_link = "<account-link></account-link>";
    assert_eq!(show::render(&local), cases["show_local_full"].body);
    assert_eq!(
        show::page_title(local.account),
        cases["show_local_full"].page_title.as_deref().unwrap()
    );

    let invalid_trends = trends_link(29, false);
    let invalid_suppression = suppression_link(29, false);
    let errors = vec!["can't be blank".to_owned()];
    let mut invalid = base();
    invalid.follow_recommendation_link = Some(&invalid_suppression);
    invalid.account = "invalid";
    invalid.target_account_id = 29;
    invalid.notes = "<notes></notes>";
    invalid.error_messages = "<errors></errors>";
    invalid.content_errors = &errors;
    invalid.content = "bad note";
    invalid.autofocus = true;
    let mut suppressible_only = base();
    suppressible_only.account = "invalid";
    suppressible_only.target_account_id = 29;
    suppressible_only.follow_recommendation_link = Some(&invalid_suppression);
    assert_eq!(
        show::render(&suppressible_only),
        cases["show_local_suppressible_only"].body
    );

    invalid.trends_link = Some(&invalid_trends);
    assert_eq!(show::render(&invalid), cases["show_invalid_note"].body);

    let mut deleted = base();
    deleted.account = "deleted";
    deleted.target_account_id = 30;
    deleted.deleted_unblock_link = Some(
        "<a class=\"button\" rel=\"nofollow\" data-method=\"post\" href=\"/admin/accounts/30/unblock_email\">Unblock email address</a>",
    );
    assert_eq!(show::render(&deleted), cases["show_deleted_local"].body);
}
