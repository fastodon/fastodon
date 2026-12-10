use std::collections::HashMap;

use chrono::DateTime;
use mastodon::app::helpers::admin_helpers::action_logs_helper;
use mastodon::app::views::admin::action_logs::action_log::{self, ActionLog as Entry};
use mastodon::app::views::admin::action_logs::index::{self, Index};
use mastodon::app::views::views_i18n::t;
use mastodon::config::routes::Routes;
use mastodon::models::admin_action_log::ActionLog;
use serde_json::{json, Value};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

#[derive(serde::Deserialize)]
struct Fixture {
    index_empty: Page,
    index: Page,
    index_filtered: Page,
    entries: HashMap<String, Value>,
    entries_de: HashMap<String, Value>,
}

fn oracle() -> Fixture {
    serde_json::from_str(include_str!("fixtures/admin_action_logs.json")).expect("fixture parses")
}

const URL: &str = "https://cb6e6126.ngrok.io/admin/action_logs";
const PAGINATION: &str = "<!-- pagination -->";
const MISSING_AVATAR: &str = "/avatars/original/missing.png";
const BOB_AVATAR: &str = "/system/accounts/avatars/000/000/002/original/avatar.png";
const LONG: &str = "An announcement that runs well past thirty characters";

fn log(id: i64, action: &str, target_type: &str, target_id: i64) -> ActionLog {
    ActionLog {
        id,
        account_id: 1,
        action: action.to_owned(),
        created_at: DateTime::from_timestamp(1_700_000_000 + id, 0)
            .unwrap()
            .naive_utc(),
        human_identifier: None,
        permalink: None,
        recorded_changes: None,
        recorded_changes_format: None,
        route_param: None,
        target_id: Some(target_id),
        target_type: Some(target_type.to_owned()),
        updated_at: DateTime::UNIX_EPOCH.naive_utc(),
        moderation_subscription_id: None,
    }
}

fn named(id: i64, action: &str, target_type: &str, target_id: i64, name: &str) -> ActionLog {
    ActionLog {
        human_identifier: Some(name.to_owned()),
        ..log(id, action, target_type, target_id)
    }
}

/// The partial as `action_logs_controller::render_items` fills it; `subscription` is the
/// subscription's id and name, `None` once deleted.
fn render(
    locale: &str,
    log: &ActionLog,
    subscription: Option<(i64, Option<&str>)>,
) -> Result<String, String> {
    let routes = Routes::new("cb6e6126.ngrok.io", true);
    let (username, avatar_url) = match log.account_id {
        1 => ("alice", MISSING_AVATAR),
        2 => ("bob", BOB_AVATAR),
        -99 => ("cb6e6126.ngrok.io", MISSING_AVATAR),
        other => panic!("no account {other}"),
    };
    let target = action_logs_helper::log_target(
        log,
        &routes,
        t(locale, "admin.action_logs.deleted_account"),
        t(locale, "admin.action_logs.unavailable_instance"),
    )
    .map_err(|error| error.to_string())?;
    let title = action_logs_helper::action_log_title(locale, log, username, target.as_ref())
        .map_err(|error| error.to_string())?;
    let changes =
        action_logs_helper::recorded_changes(locale, log).map_err(|error| error.to_string())?;
    let subscription = log
        .moderation_subscription_id
        .map(|_| action_logs_helper::action_log_subscription(locale, &routes, subscription));
    Ok(action_log::render(&Entry {
        avatar_url,
        title: &title,
        changes: changes.as_deref(),
        subscription: subscription.as_deref(),
        created_at: &mastodon::vendor::ruby_datetime::naive_time_iso8601(log.created_at),
    }))
}

fn entries() -> Vec<(&'static str, ActionLog, Option<(i64, Option<&'static str>)>)> {
    let tag_changes = |id: i64, changes: Value| ActionLog {
        recorded_changes: Some(changes),
        ..named(id, "update", "Tag", 25, "rust")
    };
    let suggested = |id: i64, subscription: i64| ActionLog {
        moderation_subscription_id: Some(subscription),
        ..named(id, "create", "DomainBlock", 13, "bad.example")
    };
    vec![
        (
            "account",
            named(1, "suspend", "Account", 7, "carol@remote.example"),
            None,
        ),
        ("account_deleted", log(2, "suspend", "Account", 7), None),
        (
            "user",
            ActionLog {
                account_id: 2,
                route_param: Some("42".to_owned()),
                ..named(3, "approve", "User", 8, "dave")
            },
            None,
        ),
        ("user_deleted", named(4, "approve", "User", 8, "dave"), None),
        (
            "user_role",
            named(5, "create", "UserRole", 9, "Moderator"),
            None,
        ),
        (
            "username_block",
            named(6, "create", "UsernameBlock", 10, "bad"),
            None,
        ),
        ("report", named(7, "resolve", "Report", 11, "11"), None),
        (
            "report_without_identifier",
            log(8, "resolve", "Report", 12),
            None,
        ),
        (
            "domain_block",
            named(9, "create", "DomainBlock", 13, "bad.example"),
            None,
        ),
        (
            "instance_unavailable",
            log(10, "destroy", "Instance", 14),
            None,
        ),
        (
            "status",
            ActionLog {
                permalink: Some("https://remote.example/@carol/15".to_owned()),
                ..named(11, "destroy", "Status", 15, "carol")
            },
            None,
        ),
        (
            "collection",
            ActionLog {
                permalink: Some("https://cb6e6126.ngrok.io/@alice/collections/16".to_owned()),
                ..named(12, "update", "Collection", 16, "Picks")
            },
            None,
        ),
        (
            "account_warning",
            named(13, "create", "AccountWarning", 17, "carol"),
            None,
        ),
        (
            "announcement",
            named(14, "create", "Announcement", 18, LONG),
            None,
        ),
        (
            "ip_block",
            named(15, "create", "IpBlock", 19, "<192.0.2.0/24>"),
            None,
        ),
        ("custom_emoji", log(16, "create", "CustomEmoji", 20), None),
        (
            "canonical_email_block",
            named(17, "create", "CanonicalEmailBlock", 21, "0123456789abcdef"),
            None,
        ),
        (
            "appeal",
            ActionLog {
                route_param: Some("23".to_owned()),
                ..named(18, "approve", "Appeal", 22, "carol")
            },
            None,
        ),
        (
            "appeal_deleted",
            named(19, "reject", "Appeal", 22, "carol"),
            None,
        ),
        (
            "relay",
            named(20, "enable", "Relay", 24, "https://relay.example/actor"),
            None,
        ),
        ("tag", named(21, "update", "Tag", 25, "rust"), None),
        (
            "moderation_subscription",
            named(
                22,
                "create",
                "ModerationSubscription",
                61,
                "Shared blocklist",
            ),
            None,
        ),
        (
            "tag_changes",
            tag_changes(23, json!({ "usable": true, "trendable": false })),
            None,
        ),
        (
            "tag_changes_unset",
            tag_changes(24, json!({ "listable": null })),
            None,
        ),
        (
            "status_changes",
            ActionLog {
                permalink: Some("https://remote.example/@carol/15".to_owned()),
                recorded_changes: Some(json!({ "usable": true })),
                ..named(25, "update", "Status", 15, "carol")
            },
            None,
        ),
        (
            "automated",
            ActionLog {
                account_id: -99,
                ..named(26, "create", "DomainBlock", 13, "bad.example")
            },
            None,
        ),
        (
            "suggested",
            suggested(27, 61),
            Some((61, Some("Shared <blocklist>"))),
        ),
        ("suggested_deleted", suggested(28, 62), None),
    ]
}

fn assert_entry(locale: &str, name: &str, expected: &Value, rendered: Result<String, String>) {
    match (expected.get("body"), rendered) {
        (Some(body), Ok(rendered)) => assert_eq!(&Value::String(rendered), body, "{name}"),
        (None, Err(_)) => assert!(expected.get("error").is_some(), "{name}"),
        (expected, rendered) => panic!("{locale} {name}: expected {expected:?}, got {rendered:?}"),
    }
}

#[test]
fn each_action_log_entry_matches_the_haml_partial() {
    let fixture = oracle();
    let entries = entries();
    assert_eq!(
        entries.len(),
        fixture.entries.len(),
        "an entry was added or removed"
    );
    for (name, log, subscription) in &entries {
        assert_entry(
            "en",
            name,
            &fixture.entries[*name],
            render("en", log, *subscription),
        );
    }
    let (_, tag_changes, _) = entries
        .iter()
        .find(|(name, _, _)| *name == "tag_changes")
        .unwrap();
    assert_entry(
        "de",
        "tag_changes",
        &fixture.entries_de["tag_changes"],
        render("de", tag_changes, None),
    );
}

#[test]
fn the_admin_action_logs_index_matches_the_haml_oracle() {
    let fixture = oracle();
    let accounts = vec![(1, "alice".to_owned()), (2, "bob".to_owned())];
    let action_types = action_logs_helper::sorted_action_log_types(|key| t("en", key).to_owned());
    let entries = entries();
    let item = |name: &str| {
        let (_, log, _) = entries.iter().find(|(entry, _, _)| *entry == name).unwrap();
        render("en", log, None).unwrap()
    };
    let items = vec![item("domain_block"), item("user")];
    let index = |items: &[String], target_account_id, account_id, action_type| {
        index::render(&Index {
            locale: "en",
            url: URL,
            target_account_id,
            accounts: &accounts,
            account_id,
            action_types: &action_types,
            action_type,
            items,
            pagination: PAGINATION,
        })
    };

    assert_eq!(index::page_title("en"), fixture.index_empty.page_title);
    assert_eq!(index(&[], None, None, None), fixture.index_empty.body);
    assert_eq!(index(&items, None, None, None), fixture.index.body);
    assert_eq!(
        index(&items, Some("5"), Some("2"), Some("approve_user")),
        fixture.index_filtered.body
    );
}
