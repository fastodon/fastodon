use std::collections::HashMap;

use mastodon::app::views::disputes::strikes::index::{self, Index};
use mastodon::app::views::disputes::strikes::show::{self, Appeal, HeadingActions, Show};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, serde_json::Value> {
    serde_json::from_str(include_str!("fixtures/disputes_strikes.json")).expect("fixture parses")
}

fn page(cases: &HashMap<String, serde_json::Value>, key: &str) -> Page {
    serde_json::from_value(cases[key].clone()).expect("page parses")
}

const CARD: &str = "<div class=\"card-stub\">suspend</div>\n";

fn stamp() -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2026, 1, 2)
        .and_then(|date| date.and_hms_opt(3, 4, 5))
        .expect("timestamp")
}

fn appeal<'a>() -> Appeal<'a> {
    Appeal {
        persisted: false,
        rejected: false,
        handled_by: None,
        created_at: stamp(),
        text: "please reconsider",
        formatted_text: "<p>please reconsider</p>",
        account_username: "alice",
        account_link: "/admin/accounts/9",
        avatar_url: "/avatars/original/missing.png",
    }
}

fn base<'a>(appeal: &'a Appeal<'a>) -> Show<'a> {
    Show {
        locale: "en",
        action: "suspend",
        overruled: false,
        created_at: stamp(),
        card: CARD,
        target_username: "bob",
        target_link: "/admin/accounts/7",
        report: None,
        appeal,
        can_appeal: true,
        appeal_url: "/disputes/strikes/5/appeal",
        authenticity_token: None,
        assets: crate::support::views::assets_class_first(),
        appeal_errors: &[],
    }
}

#[test]
fn the_strikes_index_matches_the_haml_oracle() {
    let cases = oracle();
    let empty = cases["index_empty"].as_str().expect("string");
    let filled = cases["index"].as_str().expect("string");

    assert_eq!(
        index::render(&Index {
            locale: "en",
            domain: "local.example",
            warnings: &[],
        }),
        empty
    );
    assert_eq!(
        index::render(&Index {
            locale: "en",
            domain: "local.example",
            warnings: &[
                "<div class=\"warning-stub\">suspend</div>\n".to_owned(),
                "<div class=\"warning-stub\">silence</div>\n".to_owned(),
            ],
        }),
        filled
    );
}

#[test]
fn the_strike_show_page_matches_the_haml_oracle() {
    let cases = oracle();
    let no_actions = HeadingActions {
        approve_url: None,
        reject_url: None,
    };
    let actions = HeadingActions {
        approve_url: Some("/admin/disputes/appeals/1/approve"),
        reject_url: Some("/admin/disputes/appeals/1/reject"),
    };

    let pending = appeal();
    let view = base(&pending);
    let expected = page(&cases, "show_new_appeal");
    assert_eq!(show::render(&view), expected.body);
    assert_eq!(show::page_title(&view), expected.page_title);
    assert_eq!(
        show::heading_actions(&view, &no_actions),
        expected.heading_actions
    );

    let expected = page(&cases, "show_new_appeal_forbidden");
    assert_eq!(
        show::render(&Show {
            can_appeal: false,
            target_link: "https://local.example/@alice/7",
            ..base(&pending)
        }),
        expected.body
    );

    let submitted = Appeal {
        persisted: true,
        ..appeal()
    };
    let overruled = Show {
        overruled: true,
        appeal: &submitted,
        ..base(&submitted)
    };
    let expected = page(&cases, "show_overruled");
    assert_eq!(show::render(&overruled), expected.body);
    assert_eq!(
        show::heading_actions(&overruled, &actions),
        expected.heading_actions
    );

    let approved = Appeal {
        persisted: true,
        handled_by: Some((Some("mod"), "/admin/accounts/3")),
        ..appeal()
    };
    let expected = page(&cases, "show_approved");
    let approved_page = Show {
        overruled: true,
        appeal: &approved,
        ..base(&approved)
    };
    assert_eq!(show::render(&approved_page), expected.body);
    // The generator's `can?` allows every action; the controller asks the policy.
    assert_eq!(
        show::heading_actions(&approved_page, &actions),
        expected.heading_actions
    );

    let rejected = Appeal {
        persisted: true,
        rejected: true,
        handled_by: Some((Some("mod"), "/admin/accounts/3")),
        ..appeal()
    };
    let expected = page(&cases, "show_rejected");
    assert_eq!(
        show::render(&Show {
            appeal: &rejected,
            ..base(&rejected)
        }),
        expected.body
    );

    // Without `can?(:show, @appeal)` the handler is not shown.
    let hidden = Appeal {
        persisted: true,
        rejected: true,
        account_link: "https://local.example/@alice",
        ..appeal()
    };
    let expected = page(&cases, "show_rejected_forbidden");
    let forbidden = Show {
        appeal: &hidden,
        can_appeal: false,
        target_link: "https://local.example/@alice/7",
        ..base(&hidden)
    };
    assert_eq!(show::render(&forbidden), expected.body);
    assert_eq!(
        show::heading_actions(&forbidden, &no_actions),
        expected.heading_actions
    );

    let expected = page(&cases, "show_report");
    assert_eq!(
        show::render(&Show {
            report: Some((3, "/admin/reports/3")),
            ..base(&pending)
        }),
        expected.body
    );
}
