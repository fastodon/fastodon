use chrono::NaiveDate;
use serde_json::Value;

use mastodon::app::helpers::admin_helpers::content_policies_helper::moderation_subscription_policy_list;
use mastodon::app::helpers::admin_helpers::moderation_subscriptions_helper::{
    moderation_subscription_action_label, moderation_subscription_apply_conditions_label,
    moderation_subscription_badge,
};
use mastodon::app::helpers::admin_helpers::moderation_suggestions_helper::{
    advisory_action_icon_name, suggestion_status_badge,
};
use mastodon::app::views::admin::moderation_subscriptions::{
    advisory, edit, form, index, links, logs, moderation_subscription, new, show,
};
use mastodon::app::views::admin::moderation_suggestions::moderation_suggestions::{
    self, AdvisoryEntry, Subscription, SuggestionEntry,
};
use mastodon::app::views::admin::moderation_suggestions::{
    index as suggestions_index, moderation_suggestion_target,
};
use mastodon::app::views::shared::error_messages;
use mastodon::app::views::views_i18n::i18n_t_with;
use mastodon::config::Routes;
use mastodon::models::moderation_subscription::{Attributes, Error, ModerationSubscription};
use mastodon::models::moderation_subscription_advisory::Advisory;

fn oracle() -> Value {
    serde_json::from_str(include_str!("fixtures/admin_moderation_subscriptions.json"))
        .expect("fixture parses")
}

fn field<'a>(cases: &'a Value, case: &str, key: &str) -> &'a str {
    cases[case][key].as_str().expect("string field")
}

fn routes() -> Routes {
    Routes::new("cb6e6126.ngrok.io", true)
}

fn material_symbol(icon: &str) -> String {
    format!("<svg class=\"icon material-{icon}\"></svg> ")
}

#[allow(clippy::too_many_arguments)]
fn subscription(
    id: i64,
    name: &str,
    priority: i32,
    list_action: Option<i32>,
    (apply_automatically, preserve_relationships): (bool, bool),
    retract_automatically: bool,
    override_unattributed: bool,
    kind: i32,
) -> ModerationSubscription {
    let created_at = NaiveDate::from_ymd_opt(2026, 1, 1)
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .expect("valid time");
    ModerationSubscription {
        id,
        name: Some(name.to_owned()),
        kind,
        url: format!("https://lists.example/{id}.csv"),
        list_action,
        priority: Some(priority),
        override_unattributed,
        apply_automatically,
        retract_automatically,
        preserve_relationships,
        last_synced_at: None,
        created_at,
        updated_at: created_at,
    }
}

const NEVER: (bool, bool) = (false, true);
const SAFELY: (bool, bool) = (true, true);
const ALWAYS: (bool, bool) = (true, false);

fn subscriptions() -> [ModerationSubscription; 3] {
    let mut mixed = subscription(
        1,
        "Shared <block> list & co",
        1,
        None,
        NEVER,
        true,
        false,
        0,
    );
    mixed.last_synced_at =
        NaiveDate::from_ymd_opt(2026, 12, 7).and_then(|date| date.and_hms_opt(9, 30, 15));
    [
        mixed,
        subscription(2, "Friends", 5, Some(0), SAFELY, false, true, 0),
        subscription(3, "Spam", 10, Some(1), ALWAYS, true, false, 1),
    ]
}

fn advisory_row(id: i64, subscription_id: i64, action: i32, key: &str) -> Advisory {
    let created_at = NaiveDate::from_ymd_opt(2026, 1, 1)
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .expect("valid time");
    Advisory {
        id,
        moderation_subscription_id: subscription_id,
        action,
        target_type: 0,
        target_key: key.to_owned(),
        created_at,
        updated_at: created_at,
    }
}

fn links_for(path: &str) -> String {
    links::render(&links::Links {
        locale: "en",
        routes: &routes(),
        current_path: path,
        material_symbol: &material_symbol,
    })
}

fn form_page(attributes: &Attributes, errors: &[Error], persisted_id: Option<i64>) -> String {
    let fields = form::render(&form::FormFields {
        locale: "en",
        attributes,
        errors,
    })
    .expect("form renders");
    let messages = error_messages::render("en", errors.len(), &[]);
    match persisted_id {
        Some(id) => edit::render(&edit::Edit {
            locale: "en",
            url: &format!("/admin/moderation_subscriptions/{id}"),
            authenticity_token: None,
            persisted_id: id,
            error_messages: &messages,
            fields: &fields,
        }),
        None => new::render(&new::New {
            locale: "en",
            url: "/admin/moderation_subscriptions",
            authenticity_token: None,
            error_messages: &messages,
            fields: &fields,
        }),
    }
}

#[test]
fn the_moderation_subscription_helpers_match_the_haml_oracle() {
    let cases = oracle();
    let helpers = &cases["helpers"];
    for kind in ["default", "accept", "reject"] {
        assert_eq!(
            moderation_subscription_action_label("en", kind).expect("label"),
            helpers["action_labels"][kind].as_str().expect("label"),
            "{kind}"
        );
    }
    for kind in ["never", "safely", "always"] {
        assert_eq!(
            moderation_subscription_apply_conditions_label("en", kind).expect("label"),
            helpers["apply_conditions_labels"][kind]
                .as_str()
                .expect("label"),
            "{kind}"
        );
    }
    for record in subscriptions() {
        let action = record.list_action_name();
        assert_eq!(
            moderation_subscription_badge("en", action),
            helpers["badges"][action.unwrap_or("default")]
                .as_str()
                .map(str::to_owned)
        );
        assert_eq!(
            moderation_subscription_policy_list(
                record.apply_automatically,
                record.preserve_relationships,
                record.retract_automatically,
                |key| i18n_t_with("en", key, &[]),
            ),
            helpers["policy_lists"][record.id.to_string()]
                .as_str()
                .expect("policy list")
        );
    }
    for state in ["accept", "limit", "reject", "retract"] {
        assert_eq!(
            suggestion_status_badge("en", state).expect("badge"),
            helpers["status_badges"][state].as_str().map(str::to_owned),
            "{state}"
        );
    }
    for action in ["accept", "reject", "limit", "retract"] {
        assert_eq!(
            material_symbol(advisory_action_icon_name(action).expect("icon")),
            helpers["icons"][action].as_str().expect("icon")
        );
    }
    assert!(advisory_action_icon_name("other").is_err());
}

#[test]
fn the_moderation_subscription_pages_match_the_haml_oracle() {
    let cases = oracle();
    let routes = routes();
    let [mixed, allow, block] = subscriptions();
    let subscriptions = [mixed.clone(), allow.clone(), block.clone()];

    // index
    let items: Vec<String> = subscriptions
        .iter()
        .map(|record| moderation_subscription::render("en", &routes, record))
        .collect();
    let list_links = links_for("/admin/moderation_subscriptions");
    for (case, rendered_items, new_path) in [
        (
            "index_empty",
            &[][..],
            Some("/admin/moderation_subscriptions/new"),
        ),
        (
            "index",
            &items[..],
            Some("/admin/moderation_subscriptions/new"),
        ),
        ("index_no_create", &items[..], None),
    ] {
        assert_eq!(
            index::render(&index::Index {
                locale: "en",
                items: rendered_items,
            }),
            field(&cases, case, "body"),
            "{case}"
        );
        assert_eq!(index::page_title("en"), field(&cases, case, "page_title"));
        assert_eq!(
            index::heading("en", new_path, &list_links),
            field(&cases, case, "heading"),
            "{case}"
        );
    }

    // show
    let advisories: Vec<String> = [
        advisory_row(11, 1, 1, "bad.example"),
        advisory_row(12, 1, 2, "loud.example"),
        advisory_row(13, 1, 0, "xn--caf-dma.example"),
    ]
    .iter()
    .map(|row| advisory::render("en", &routes, row).expect("advisory renders"))
    .collect();
    for (case, record, rendered, can) in [
        ("show", &mixed, &advisories[..], true),
        ("show_unsynced", &allow, &[][..], false),
        ("show_json", &block, &[][..], true),
    ] {
        assert_eq!(
            show::render(&show::Show {
                locale: "en",
                routes: &routes,
                subscription: record,
                can_update: can,
                advisories: rendered,
                pagination: "<!-- pagination -->",
            })
            .expect("show renders"),
            field(&cases, case, "body"),
            "{case}"
        );
        assert_eq!(
            show::page_title("en", record),
            field(&cases, case, "page_title")
        );
        assert_eq!(
            if can {
                show::heading_actions("en", &routes, record.id)
            } else {
                Default::default()
            },
            field(&cases, case, "heading_actions"),
            "{case}"
        );
    }

    // new and edit
    assert_eq!(
        form_page(&Attributes::default(), &[], None),
        field(&cases, "new", "body")
    );
    assert_eq!(new::page_title("en"), field(&cases, "new", "page_title"));

    let mut invalid = Attributes {
        name: Some(String::new()),
        url: Some("ftp://lists.example".to_owned()),
        priority: Some("abc".to_owned()),
        retract_automatically: Some(false),
        ..Attributes::default()
    };
    invalid
        .assign_list_action(Some("reject"))
        .expect("list action");
    invalid
        .assign_apply_conditions("always")
        .expect("conditions");
    let errors = invalid.validate();
    assert_eq!(
        errors,
        [
            Error::NameBlank,
            Error::UrlInvalid,
            Error::PriorityNotANumber
        ]
    );
    assert_eq!(
        form_page(&invalid, &errors, None),
        field(&cases, "new_errors", "body")
    );

    assert_eq!(
        form_page(&allow.attributes(), &[], Some(2)),
        field(&cases, "edit", "body")
    );
    assert_eq!(
        edit::page_title("en", allow.name.as_deref()),
        field(&cases, "edit", "page_title")
    );

    let mut invalid = Attributes {
        name: Some("Friends <3".to_owned()),
        url: Some(String::new()),
        priority: Some("99999999999".to_owned()),
        ..Attributes::default()
    };
    invalid
        .assign_list_action(Some("accept"))
        .expect("list action");
    invalid
        .assign_apply_conditions("safely")
        .expect("conditions");
    let errors = invalid.validate();
    assert_eq!(
        errors,
        [
            Error::UrlBlank,
            Error::UrlInvalid,
            Error::PriorityOutOfRange
        ]
    );
    assert_eq!(
        form_page(&invalid, &errors, Some(2)),
        field(&cases, "edit_errors", "body")
    );
    assert_eq!(
        edit::page_title("en", invalid.name.as_deref()),
        field(&cases, "edit_errors", "page_title")
    );

    // logs
    let log_links = links_for("/admin/moderation_subscriptions/logs");
    for (case, items) in [
        ("logs_empty", Vec::new()),
        (
            "logs",
            vec!["ACTION_LOG(7)\n".to_owned(), "ACTION_LOG(5)\n".to_owned()],
        ),
    ] {
        assert_eq!(
            logs::render(&logs::Logs {
                locale: "en",
                items: &items,
                pagination: "<!-- pagination -->",
            }),
            field(&cases, case, "body"),
            "{case}"
        );
        assert_eq!("", field(&cases, case, "page_title"));
        assert_eq!(
            logs::heading("en", &log_links),
            field(&cases, case, "heading")
        );
    }
}

fn named(id: i64, name: &str) -> Option<Subscription<'_>> {
    Some(Subscription {
        id,
        name: Some(name),
    })
}

fn bad_advisories() -> Vec<AdvisoryEntry<'static>> {
    vec![
        AdvisoryEntry {
            action: "reject",
            subscription: named(1, "Shared <block> list & co"),
        },
        AdvisoryEntry {
            action: "accept",
            subscription: named(2, "Friends"),
        },
        AdvisoryEntry {
            action: "reject",
            subscription: named(3, "Spam"),
        },
        AdvisoryEntry {
            action: "limit",
            subscription: named(3, "Spam"),
        },
    ]
}

fn bad_suggestions() -> Vec<SuggestionEntry<'static>> {
    vec![
        SuggestionEntry {
            id: 21,
            action: "reject",
            subscription: named(1, "Shared <block> list & co"),
        },
        SuggestionEntry {
            id: 22,
            action: "limit",
            subscription: named(3, "Spam"),
        },
        SuggestionEntry {
            id: 23,
            action: "accept",
            subscription: named(2, "Friends"),
        },
    ]
}

fn suggestions_partial(
    advisories: &[AdvisoryEntry<'_>],
    suggestions: &[SuggestionEntry<'_>],
    can_apply: bool,
) -> String {
    moderation_suggestions::render(&moderation_suggestions::ModerationSuggestions {
        locale: "en",
        routes: &routes(),
        advisories,
        suggestions,
        can_apply,
        material_symbol: &material_symbol,
    })
    .expect("suggestions render")
}

#[test]
fn the_moderation_suggestion_pages_match_the_haml_oracle() {
    let cases = oracle();
    let routes = routes();
    let gone_suggestions = [SuggestionEntry {
        id: 24,
        action: "retract",
        subscription: None,
    }];

    let target = |key: &str, state: &str, first: i64, partial: &str| {
        moderation_suggestion_target::render(&moderation_suggestion_target::Target {
            locale: "en",
            routes: &routes,
            target_key: key,
            current_state: state,
            first_suggestion_id: first,
            material_symbol: &material_symbol,
            suggestions: partial,
        })
        .expect("target renders")
    };
    let page = |bad_state: &str, gone_state: &str, can_apply: bool| {
        let items = [
            target(
                "bad.example",
                bad_state,
                21,
                &suggestions_partial(&bad_advisories(), &bad_suggestions(), can_apply),
            ),
            target(
                "gone.example",
                gone_state,
                24,
                &suggestions_partial(&[], &gone_suggestions, can_apply),
            ),
        ];
        suggestions_index::render(&suggestions_index::Index {
            locale: "en",
            items: &items,
        })
    };

    let heading = suggestions_index::heading("en", &links_for("/admin/moderation_suggestions"));
    for case in [
        "suggestions_empty",
        "suggestions",
        "suggestions_limited_federation",
    ] {
        assert_eq!(heading, field(&cases, case, "heading"), "{case}");
        assert_eq!(
            suggestions_index::page_title("en"),
            field(&cases, case, "page_title")
        );
    }
    assert_eq!(
        suggestions_index::render(&suggestions_index::Index {
            locale: "en",
            items: &[],
        }),
        field(&cases, "suggestions_empty", "body")
    );
    assert_eq!(
        page("limit", "accept", true),
        field(&cases, "suggestions", "body")
    );
    assert_eq!(
        page("accept", "reject", false),
        field(&cases, "suggestions_limited_federation", "body")
    );

    assert_eq!(
        suggestions_partial(&bad_advisories(), &bad_suggestions()[..2], true),
        cases["instance_advisories"].as_str().expect("partial")
    );
    assert_eq!(
        suggestions_partial(&bad_advisories(), &[], false),
        cases["instance_advisories_no_suggestions"]
            .as_str()
            .expect("partial")
    );
}
