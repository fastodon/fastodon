use crate::support::corpus::{boolean_tf, optional_text};
use mastodon::models::list::{
    account_lists_limit_exceeded, is_title_valid, title_errors, RepliesPolicy, TitleError,
    PER_ACCOUNT_LIMIT, TITLE_LENGTH_LIMIT,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn integer(cell: &str) -> i64 {
    cell.strip_prefix('I')
        .unwrap_or_else(|| panic!("expected an integer cell, got {cell:?}"))
        .parse()
        .expect("integer cell")
}

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_commented(&format!("{FIXTURES}{name}"))
}

#[test]
fn constants_match_ruby() {
    let rows = rows("list_constants.tsv");
    assert_eq!(rows.len(), 2);

    for row in rows {
        match row[0].as_str() {
            "PER_ACCOUNT_LIMIT" => assert_eq!(PER_ACCOUNT_LIMIT, integer(&row[1])),
            "TITLE_LENGTH_LIMIT" => {
                assert_eq!(TITLE_LENGTH_LIMIT as i64, integer(&row[1]));
            }
            other => panic!("unexpected constant row {other:?}"),
        }
    }
}

#[test]
fn replies_policy_mapping_and_default_match_ruby() {
    let rows = rows("list_replies_policy.tsv");
    let mapping: Vec<&Vec<String>> = rows.iter().filter(|row| row[0] == "mapping").collect();

    assert_eq!(mapping.len(), 3);
    let expected_order = [
        ("list", RepliesPolicy::List),
        ("followed", RepliesPolicy::Followed),
        ("none", RepliesPolicy::None),
    ];

    for (row, (expected_name, expected_policy)) in mapping.iter().zip(expected_order) {
        let name = optional_text(&row[1]).unwrap_or_default();
        let value = integer(&row[2]);
        assert_eq!(name, expected_name);
        assert_eq!(RepliesPolicy::from_name(&name), Some(expected_policy));
        assert_eq!(
            RepliesPolicy::from_value(value as i32),
            Some(expected_policy)
        );
        assert_eq!(expected_policy.name(), name);
        assert_eq!(i64::from(expected_policy.value()), value);
    }

    let default_row = rows
        .iter()
        .find(|row| row[0] == "default")
        .expect("default row");
    assert_eq!(
        optional_text(&default_row[1]).unwrap_or_default(),
        RepliesPolicy::DEFAULT.name()
    );
}

#[test]
fn show_predicates_match_ruby() {
    let rows = rows("list_replies_policy.tsv");
    let predicate_rows: Vec<&Vec<String>> =
        rows.iter().filter(|row| row[0] == "predicates").collect();
    assert_eq!(predicate_rows.len(), 3);

    for row in predicate_rows {
        let policy = RepliesPolicy::from_name(&optional_text(&row[1]).unwrap_or_default())
            .expect("known policy name");
        let show_list = boolean_tf(&row[2]);
        let show_followed = boolean_tf(&row[3]);
        let show_none = boolean_tf(&row[4]);

        assert_eq!(policy.show_list(), show_list, "{policy:?} show_list?");
        assert_eq!(
            policy.show_followed(),
            show_followed,
            "{policy:?} show_followed?"
        );
        assert_eq!(policy.show_none(), show_none, "{policy:?} show_none?");
    }
}

#[test]
fn raw_valid_integers_round_trip() {
    let rows = rows("list_replies_policy.tsv");
    for row in rows.iter().filter(|row| row[0] == "raw_int_valid") {
        let raw_value = integer(&row[1]);
        let getter_name = optional_text(&row[2]).unwrap_or_default();
        let ruby_valid = boolean_tf(&row[3]);
        let errors = optional_text(&row[4]).unwrap_or_default();

        assert!(
            ruby_valid,
            "Ruby should consider raw value {raw_value} valid"
        );
        assert!(errors.is_empty());

        let policy = RepliesPolicy::from_value(raw_value as i32)
            .unwrap_or_else(|| panic!("{raw_value} should map to a known policy"));
        assert_eq!(policy.name(), getter_name);
    }
}

#[test]
fn raw_invalid_integers_are_rejected_not_crashed() {
    let rows = rows("list_replies_policy.tsv");
    for row in rows.iter().filter(|row| row[0] == "raw_int_invalid") {
        let raw_value = integer(&row[1]);
        let ruby_valid = boolean_tf(&row[3]);
        let errors = optional_text(&row[4]).unwrap_or_default();

        assert!(!ruby_valid, "Ruby should reject raw value {raw_value}");
        assert_eq!(errors, "is not included in the list");
        assert_eq!(
            RepliesPolicy::from_value(raw_value as i32),
            None,
            "raw {raw_value}"
        );
    }
}

#[test]
fn invalid_names_are_rejected_not_crashed() {
    let rows = rows("list_replies_policy.tsv");
    for row in rows.iter().filter(|row| row[0] == "name_invalid") {
        let raw_name = optional_text(&row[1]);
        let ruby_valid = boolean_tf(&row[3]);
        let errors = optional_text(&row[4]).unwrap_or_default();

        assert!(!ruby_valid);
        assert_eq!(errors, "is not included in the list");
        if let Some(name) = raw_name {
            assert_eq!(RepliesPolicy::from_name(&name), None);
        }
    }
}

#[test]
fn setter_int_normalizes_like_from_value_name() {
    let rows = rows("list_replies_policy.tsv");
    for row in rows.iter().filter(|row| row[0] == "setter_int_normalizes") {
        let raw_value = integer(&row[1]);
        let getter_name = optional_text(&row[2]).unwrap_or_default();
        let expected_name = optional_text(&row[3]).unwrap_or_default();
        assert_eq!(getter_name, expected_name);

        let policy = RepliesPolicy::from_value(raw_value as i32).expect("known policy");
        assert_eq!(policy.name(), getter_name);
    }
}

#[test]
fn title_matrix_matches_ruby() {
    let rows = rows("list_title_matrix.tsv");
    assert!(
        rows.len() >= 16,
        "expected the full title corpus: {}",
        rows.len()
    );

    for row in rows {
        let case_name = &row[0];
        let title = optional_text(&row[1]);
        let ruby_valid = boolean_tf(&row[3]);
        let ruby_errors_joined = optional_text(&row[4]).unwrap_or_default();

        let expected_errors: Vec<TitleError> = if ruby_errors_joined.is_empty() {
            Vec::new()
        } else {
            ruby_errors_joined
                .split('|')
                .map(|message| match message {
                    "can't be blank" => TitleError::Blank,
                    "is too long (maximum is 256 characters)" => TitleError::TooLong,
                    other => panic!("{case_name}: unrecognised title error {other:?}"),
                })
                .collect()
        };

        let actual_errors = title_errors(title.as_deref());
        assert_eq!(
            actual_errors, expected_errors,
            "{case_name}: title={title:?}"
        );
        assert_eq!(is_title_valid(title.as_deref()), ruby_valid, "{case_name}");
        assert_eq!(actual_errors.is_empty(), ruby_valid, "{case_name}");
    }
}

#[test]
fn account_lists_limit_boundary() {
    assert!(!account_lists_limit_exceeded(0));
    assert!(!account_lists_limit_exceeded(PER_ACCOUNT_LIMIT - 1));
    assert!(account_lists_limit_exceeded(PER_ACCOUNT_LIMIT));
    assert!(account_lists_limit_exceeded(PER_ACCOUNT_LIMIT + 1));
}
