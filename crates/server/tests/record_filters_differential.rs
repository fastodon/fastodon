use std::collections::HashMap;

use mastodon::models::record_filters::{
    account, announcement, follow_recommendation, invite, relationship,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
}

fn data_rows(name: &str) -> Vec<Vec<String>> {
    rows(name)
        .into_iter()
        .skip_while(|row| row[0].starts_with('#'))
        .skip(1)
        .collect()
}

fn parse_ruby_hash(text: &str) -> Vec<(String, String)> {
    let inner = text
        .trim()
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or("")
        .trim();

    if inner.is_empty() {
        return Vec::new();
    }

    inner
        .split(", \"")
        .map(|entry| {
            let entry = entry.trim_start_matches('"');
            let (key, value) = entry
                .split_once("\" => \"")
                .unwrap_or_else(|| panic!("malformed hash entry {entry:?} in {text:?}"));

            (key.to_owned(), value.trim_end_matches('"').to_owned())
        })
        .collect()
}

struct Case {
    params: Vec<(String, String)>,
    error: Option<String>,
    calls: Vec<(String, String)>,
}

fn cases(filter: &str) -> Vec<Case> {
    let all = rows("record_filters.tsv");
    let mut cases = Vec::new();

    for row in all.iter().skip(1) {
        if row[0] != filter {
            continue;
        }

        let index = &row[1];
        let calls = all
            .iter()
            .filter(|other| other[0] == format!("{filter}.call") && &other[1] == index)
            .map(|other| (other[3].clone(), other[4].clone()))
            .collect();

        cases.push(Case {
            params: parse_ruby_hash(&row[2]),
            error: if row[3].is_empty() {
                None
            } else {
                Some(row[3].clone())
            },
            calls,
        });
    }

    assert!(!cases.is_empty(), "no {filter} rows in the corpus");
    cases
}

fn check<S: std::fmt::Debug>(
    case: &Case,
    filter: &str,
    result: Result<Vec<S>, mastodon::models::record_filters::InvalidParameter>,
    dispatched: &[(String, String)],
) {
    match (&case.error, &result) {
        (Some(expected), Err(actual)) => {
            assert_eq!(
                format!("InvalidParameterError: {}", actual.0),
                *expected,
                "{filter} {:?}",
                case.params
            );
        }
        (Some(expected), Ok(scopes)) => panic!(
            "{filter} {:?} should have raised {expected:?}, produced {scopes:?}",
            case.params
        ),
        (None, Err(actual)) => panic!(
            "{filter} {:?} should have succeeded, raised {actual:?}",
            case.params
        ),
        (None, Ok(_)) => {}
    }

    assert_eq!(
        dispatched,
        case.calls.as_slice(),
        "{filter} {:?} dispatch sequence",
        case.params
    );
}

#[test]
fn account_filter_matches_ruby() {
    for case in cases("AccountFilter") {
        let mut dispatched = Vec::new();

        let drop_origin = case
            .params
            .iter()
            .any(|(k, v)| k == "origin" && v == "remote")
            && case
                .params
                .iter()
                .any(|(k, v)| k == "by_domain" && !v.trim().is_empty());

        let mut error = None;

        for (key, value) in &case.params {
            if drop_origin && key == "origin" {
                continue;
            }
            if account::IGNORED_PARAMS.contains(&key.as_str()) {
                continue;
            }
            if value.chars().all(char::is_whitespace) {
                continue;
            }

            dispatched.push((key.clone(), value.clone()));

            if let Err(err) = account::scope_for(key, value) {
                error = Some(err);
                break;
            }
        }

        let result = match error {
            Some(err) => Err(err),
            None => account::results(&case.params),
        };

        check(&case, "AccountFilter", result, &dispatched);
    }
}

#[test]
fn relationship_filter_matches_ruby() {
    for case in cases("RelationshipFilter") {
        let params = relationship::with_defaults(&case.params);

        let mut dispatched = Vec::new();
        let mut error = None;

        let base = params
            .iter()
            .find(|(k, _)| k == "relationship")
            .map(|(_, v)| v.trim().to_owned())
            .unwrap_or_default();

        dispatched.push(("relationship".to_owned(), base.clone()));

        if let Err(err) = relationship::scope_for("relationship", &base) {
            error = Some(err);
        } else {
            for (key, value) in &params {
                if relationship::IGNORED_PARAMS.contains(&key.as_str()) {
                    continue;
                }
                if value.chars().all(char::is_whitespace) {
                    continue;
                }

                let stripped = value.trim().to_owned();
                dispatched.push((key.clone(), stripped.clone()));

                if let Err(err) = relationship::scope_for(key, &stripped) {
                    error = Some(err);
                    break;
                }
            }
        }

        let result = match error {
            Some(err) => Err(err),
            None => relationship::results(&case.params),
        };

        check(&case, "RelationshipFilter", result, &dispatched);
    }
}

#[test]
fn announcement_and_invite_filters_match_ruby() {
    for case in cases("AnnouncementFilter") {
        let mut dispatched = Vec::new();
        let mut error = None;

        for (key, value) in &case.params {
            if announcement::IGNORED_PARAMS.contains(&key.as_str()) {
                continue;
            }
            if value.chars().all(char::is_whitespace) {
                continue;
            }

            dispatched.push((key.clone(), value.trim().to_owned()));

            if let Err(err) = announcement::scope_for(key) {
                error = Some(err);
                break;
            }
        }

        let result = match error {
            Some(err) => Err(err),
            None => announcement::results(&case.params),
        };

        check(&case, "AnnouncementFilter", result, &dispatched);
    }

    for case in cases("InviteFilter") {
        let mut dispatched = Vec::new();
        let mut error = None;

        for (key, value) in &case.params {
            if value.chars().all(char::is_whitespace) {
                continue;
            }

            dispatched.push((key.clone(), value.clone()));

            if let Err(err) = invite::scope_for(key) {
                error = Some(err);
                break;
            }
        }

        let result = match error {
            Some(err) => Err(err),
            None => invite::results(&case.params),
        };

        check(&case, "InviteFilter", result, &dispatched);
    }
}

#[test]
fn scope_names_map_one_to_one_onto_sql() {
    let corpus = data_rows("record_filter_branches.tsv");
    assert!(corpus.len() > 40, "corpus shrank to {}", corpus.len());

    let mut by_name: HashMap<(String, String), String> = HashMap::new();
    let mut by_sql: HashMap<(String, String), String> = HashMap::new();
    let mut compared = 0;

    for row in &corpus {
        let (filter, key, value, sql) = (&row[0], &row[1], &row[2], &row[3]);

        if sql.starts_with("<error") {
            continue;
        }

        let name = match filter.as_str() {
            "AccountFilter" => account::scope_for(key, value)
                .ok()
                .map(|s| format!("{s:?}")),
            "RelationshipFilter" => relationship::scope_for(key, value)
                .ok()
                .map(|s| format!("{s:?}")),
            "AnnouncementFilter" => announcement::scope_for(key).ok().map(|s| format!("{s:?}")),
            "InviteFilter" => invite::scope_for(key).ok().map(|s| format!("{s:?}")),
            other => panic!("unknown filter {other:?}"),
        };

        let Some(name) = name else {
            panic!("{filter} {key}={value:?} produced SQL upstream but an error here");
        };

        compared += 1;

        if let Some(previous) = by_name.insert((filter.clone(), name.clone()), sql.clone()) {
            assert_eq!(
                &previous, sql,
                "{filter}: {name} maps to two different SQL strings"
            );
        }

        if let Some(previous) = by_sql.insert((filter.clone(), sql.clone()), name.clone()) {
            assert_eq!(
                previous, name,
                "{filter}: one SQL string maps to two different scope names ({previous} and {name})"
            );
        }
    }

    assert!(compared > 30, "only {compared} branches compared");
}

#[test]
fn each_branch_is_anchored_to_its_own_sql() {
    const ANCHORS: &[(&str, &str, &str, &str, &str)] = &[
        (
            "AccountFilter",
            "origin",
            "local",
            "Local",
            "\"accounts\".\"domain\" IS NULL",
        ),
        (
            "AccountFilter",
            "origin",
            "remote",
            "Remote",
            "\"accounts\".\"domain\" IS NOT NULL",
        ),
        (
            "AccountFilter",
            "status",
            "active",
            "StatusActive",
            "\"accounts\".\"suspended_at\" IS NULL",
        ),
        (
            "AccountFilter",
            "status",
            "pending",
            "StatusPending",
            "\"users\".\"approved\" = FALSE",
        ),
        (
            "AccountFilter",
            "status",
            "suspended",
            "StatusSuspended",
            "\"accounts\".\"suspended_at\" IS NOT NULL",
        ),
        (
            "AccountFilter",
            "status",
            "disabled",
            "StatusDisabled",
            "\"users\".\"disabled\" = TRUE",
        ),
        (
            "AccountFilter",
            "status",
            "silenced",
            "StatusSilenced",
            "\"accounts\".\"silenced_at\" IS NOT NULL",
        ),
        (
            "AccountFilter",
            "status",
            "sensitized",
            "StatusSensitized",
            "\"accounts\".\"sensitized_at\" IS NOT NULL",
        ),
        (
            "AccountFilter",
            "order",
            "active",
            "OrderActive",
            "last_status_at",
        ),
        (
            "AccountFilter",
            "order",
            "recent",
            "OrderRecent",
            "ORDER BY \"accounts\".\"id\" DESC",
        ),
        (
            "RelationshipFilter",
            "status",
            "moved",
            "StatusMoved",
            "\"moved_to_account_id\" IS NOT NULL",
        ),
        (
            "RelationshipFilter",
            "status",
            "primary",
            "StatusPrimary",
            "\"moved_to_account_id\" IS NULL",
        ),
        (
            "RelationshipFilter",
            "location",
            "local",
            "Local",
            "\"accounts\".\"domain\" IS NULL",
        ),
        (
            "RelationshipFilter",
            "location",
            "remote",
            "Remote",
            "\"accounts\".\"domain\" IS NOT NULL",
        ),
        (
            "RelationshipFilter",
            "order",
            "recent",
            "OrderRecentFollow",
            "FROM \"follows\"",
        ),
        (
            "RelationshipFilter",
            "order",
            "active",
            "OrderActive",
            "\"account_stats\".\"last_status_at\" DESC",
        ),
        (
            "RelationshipFilter",
            "activity",
            "dormant",
            "ActivityDormant",
            "\"account_stats\".\"last_status_at\" IS NULL",
        ),
        (
            "AnnouncementFilter",
            "published",
            "1",
            "Published",
            "\"announcements\".\"published\" = TRUE",
        ),
        (
            "AnnouncementFilter",
            "unpublished",
            "1",
            "Unpublished",
            "\"announcements\".\"published\" = FALSE",
        ),
        (
            "InviteFilter",
            "available",
            "1",
            "Available",
            "\"invites\".\"expires_at\" IS NULL",
        ),
        (
            "InviteFilter",
            "expired",
            "1",
            "Expired",
            "\"invites\".\"expires_at\" IS NOT NULL",
        ),
    ];

    let corpus = data_rows("record_filter_branches.tsv");

    for (filter, key, value, expected_variant, marker) in ANCHORS {
        let row = corpus
            .iter()
            .find(|row| row[0] == *filter && row[1] == *key && row[2] == *value)
            .unwrap_or_else(|| panic!("no {filter} {key}={value} row in the corpus"));

        assert!(
            row[3].contains(marker),
            "{filter} {key}={value}: SQL does not contain {marker:?}\n{}",
            row[3]
        );

        let actual = match *filter {
            "AccountFilter" => format!("{:?}", account::scope_for(key, value).unwrap()),
            "RelationshipFilter" => format!("{:?}", relationship::scope_for(key, value).unwrap()),
            "AnnouncementFilter" => format!("{:?}", announcement::scope_for(key).unwrap()),
            "InviteFilter" => format!("{:?}", invite::scope_for(key).unwrap()),
            other => panic!("unknown filter {other:?}"),
        };

        assert_eq!(
            &actual, expected_variant,
            "{filter} {key}={value} maps to the wrong variant"
        );
    }
}

#[test]
fn relationship_defaults_match_ruby() {
    for row in data_rows("relationship_filter_defaults.tsv") {
        let params = relationship::with_defaults(&parse_ruby_hash(&row[0]));

        let get = |key: &str| {
            params
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
                .unwrap_or_default()
        };

        assert_eq!(get("relationship"), row[1], "relationship for {:?}", row[0]);
        assert_eq!(get("order"), row[2], "order for {:?}", row[0]);
    }
}

#[test]
fn usable_language_matches_ruby() {
    let header = rows("follow_recommendation_language.tsv");
    let available_line = &header[0];
    assert_eq!(available_line[0], "# available_locales");

    let available: Vec<&str> = available_line[1].split(',').collect();
    let default_locale = header[1][1].clone();

    let mut resolved = 0;

    for row in data_rows("follow_recommendation_language.tsv") {
        let input = if row[0] == "<absent>" {
            default_locale.clone()
        } else {
            row[0].clone()
        };

        let actual = follow_recommendation::usable_language(&input, &available);
        let expected = match row[1].as_str() {
            "<nil>" => None,
            other => Some(other.to_owned()),
        };

        assert_eq!(actual, expected, "usable_language({:?})", row[0]);

        if expected.is_some() {
            resolved += 1;
        }
    }

    assert!(resolved > 5, "only {resolved} locales resolved");
}

#[test]
fn the_suppressed_branch_matches_ruby() {
    for row in data_rows("follow_recommendation_branch.tsv") {
        let status = match row[0].as_str() {
            "absent" => None,
            other => Some(other),
        };

        let expected = match row[1].as_str() {
            "suppressed" => follow_recommendation::Branch::Suppressed,
            "recommended" => follow_recommendation::Branch::Recommended,
            other => panic!("unknown branch {other:?}"),
        };

        assert_eq!(
            follow_recommendation::branch(status),
            expected,
            "{:?}",
            row[0]
        );
    }
}
