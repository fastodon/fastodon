use crate::support::corpus::boolean;
use mastodon::models::account::{self, Account, SuspensionOrigin};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

fn optional(cell: &str) -> Option<&str> {
    match cell {
        "<nil>" => None,
        other => Some(other),
    }
}

#[test]
fn the_constants_match_ruby() {
    let corpus = rows("account_constants.tsv");
    let get = |key: &str| -> String {
        corpus
            .iter()
            .find(|row| row[0] == key)
            .unwrap_or_else(|| panic!("no {key} row"))[1]
            .clone()
    };

    assert_eq!(
        get("instance_actor_id"),
        account::INSTANCE_ACTOR_ID.to_string()
    );
    assert_eq!(
        get("username_length_limit"),
        account::USERNAME_LENGTH_LIMIT.to_string()
    );
    assert_eq!(
        get("display_name_length_limit"),
        account::DISPLAY_NAME_LENGTH_LIMIT.to_string()
    );
    assert_eq!(
        get("note_length_limit"),
        account::NOTE_LENGTH_LIMIT.to_string()
    );
    assert_eq!(
        get("username_length_hard_limit"),
        account::USERNAME_LENGTH_HARD_LIMIT.to_string()
    );
    assert_eq!(
        get("note_length_hard_limit"),
        account::NOTE_LENGTH_HARD_LIMIT.to_string()
    );
    assert_eq!(
        get("default_fields_size"),
        account::DEFAULT_FIELDS_SIZE.to_string()
    );
    assert_eq!(
        get("automated_actor_types"),
        account::AUTOMATED_ACTOR_TYPES.join(",")
    );
    assert_eq!(get("stale_threshold"), account::STALE_THRESHOLD.to_string());
    assert_eq!(
        get("background_refresh_interval"),
        account::BACKGROUND_REFRESH_INTERVAL.to_string()
    );
    assert_eq!(
        get("also_known_as_hard_limit"),
        account::ALSO_KNOWN_AS_HARD_LIMIT.to_string()
    );

    for (name, origin) in [
        ("suspension_origin_local", SuspensionOrigin::Local),
        ("suspension_origin_remote", SuspensionOrigin::Remote),
    ] {
        let expected: i32 = get(name).parse().expect("an integer");
        assert_eq!(origin.as_i32(), expected, "{name}");
        assert_eq!(SuspensionOrigin::from_i32(expected), Some(origin));
    }
}

#[test]
fn identity_predicates_match_ruby() {
    let corpus = rows("account_identity.tsv");
    assert!(corpus.len() > 11, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let subject = Account {
            id: Some(row[0].parse().expect("an id")),
            username: row[1].clone(),
            domain: optional(&row[2]).map(str::to_owned),
            actor_type: optional(&row[3]).map(str::to_owned),
            ..Account::default()
        };

        let context = format!("{:?}/{:?}/{:?}", row[1], row[2], row[3]);

        assert_eq!(subject.is_local(), boolean(&row[4]), "local? {context}");
        assert_eq!(subject.is_remote(), boolean(&row[5]), "remote? {context}");
        assert_eq!(subject.is_bot(), boolean(&row[6]), "bot? {context}");
        assert_eq!(
            subject.is_instance_actor(),
            boolean(&row[7]),
            "instance_actor? {context}"
        );
        assert_eq!(
            subject.is_actor_type_application(),
            boolean(&row[8]),
            "actor_type_application? {context}"
        );
        assert_eq!(subject.is_group(), boolean(&row[9]), "group? {context}");
        assert_eq!(subject.acct(), row[10], "acct {context}");
    }
}

#[test]
fn bot_assignment_matches_ruby() {
    let corpus = rows("account_bot.tsv");
    assert!(corpus.len() > 15, "corpus shrank to {}", corpus.len());

    let mut services = 0;

    for row in &corpus {
        let input = match row[0].as_str() {
            "<nil>" => None,
            "<true>" => Some("true"),
            "<false>" => Some("false"),
            other => Some(other),
        };

        let mut subject = Account::new("x");
        subject.set_bot(input);

        assert_eq!(
            subject.actor_type.as_deref().unwrap_or(""),
            row[1],
            "bot = {:?}",
            row[0]
        );
        assert_eq!(
            subject.is_bot(),
            boolean(&row[2]),
            "bot? after {:?}",
            row[0]
        );

        if row[1] == "Service" {
            services += 1;
        }
    }

    assert!(services > 5 && services < corpus.len());
}

#[test]
fn moderation_state_matches_ruby() {
    let corpus = rows("account_moderation.tsv");
    assert_eq!(corpus.len(), 64, "the sweep is no longer exhaustive");

    for row in &corpus {
        let subject = Account {
            id: Some(row[0].parse().expect("an id")),
            username: "x".into(),
            suspended_at: (row[1] == "set").then_some(1),
            suspension_origin: Some(match row[2].as_str() {
                "local" => SuspensionOrigin::Local,
                "remote" => SuspensionOrigin::Remote,
                other => panic!("unknown origin {other:?}"),
            }),
            has_deletion_request: boolean(&row[3]),
            silenced_at: (row[4] == "set").then_some(1),
            sensitized_at: (row[5] == "set").then_some(1),
            ..Account::default()
        };

        let context = format!(
            "id={} suspended={} origin={} deletion={} ",
            row[0], row[1], row[2], row[3]
        );

        assert_eq!(
            subject.is_suspended(),
            boolean(&row[6]),
            "suspended? {context}"
        );
        assert_eq!(
            subject.is_suspended_locally(),
            boolean(&row[7]),
            "suspended_locally? {context}"
        );
        assert_eq!(
            subject.is_suspended_permanently(),
            boolean(&row[8]),
            "suspended_permanently? {context}"
        );
        assert_eq!(
            subject.is_suspended_temporarily(),
            boolean(&row[9]),
            "suspended_temporarily? {context}"
        );
        assert_eq!(
            subject.is_silenced(),
            boolean(&row[10]),
            "silenced? {context}"
        );
        assert_eq!(
            subject.is_sensitized(),
            boolean(&row[11]),
            "sensitized? {context}"
        );
        assert_eq!(
            subject.suspension_origin_local(),
            boolean(&row[12]),
            "suspension_origin_local? {context}"
        );
    }
}

#[test]
fn the_instance_actor_is_never_suspended_anywhere_in_the_corpus() {
    let corpus = rows("account_moderation.tsv");

    let instance_rows: Vec<_> = corpus
        .iter()
        .filter(|row| row[0] == account::INSTANCE_ACTOR_ID.to_string())
        .collect();

    assert_eq!(
        instance_rows.len(),
        32,
        "half the sweep is the instance actor"
    );

    for row in instance_rows {
        assert!(!boolean(&row[6]), "suspended? must be false");
        assert!(!boolean(&row[9]), "suspended_temporarily? must be false");
    }

    let suspended = corpus
        .iter()
        .filter(|row| row[0] == "1" && boolean(&row[6]))
        .count();
    assert!(suspended > 0, "no ordinary account was suspended");
}

#[test]
fn staleness_matches_ruby() {
    let now = 1_000_000_000i64;
    let offset = |label: &str| -> Option<i64> {
        Some(match label {
            "<nil>" => return None,
            "0" => now,
            "-1h" => now - 3600,
            "-threshold" => now - account::STALE_THRESHOLD,
            "-threshold-1s" => now - account::STALE_THRESHOLD - 1,
            "-1w" => now - 604_800,
            other => panic!("unknown offset {other:?}"),
        })
    };

    for row in rows("account_stale.tsv") {
        let subject = Account {
            username: "x".into(),
            last_webfingered_at: offset(&row[0]),
            ..Account::default()
        };

        assert_eq!(
            subject.is_possibly_stale(now),
            boolean(&row[1]),
            "possibly_stale? at {:?}",
            row[0]
        );
    }
}

#[test]
fn username_validation_matches_ruby() {
    let corpus = rows("account_username.tsv");
    assert!(corpus.len() > 50, "corpus shrank to {}", corpus.len());

    let mut valid = 0;

    for row in &corpus {
        let username = match row[0].strip_prefix("a*") {
            Some(count) => "a".repeat(count.parse().expect("a length")),
            None => row[0].clone(),
        };

        let subject = Account {
            id: Some(1),
            username,
            domain: (row[1] == "remote").then(|| "remote.example".to_owned()),
            actor_type: Some(row[2].clone()),
            ..Account::default()
        };

        let expected = boolean(&row[3]);

        assert_eq!(
            account::is_username_valid(&subject),
            expected,
            "username {:?} ({} {})",
            row[0],
            row[1],
            row[2]
        );

        if expected {
            valid += 1;
        }
    }

    assert!(valid > 15, "only {valid} usernames were valid");
    assert!(valid < corpus.len(), "every username was valid");
}

#[test]
fn a_local_application_actor_takes_the_remote_rules() {
    let corpus = rows("account_username.tsv");

    let differing = corpus
        .iter()
        .filter(|row| row[0] == "a.b")
        .collect::<Vec<_>>();

    assert_eq!(differing.len(), 3, "one row per locality/actor_type");

    for row in differing {
        let expected = match (row[1].as_str(), row[2].as_str()) {
            ("local", "Person") => false,
            ("local", "Application") => true,
            ("remote", _) => true,
            other => panic!("unexpected combination {other:?}"),
        };

        assert_eq!(boolean(&row[3]), expected, "a.b as {} {}", row[1], row[2]);
    }
}

#[test]
fn searchable_helpers_match_ruby() {
    for row in rows("account_searchable.tsv") {
        let note = match row[0].as_str() {
            "<empty>" => "",
            other => other,
        };
        let local = row[1] == "local";
        let discoverable = boolean(&row[2]);
        let actor_type = optional(&row[3]).map(str::to_owned);
        let verified_field = boolean(&row[4]);
        let expected_text = optional(&row[5]).map(str::to_owned);
        let expected_props = &row[6];

        let subject = Account {
            username: "x".into(),
            domain: (!local).then(|| "remote.example".into()),
            actor_type,
            discoverable,
            note: note.into(),
            ..Account::default()
        };

        assert_eq!(
            subject.searchable_text(),
            expected_text,
            "searchable_text for {note:?} local={local} discoverable={discoverable}"
        );
        assert_eq!(
            subject.searchable_properties(verified_field).join(","),
            *expected_props,
            "searchable_properties for {:?}",
            row
        );
    }
}
