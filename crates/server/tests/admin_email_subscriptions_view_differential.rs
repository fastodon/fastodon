use crate::support::views::{assets_with, symbol};
use std::collections::HashMap;

use mastodon::app::views::admin::email_subscriptions;
use mastodon::app::views::admin::email_subscriptions::accounts::show as account_show;
use mastodon::app::views::admin::email_subscriptions::additional_footer_texts::show as footer_show;
use mastodon::app::views::admin::email_subscriptions::index::{self, AccountRow, Index, Role};
use mastodon::app::views::admin::email_subscriptions::setups::show as setup_show;
use mastodon::app::views::admin::email_subscriptions::status;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_email_subscriptions.json"))
        .expect("fixture parses")
}

const ELEPHANT: &str = "<svg class=\"elephant\"></svg>";
const PAGINATION: &str = "<!-- pagination -->";

fn edit_link(id: i64) -> String {
    format!(
        "<a title=\"Edit role\" class=\"table-icon-link\" href=\"/admin/roles/{id}/edit\">{}</a>",
        symbol("edit")
    )
}

fn open_link(id: i64) -> String {
    format!(
        "<a class=\"table-icon-link\" href=\"/admin/email_subscriptions/accounts/{id}\">{}</a>",
        symbol("chevron_right")
    )
}

fn avatar(id: i64) -> String {
    format!(
        "<img width=\"24\" height=\"24\" alt=\"\" class=\"avatar\" \
         src=\"https://cb6e6126.ngrok.io/avatars/{id}.png\" />"
    )
}

const MANAGE_ROLES: &str =
    "<a class=\"button button-secondary\" href=\"/admin/roles\">Manage roles</a>";
const MANAGE_ROLES_BUTTON: &str = "<a class=\"button\" href=\"/admin/roles\">Manage roles</a>";
const PRIVACY_LINK: &str =
    "<a class=\"button button-secondary\" href=\"/admin/settings/about\">Manage</a>";
const FOOTER_LINK: &str = "<a class=\"button button-secondary\" \
                           href=\"/admin/email_subscriptions/additional_footer_text\">Manage</a>";
const DISABLE_LINK: &str = "<a class=\"button button-secondary button--destructive\" \
                            data-method=\"post\" data-confirm=\"Are you sure?\" \
                            href=\"/admin/email_subscriptions/disable\">Disable</a>";
const PURGE_LINK: &str = "<a class=\"button button-secondary button--destructive\" \
                          data-method=\"post\" data-confirm=\"Are you sure?\" \
                          href=\"/admin/email_subscriptions/purge\">Erase data</a>";
const SETUP_LINK: &str =
    "<a class=\"button\" href=\"/admin/email_subscriptions/setup\">Get started</a>";

#[test]
fn the_admin_email_subscriptions_pages_match_the_haml_oracle() {
    let cases = oracle();
    let assets = assets_with(&[("elephant_ui.svg", ELEPHANT)]);

    let roles = [
        Role {
            name: "Newsletter Editor",
            users_count: 3,
            edit_link: "",
        },
        Role {
            name: "Admin",
            users_count: 1,
            edit_link: "",
        },
    ];
    let first_edit = edit_link(1);
    let second_edit = edit_link(2);
    let roles = vec![
        Role {
            edit_link: &first_edit,
            ..roles[0]
        },
        Role {
            edit_link: &second_edit,
            ..roles[1]
        },
    ];

    let statuses: Vec<String> = [(true, true), (true, false), (false, true)]
        .into_iter()
        .map(|(can_manage, enabled)| status::render("en", can_manage, enabled))
        .collect();
    let avatars: Vec<String> = (1..=3).map(avatar).collect();
    let opens: Vec<String> = (1..=3).map(open_link).collect();
    let accounts = vec![
        AccountRow {
            avatar_tag: &avatars[0],
            display_name: "Alice",
            status: &statuses[0],
            subscribers: "120",
            last_email: Some("Nov 14, 2023, 22:13"),
            open_link: &opens[0],
        },
        AccountRow {
            avatar_tag: &avatars[1],
            display_name: "Bob",
            status: &statuses[1],
            subscribers: "0",
            last_email: None,
            open_link: &opens[1],
        },
        AccountRow {
            avatar_tag: &avatars[2],
            display_name: "Carol",
            status: &statuses[2],
            subscribers: "4",
            last_email: None,
            open_link: &opens[2],
        },
    ];

    let base = Index {
        locale: "en",
        enabled: true,
        feature_available: true,
        assets: &assets,
        roles: &roles,
        manage_roles_link: MANAGE_ROLES,
        manage_roles_button: MANAGE_ROLES_BUTTON,
        accounts: &accounts,
        privacy_policy_link: PRIVACY_LINK,
        footer_text_link: FOOTER_LINK,
        disable_link: DISABLE_LINK,
        purge_link: PURGE_LINK,
        setup_link: SETUP_LINK,
    };

    let enabled = &cases["index_enabled"];
    assert_eq!(email_subscriptions::page_title("en"), enabled.page_title);
    assert_eq!(email_subscriptions::heading("en"), enabled.heading);
    assert_eq!(index::render(&base), enabled.body);

    assert_eq!(
        index::render(&Index {
            roles: &[],
            accounts: &[],
            ..base
        }),
        cases["index_enabled_empty"].body
    );

    assert_eq!(
        index::render(&Index {
            enabled: false,
            roles: &[],
            accounts: &[],
            ..base
        }),
        cases["index_disabled"].body
    );

    assert_eq!(
        index::render(&Index {
            enabled: false,
            feature_available: false,
            roles: &[],
            accounts: &[],
            ..base
        }),
        cases["index_disabled_unavailable"].body
    );

    let setup = &cases["setup"];
    assert_eq!(setup_show::page_title("en"), setup.page_title);
    assert_eq!(setup_show::heading("en"), setup.heading);
    assert_eq!(
        setup_show::render(&setup_show::Show {
            locale: "en",
            url: "/admin/email_subscriptions/setup",
            authenticity_token: None,
            error_messages: "",
            agreement_email_volume: false,
            agreement_privacy_and_terms: false,
        }),
        setup.body
    );

    let footer = &cases["footer_text"];
    assert_eq!(footer_show::page_title("en"), footer.page_title);
    assert_eq!(
        footer_show::render(&footer_show::Show {
            locale: "en",
            url: "/admin/email_subscriptions/additional_footer_text",
            authenticity_token: None,
            error_messages: "",
            email_footer_text: Some("Bye"),
        }),
        footer.body
    );

    let delete_link = format!(
        "<a data-method=\"delete\" data-confirm=\"reader@example.test will no longer receive \
         emails from Alice. This action cannot be undone.\" \
         class=\"table-icon-link table-icon-link--danger\" \
         href=\"/admin/email_subscriptions/11\">{}</a>",
        symbol("delete")
    );
    let subscribers = vec![account_show::Subscriber {
        email: "reader@example.test",
        created_at_label: "Nov 14, 2023, 22:13",
        delete_link: &delete_link,
    }];

    let account = &cases["account"];
    let alice = account_show::Show {
        locale: "en",
        display_name: "Alice",
        acct: "alice",
        account_path: "/admin/accounts/1",
        enable_path: None,
        disable_path: Some("/admin/email_subscriptions/accounts/1/disable"),
        status: &statuses[0],
        subscribers_count: 120,
        last_email: Some("Nov 14, 2023, 22:13"),
        notice: account_show::Notice::Consent,
        assets: &assets,
        roles_path: "/admin/roles",
        subscribers: &subscribers,
        pagination: PAGINATION,
    };
    assert_eq!(account_show::page_title("en", "Alice"), account.page_title);
    assert_eq!(account_show::heading(&alice), account.heading);
    assert_eq!(account_show::render(&alice), account.body);

    let disabled = &cases["account_disabled"];
    let bob = account_show::Show {
        display_name: "Bob",
        acct: "bob",
        account_path: "/admin/accounts/2",
        enable_path: Some("/admin/email_subscriptions/accounts/2/enable"),
        disable_path: None,
        status: &statuses[1],
        subscribers_count: 0,
        last_email: None,
        notice: account_show::Notice::Disabled,
        subscribers: &[],
        ..alice
    };
    assert_eq!(account_show::page_title("en", "Bob"), disabled.page_title);
    assert_eq!(account_show::heading(&bob), disabled.heading);
    assert_eq!(account_show::render(&bob), disabled.body);

    let no_access = &cases["account_no_access"];
    let carol = account_show::Show {
        display_name: "Carol",
        acct: "carol",
        account_path: "/admin/accounts/3",
        enable_path: None,
        disable_path: None,
        status: &statuses[2],
        subscribers_count: 4,
        last_email: None,
        notice: account_show::Notice::NoAccess,
        subscribers: &[],
        ..alice
    };
    assert_eq!(
        account_show::page_title("en", "Carol"),
        no_access.page_title
    );
    assert_eq!(account_show::heading(&carol), no_access.heading);
    assert_eq!(account_show::render(&carol), no_access.body);
}
