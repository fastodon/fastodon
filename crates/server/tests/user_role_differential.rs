use crate::support::corpus::{boolean_tf, optional_text};
use mastodon::models::user_role::{flags, Privilege, UnknownPrivilege, UserRole, EVERYONE_ROLE_ID};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn integer(cell: &str) -> Option<i64> {
    cell.strip_prefix('I')
        .map(|n| n.parse().expect("integer cell"))
}

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_commented(&format!("{FIXTURES}{name}"))
}

fn role(id: Option<i64>, permissions: i64) -> UserRole {
    UserRole {
        id,
        permissions,
        ..UserRole::default()
    }
}

#[test]
fn computed_permissions_and_privilege_checks_match_ruby() {
    let rows = rows("user_role_permissions.tsv");
    assert!(
        rows.len() > 1500,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();

    for row in &rows {
        let everyone = integer(&row[0]).expect("everyone permissions");
        let id = integer(&row[1]);
        let permissions = integer(&row[2]).expect("permissions");
        let subject = role(id, permissions);

        let computed = subject.computed_permissions(everyone);
        let expected_computed = integer(&row[3]).expect("computed");
        if computed != expected_computed {
            divergences.push(format!(
                "everyone={everyone} id={id:?} permissions={permissions}: computed \
                 {computed} but Ruby says {expected_computed}"
            ));
        }

        if subject.administrator() != boolean_tf(&row[4]) {
            divergences.push(format!(
                "everyone={everyone} id={id:?} permissions={permissions}: administrator? \
                 {} but Ruby says {}",
                subject.administrator(),
                row[4]
            ));
        }

        let keys = subject.permissions_as_keys().join(",");
        let expected_keys = optional_text(&row[5]).unwrap_or_default();
        if keys != expected_keys {
            divergences.push(format!(
                "everyone={everyone} id={id:?} permissions={permissions}: keys {keys:?} \
                 but Ruby says {expected_keys:?}"
            ));
        }

        for (index, privilege) in Privilege::ALL.into_iter().enumerate() {
            let actual = subject.can(&[privilege], everyone);
            let expected = boolean_tf(&row[6 + index]);

            if actual != expected {
                divergences.push(format!(
                    "everyone={everyone} id={id:?} permissions={permissions}: \
                     can?({}) {actual} but Ruby says {expected}",
                    privilege.name()
                ));
            }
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

#[test]
fn the_hierarchy_matches_ruby() {
    let rows = rows("user_role_hierarchy.tsv");
    assert!(
        rows.len() > 600,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();

    for row in &rows {
        let everyone = integer(&row[0]).expect("everyone permissions");
        let position = integer(&row[1]).expect("position") as i32;
        let highlighted = boolean_tf(&row[2]);
        let permissions = integer(&row[3]).expect("permissions");

        let subject = UserRole {
            id: Some(1),
            position,
            highlighted,
            permissions,
            ..UserRole::default()
        };

        let other = integer(&row[4]).map(|other_position| UserRole {
            id: Some(2),
            position: other_position as i32,
            ..UserRole::default()
        });

        let overrides = subject.overrides(other.as_ref());
        if overrides != boolean_tf(&row[5]) {
            divergences.push(format!(
                "position={position} other={:?}: overrides? {overrides} but Ruby says {}",
                row[4], row[5]
            ));
        }

        let bypass = subject.bypass_block(other.as_ref(), everyone);
        if bypass != boolean_tf(&row[6]) {
            divergences.push(format!(
                "position={position} highlighted={highlighted} permissions={permissions} \
                 other={:?}: bypass_block? {bypass} but Ruby says {}",
                row[4], row[6]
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

#[test]
fn the_keys_setter_matches_ruby() {
    let rows = rows("user_role_keys.tsv");
    assert!(
        rows.len() > 15,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();

    for row in &rows {
        let input: Vec<String> = match row[0].as_str() {
            "EMPTY" => Vec::new(),
            encoded => encoded
                .split(',')
                .map(|item| {
                    if item == "NIL" {
                        String::new()
                    } else {
                        optional_text(item).unwrap_or_default()
                    }
                })
                .collect(),
        };

        let mut subject = role(Some(1), flags::NONE);
        subject.set_permissions_as_keys(&input);

        let expected = integer(&row[1]).expect("permissions");
        if subject.permissions != expected {
            divergences.push(format!(
                "{input:?}: permissions {} but Ruby says {expected}",
                subject.permissions
            ));
        }

        let round_trip = subject.permissions_as_keys().join(",");
        let expected_keys = optional_text(&row[2]).unwrap_or_default();
        if round_trip != expected_keys {
            divergences.push(format!(
                "{input:?}: round trip {round_trip:?} but Ruby says {expected_keys:?}"
            ));
        }
    }

    assert!(
        divergences.is_empty(),
        "{} divergences:\n{}",
        divergences.len(),
        divergences.join("\n")
    );
}

#[test]
fn can_with_multiple_privileges_matches_ruby_including_the_short_circuit() {
    let rows = rows("user_role_can.tsv");
    assert!(
        rows.len() > 30,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();
    let mut errors_seen = 0;

    for row in &rows {
        let permissions = integer(&row[0]).expect("permissions");
        let names: Vec<&str> = if row[1].is_empty() {
            Vec::new()
        } else {
            row[1].split(',').collect()
        };

        let subject = role(Some(1), permissions);
        let actual = subject.can_by_name(&names, flags::NONE);

        let expected: Result<bool, UnknownPrivilege> = match row[2].as_str() {
            "E_ARG" => {
                errors_seen += 1;
                Err(UnknownPrivilege(String::new()))
            }
            other => Ok(boolean_tf(other)),
        };

        let agrees = match (&actual, &expected) {
            (Ok(a), Ok(b)) => a == b,
            (Err(_), Err(_)) => true,
            _ => false,
        };

        if !agrees {
            divergences.push(format!(
                "permissions={permissions} can?({names:?}) => {actual:?} but Ruby says {}",
                row[2]
            ));
        }
    }

    assert!(
        errors_seen > 3,
        "the corpus no longer exercises unknown privileges ({errors_seen} found)"
    );
    assert!(
        divergences.is_empty(),
        "{} divergences:\n{}",
        divergences.len(),
        divergences.join("\n")
    );
}

#[test]
fn the_flag_order_matches_the_fixture_header() {
    let body = std::fs::read_to_string(format!("{FIXTURES}user_role_permissions.tsv"))
        .expect("fixture is readable");

    let header = body
        .lines()
        .find(|line| line.starts_with("# flags: "))
        .expect("the fixture records the flag order it was generated with");

    let ruby: Vec<&str> = header.trim_start_matches("# flags: ").split(',').collect();
    let ours: Vec<&str> = Privilege::ALL.into_iter().map(Privilege::name).collect();

    assert_eq!(ruby, ours, "FLAGS order differs from the port's bit order");
}

#[test]
fn the_everyone_role_id_is_recognised() {
    assert!(role(Some(EVERYONE_ROLE_ID), flags::NONE).is_everyone());
    assert!(!role(Some(1), flags::NONE).is_everyone());
    assert!(role(None, flags::NONE).is_nobody());
}
