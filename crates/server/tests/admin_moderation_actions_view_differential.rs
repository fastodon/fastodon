use std::collections::HashMap;

use crate::support::views::assets_without_role;
use mastodon::app::views::admin::accounts::moderation_actions::new::{self, New, Preset, Report};

#[derive(serde::Deserialize)]
struct Case {
    body: String,
    page_title: String,
    heading: String,
}

fn oracle() -> HashMap<String, Case> {
    serde_json::from_str(include_str!("fixtures/admin_moderation_actions.json"))
        .expect("fixture parses")
}

const PRESETS: [Preset<'static>; 2] = [
    Preset {
        id: 1,
        label: "Spam - Please stop posting spam, t...",
        action_category: "all_actions",
    },
    Preset {
        id: 2,
        label: "A preset with no title at a...",
        action_category: "suspend",
    },
];

/// `@account_action = Admin::AccountAction.new(type: params[:type], report_id: params[:report_id],
/// send_email_notification: true, include_statuses: true)` for the local account alice (#7).
fn alice<'a>(type_param: Option<&'a str>, report_id: Option<&'a str>) -> New<'a> {
    New {
        locale: "en",
        assets: assets_without_role(),
        local_domain: "local.example",
        authenticity_token: None,
        account_id: "7",
        pretty_acct: "alice",
        local: true,
        suspended_locally: false,
        silenced: false,
        report_id,
        type_param,
        report: None,
        presets: &[],
        action_type: type_param,
        hidden_report_id: report_id,
        send_email_notification: true,
        include_statuses: true,
        include_rule_violations: true,
        warning_preset_id: None,
        text: None,
    }
}

fn check(name: &str, view: &New<'_>) {
    let cases = oracle();
    let expected = cases
        .get(name)
        .unwrap_or_else(|| panic!("fixture case {name}"));
    let rendered = new::render(view).expect("renders");
    assert_eq!(rendered.body, expected.body, "{name} body");
    assert_eq!(
        rendered.page_title, expected.page_title,
        "{name} page title"
    );
    assert_eq!(rendered.heading, expected.heading, "{name} heading");
}

#[test]
fn the_moderation_action_form_matches_the_haml_oracle() {
    check("new_local", &alice(Some("none"), None));
    check("new_no_type", &alice(None, None));
    // With no type, the page shows the explanation and type Hashes. `be` has four of the seven
    // types and `ast` three of the six explanations; neither is filled in from English.
    check(
        "new_no_type_be",
        &New {
            locale: "be",
            ..alice(None, None)
        },
    );
    check(
        "new_no_type_ast",
        &New {
            locale: "ast",
            ..alice(None, None)
        },
    );

    let rules = [
        "No harassment".to_owned(),
        "No spam <b>please</b>".to_owned(),
    ];
    check(
        "new_local_report_presets",
        &New {
            report: Some(Report {
                id: 42,
                status_count: 2,
                spam: false,
                violated_rules: Some(&rules),
            }),
            presets: &PRESETS,
            ..alice(Some("suspend"), Some("42"))
        },
    );
    check(
        "new_local_report_no_rules",
        &New {
            report: Some(Report {
                id: 45,
                status_count: 0,
                spam: false,
                violated_rules: None,
            }),
            presets: &PRESETS,
            ..alice(Some("delete"), Some("45"))
        },
    );
    check(
        "new_remote_silenced_spam",
        &New {
            account_id: "8",
            pretty_acct: "bob@remote.example",
            local: false,
            silenced: true,
            report: Some(Report {
                id: 43,
                status_count: 1,
                spam: true,
                violated_rules: None,
            }),
            ..alice(Some("silence"), Some("43"))
        },
    );
    check(
        "new_suspended_other",
        &New {
            account_id: "9",
            pretty_acct: "carol",
            suspended_locally: true,
            report: Some(Report {
                id: 44,
                status_count: 0,
                spam: false,
                violated_rules: None,
            }),
            ..alice(Some("disable"), Some("44"))
        },
    );
}
