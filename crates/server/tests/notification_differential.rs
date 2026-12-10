use crate::support::corpus::{boolean_tf, optional_text};
use mastodon::models::notification::{
    browsable, legacy_type_for_activity, resolve_type, KnownType, NotificationType,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn opt_integer(cell: &str) -> Option<i64> {
    cell.strip_prefix('I')
        .map(|n| n.parse().expect("integer cell"))
}

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_commented(&format!("{FIXTURES}{name}"))
}

#[test]
fn properties_and_types_match_ruby_in_order() {
    let rows = rows("notification_properties.tsv");
    assert_eq!(
        rows.len(),
        17,
        "TYPES should have exactly 17 entries: {}",
        rows.len()
    );
    assert_eq!(rows.len(), KnownType::ALL.len());

    let mut divergences = Vec::new();

    for (row, expected_known) in rows.iter().zip(KnownType::ALL) {
        let name = optional_text(&row[0]).unwrap_or_default();
        let filterable = boolean_tf(&row[1]);
        let baseline = boolean_tf(&row[2]);

        if name != expected_known.name() {
            divergences.push(format!(
                "position mismatch: Ruby has {name:?} where the port declares {:?}",
                expected_known.name()
            ));
            continue;
        }

        let properties = expected_known.properties();
        if properties.filterable != filterable || properties.baseline != baseline {
            divergences.push(format!(
                "{name}: properties {properties:?} but Ruby says filterable={filterable} \
                 baseline={baseline}"
            ));
        }
    }

    assert!(divergences.is_empty(), "{}", divergences.join("\n"));
}

#[test]
fn legacy_type_class_map_matches_ruby() {
    let rows = rows("notification_legacy_type_map.tsv");
    assert_eq!(
        rows.len(),
        7,
        "LEGACY_TYPE_CLASS_MAP should have exactly 7 entries"
    );

    let mut seen = 0;
    let mut divergences = Vec::new();

    for row in &rows {
        let activity_type = optional_text(&row[0]).unwrap_or_default();
        let expected_type = optional_text(&row[1]).unwrap_or_default();
        seen += 1;

        let actual = legacy_type_for_activity(&activity_type).map(KnownType::name);
        if actual != Some(expected_type.as_str()) {
            divergences.push(format!(
                "{activity_type}: {actual:?} but Ruby says {expected_type:?}"
            ));
        }
    }

    assert_eq!(seen, rows.len(), "every fixture row must be read");
    assert!(divergences.is_empty(), "{}", divergences.join("\n"));

    assert_eq!(legacy_type_for_activity("Report"), None);
    assert_eq!(legacy_type_for_activity(""), None);
}

#[test]
fn type_resolution_matches_ruby_including_the_crash_path() {
    let rows = rows("notification_type_resolution.tsv");
    assert_eq!(
        rows.len(),
        70,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();
    let mut crashes_seen = 0;

    for row in &rows {
        let stored_type = optional_text(&row[0]);
        let activity_type = optional_text(&row[1]);
        let outcome = row[2].as_str();
        let expected_type = optional_text(&row[3]);

        let actual = resolve_type(stored_type.as_deref(), activity_type.as_deref());

        match outcome {
            "OK" => {
                let expected_type = expected_type.expect("an OK row records the resolved type");
                let expected = match KnownType::from_name(&expected_type) {
                    Some(known) => NotificationType::Known(known),
                    None => NotificationType::Other(expected_type.clone()),
                };
                if actual != Some(expected.clone()) {
                    divergences.push(format!(
                        "stored={stored_type:?} activity={activity_type:?}: {actual:?} but \
                         Ruby resolved to {expected:?}"
                    ));
                }
            }
            "ERR" => {
                crashes_seen += 1;
                if actual.is_some() {
                    divergences.push(format!(
                        "stored={stored_type:?} activity={activity_type:?}: Ruby raises \
                         NoMethodError but the port returned {actual:?} instead of None"
                    ));
                }
            }
            other => panic!("unknown outcome cell {other:?}"),
        }
    }

    assert!(
        crashes_seen >= 3,
        "the corpus no longer exercises the NoMethodError crash path ({crashes_seen} found)"
    );
    assert!(
        divergences.is_empty(),
        "{} divergences over {} rows:\n{}",
        divergences.len(),
        rows.len(),
        divergences.join("\n")
    );
}

#[test]
fn browsable_matches_ruby() {
    let rows = rows("notification_browsable.tsv");
    assert_eq!(
        rows.len(),
        144,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();

    for row in &rows {
        let types_csv = optional_text(&row[0]).unwrap_or_default();
        let exclude_csv = optional_text(&row[1]).unwrap_or_default();
        let from_account_id = opt_integer(&row[2]);
        let include_filtered = boolean_tf(&row[3]);
        let expected_filtered = boolean_tf(&row[4]);
        let expected_from_account = boolean_tf(&row[5]);
        let expected_type_filter = boolean_tf(&row[6]);
        let expected_requested_csv = optional_text(&row[7]).unwrap_or_default();

        let types: Vec<&str> = if types_csv.is_empty() {
            Vec::new()
        } else {
            types_csv.split(',').collect()
        };
        let exclude_types: Vec<&str> = if exclude_csv.is_empty() {
            Vec::new()
        } else {
            exclude_csv.split(',').collect()
        };
        let expected_requested: Vec<&str> = if expected_requested_csv.is_empty() {
            Vec::new()
        } else {
            expected_requested_csv.split(',').collect()
        };

        let query = browsable(&types, &exclude_types, from_account_id, include_filtered);

        let requested_names: Vec<&str> = query.requested_types.iter().map(|k| k.name()).collect();

        if requested_names != expected_requested {
            divergences.push(format!(
                "types={types:?} exclude={exclude_types:?}: requested_types {requested_names:?} \
                 but Ruby says {expected_requested:?}"
            ));
        }
        if query.applies_filtered_false != expected_filtered {
            divergences.push(format!(
                "types={types:?} exclude={exclude_types:?} from={from_account_id:?} \
                 include_filtered={include_filtered}: applies_filtered_false \
                 {} but Ruby says {expected_filtered}",
                query.applies_filtered_false
            ));
        }
        if query.applies_from_account != expected_from_account {
            divergences.push(format!(
                "types={types:?} exclude={exclude_types:?} from={from_account_id:?}: \
                 applies_from_account {} but Ruby says {expected_from_account}",
                query.applies_from_account
            ));
        }
        if query.applies_type_filter != expected_type_filter {
            divergences.push(format!(
                "types={types:?} exclude={exclude_types:?}: applies_type_filter {} but Ruby \
                 says {expected_type_filter}",
                query.applies_type_filter
            ));
        }
    }

    assert!(
        divergences.is_empty(),
        "{} divergences over {} rows:\n{}",
        divergences.len(),
        rows.len(),
        divergences
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
