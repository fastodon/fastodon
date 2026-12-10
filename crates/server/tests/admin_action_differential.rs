use mastodon::app::lib::validation_error_formatter::ToEntry;
use mastodon::models::admin_account_action as account_action;
use mastodon::models::admin_base_action as base_action;
use mastodon::models::admin_collection_batch_action as collection_batch_action;
use mastodon::models::admin_status_batch_action as status_batch_action;

#[test]
fn the_base_action_validation_matches_ruby() {
    let cases: [(Option<&str>, Option<i64>, &[&str]); 5] = [
        (
            None,
            None,
            &[
                "Type can't be blank",
                "Current account can't be blank",
                "Type is not included in the list",
            ],
        ),
        (Some("report"), Some(1), &[]),
        (
            Some("bogus"),
            Some(1),
            &["Type is not included in the list"],
        ),
        (
            Some(""),
            Some(1),
            &["Type can't be blank", "Type is not included in the list"],
        ),
        (
            Some("remove_from_report"),
            None,
            &["Current account can't be blank"],
        ),
    ];

    for (action_type, current_account_id, expected) in cases {
        for types in [&status_batch_action::TYPES, &collection_batch_action::TYPES] {
            let got: Vec<String> = base_action::validate(action_type, current_account_id, types)
                .iter()
                .map(|error| error.message())
                .collect();
            assert_eq!(got, expected, "validation for {action_type:?}");
        }
    }

    assert_eq!(status_batch_action::TYPES, ["report", "remove_from_report"]);
    assert_eq!(
        collection_batch_action::TYPES,
        ["report", "remove_from_report"]
    );
    assert!(base_action::is_send_email_notification_default());

    assert!(base_action::is_warnable(true, true));
    assert!(!base_action::is_warnable(false, true));
    assert!(!base_action::is_warnable(true, false));
}

#[test]
fn the_report_status_id_set_operations_match_ruby() {
    assert_eq!(
        status_batch_action::merge_report_status_ids(&[1, 2], &[2, 3, 3]),
        vec![1, 2, 3],
        "the union is uniqued and keeps the existing order"
    );
    assert_eq!(
        status_batch_action::merge_report_status_ids(&[], &[7]),
        vec![7]
    );
    assert_eq!(
        status_batch_action::remove_report_status_ids(&[1, 2, 3], &[2]),
        vec![1, 3]
    );
    assert_eq!(
        status_batch_action::remove_report_status_ids(&[1], &[9]),
        vec![1],
        "removing an id the report never had is a no-op"
    );

    assert_eq!(
        collection_batch_action::union(&[1, 2], &[2, 3]),
        vec![1, 2, 3]
    );
    assert_eq!(
        collection_batch_action::difference(&[1, 2, 3], &[2]),
        vec![1, 3]
    );
}

#[test]
fn the_account_action_decisions_match_ruby() {
    type Case = (
        Option<&'static str>,
        Option<i64>,
        Option<i64>,
        &'static [&'static str],
    );
    let cases: [Case; 5] = [
        (
            None,
            None,
            None,
            &[
                "Type can't be blank",
                "Current account can't be blank",
                "Type is not included in the list",
                "Target account can't be blank",
            ],
        ),
        (Some("suspend"), Some(1), Some(2), &[]),
        (
            Some("bogus"),
            Some(1),
            Some(2),
            &["Type is not included in the list"],
        ),
        (
            Some(""),
            Some(1),
            None,
            &[
                "Type can't be blank",
                "Type is not included in the list",
                "Target account can't be blank",
            ],
        ),
        (
            Some("none"),
            None,
            Some(2),
            &["Current account can't be blank"],
        ),
    ];

    for (action_type, current, target, expected) in cases {
        let got: Vec<String> = account_action::validate(action_type, current, target)
            .iter()
            .map(|error| error.message())
            .collect();
        assert_eq!(got, expected, "validation for {action_type:?}");
    }

    assert_eq!(
        account_action::types_for_account(true),
        ["none", "disable", "sensitive", "silence", "suspend"]
    );
    assert_eq!(
        account_action::types_for_account(false),
        ["sensitive", "silence", "suspend"]
    );
    assert_eq!(
        account_action::disabled_types_for_account(true, false),
        Some(vec!["silence", "suspend"])
    );
    assert_eq!(
        account_action::disabled_types_for_account(false, true),
        Some(vec!["silence"])
    );
    assert_eq!(
        account_action::disabled_types_for_account(false, false),
        None
    );

    assert_eq!(account_action::text_for_warning(None, None), "");
    assert_eq!(account_action::text_for_warning(Some("p"), None), "p");
    assert_eq!(account_action::text_for_warning(None, Some("t")), "t");
    assert_eq!(
        account_action::text_for_warning(Some("p"), Some("t")),
        "p\n\nt"
    );

    assert!(account_action::is_log_worthy("none", "text"));
    assert!(!account_action::is_log_worthy("none", "  "));
    assert!(!account_action::is_log_worthy("suspend", "text"));
}
