use crate::support::corpus::boolean;
use mastodon::models::status::{self, ObjectType, QuotePolicy, Status, Verb, Visibility};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn all_rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
}

fn rows(name: &str) -> Vec<Vec<String>> {
    all_rows(name)
        .into_iter()
        .skip_while(|row| row[0].starts_with('#'))
        .skip(1)
        .collect()
}

fn visibility(name: &str) -> Visibility {
    Visibility::from_name(name).unwrap_or_else(|| panic!("unknown visibility {name:?}"))
}

#[test]
fn the_visibility_enum_matches_ruby() {
    let header = all_rows("status_visibilities.tsv");
    assert_eq!(header[0][0], "# selectable");
    assert_eq!(header[0][1], Visibility::selectable().join(","));
    assert_eq!(
        header[1][1].parse::<usize>().expect("a number"),
        status::MEDIA_ATTACHMENTS_LIMIT
    );
    assert_eq!(
        header[2][1].parse::<i64>().expect("a number"),
        status::REAL_TIME_WINDOW
    );

    let corpus = rows("status_visibilities.tsv");
    assert_eq!(corpus.len(), 5, "a visibility was added or removed");

    for row in &corpus {
        let subject = visibility(&row[0]);
        let expected: i32 = row[1].parse().expect("an integer");

        assert_eq!(subject.as_i32(), expected, "{} stores {expected}", row[0]);
        assert_eq!(Visibility::from_i32(expected), Some(subject));

        assert_eq!(
            subject.is_distributable(),
            boolean(&row[2]),
            "distributable? {}",
            row[0]
        );
        assert_eq!(subject.is_hidden(), boolean(&row[3]), "hidden? {}", row[0]);
        assert_eq!(boolean(&row[4]), boolean(&row[2]), "sign? {}", row[0]);
    }
}

#[test]
fn predicates_match_ruby() {
    let corpus = rows("status_predicates.tsv");
    assert_eq!(corpus.len(), 72, "the sweep is no longer exhaustive");

    for row in &corpus {
        let optional_bool = |cell: &str| match cell {
            "<nil>" => None,
            other => Some(boolean(other)),
        };

        let subject = Status {
            in_reply_to_id: (row[0] != "<nil>").then(|| row[0].parse().expect("an id")),
            reply_column: optional_bool(&row[1]),
            reblog_of_id: (row[2] != "<nil>").then(|| row[2].parse().expect("an id")),
            uri: (row[3] == "set").then(|| "https://remote.example/s/1".to_owned()),
            local_column: optional_bool(&row[4]),
            ..Status::default()
        };

        let context = format!(
            "in_reply_to={} reply={} reblog_of={} uri={} local={}",
            row[0], row[1], row[2], row[3], row[4]
        );

        assert_eq!(subject.is_reply(), boolean(&row[5]), "reply? {context}");
        assert_eq!(subject.is_local(), boolean(&row[6]), "local? {context}");
        assert_eq!(subject.is_reblog(), boolean(&row[7]), "reblog? {context}");
        assert_eq!(
            subject.object_type().name(),
            row[8],
            "object_type {context}"
        );
        assert_eq!(subject.verb().name(), row[9], "verb {context}");
    }
}

#[test]
fn set_visibility_matches_ruby() {
    let corpus = rows("status_set_visibility.tsv");
    assert_eq!(corpus.len(), 18, "the sweep is no longer exhaustive");

    let mut inherited = 0;

    for row in &corpus {
        let explicit = (row[0] != "<nil>").then(|| visibility(&row[0]));
        let reblog_visibility = (row[1] != "<none>").then(|| visibility(&row[1]));

        let mut subject = Status {
            visibility: explicit,
            reblog_of_id: reblog_visibility.map(|_| 9),
            ..Status::default()
        };

        subject.set_visibility(reblog_visibility, boolean(&row[2]));

        assert_eq!(
            subject.visibility.map(Visibility::name).unwrap_or(""),
            row[3],
            "set_visibility explicit={} reblog={} locked={}",
            row[0],
            row[1],
            row[2]
        );

        if explicit.is_none() {
            if let Some(from_reblog) = reblog_visibility {
                let default = if boolean(&row[2]) {
                    Visibility::Private
                } else {
                    Visibility::Public
                };

                if subject.visibility == Some(from_reblog) && from_reblog != default {
                    inherited += 1;
                }
            }
        }
    }

    assert!(
        inherited >= 4,
        "only {inherited} rows show inheritance changing the answer"
    );
}

#[test]
fn quote_policy_matches_ruby() {
    let corpus = rows("status_quote_policy.tsv");
    assert!(corpus.len() > 3000, "corpus shrank to {}", corpus.len());

    let mut seen = std::collections::BTreeSet::new();

    for row in &corpus {
        let automatic: i64 = row[0].parse().expect("a bitmap");
        let manual: i64 = row[1].parse().expect("a bitmap");
        let bitmap = (automatic << 16) | manual;

        let (other_account_id, other_follows, author_follows) = match row[3].as_str() {
            "self" => (Some(1), false, false),
            "nil" => (None, false, false),
            _ => (Some(2), boolean(&row[4]), boolean(&row[5])),
        };

        let is_reblog = matches!(row[3].as_str(), "true");

        let subject = Status {
            account_id: Some(1),
            visibility: Some(visibility(&row[2])),
            reblog_of_id: is_reblog.then_some(9),
            quote_approval_policy: bitmap,
            ..Status::default()
        };

        let actual =
            subject.quote_policy_for_account(other_account_id, other_follows, author_follows);

        assert_eq!(
            actual.name(),
            row[6],
            "automatic={automatic} manual={manual} visibility={} reblog={} follows={}/{}",
            row[2],
            row[3],
            row[4],
            row[5]
        );

        seen.insert(actual.name());
    }

    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        ["automatic", "denied", "manual", "unknown"],
        "not every quote outcome is represented"
    );
}

#[test]
fn limited_visibility_can_still_be_quoted() {
    const PUBLIC_AUTOMATIC: i64 = 2 << 16;

    let limited = Status {
        account_id: Some(1),
        visibility: Some(Visibility::Limited),
        quote_approval_policy: PUBLIC_AUTOMATIC,
        ..Status::default()
    };
    let direct = Status {
        visibility: Some(Visibility::Direct),
        ..limited.clone()
    };

    assert_eq!(
        limited.quote_policy_for_account(Some(2), false, false),
        QuotePolicy::Automatic
    );
    assert_eq!(
        direct.quote_policy_for_account(Some(2), false, false),
        QuotePolicy::Denied
    );

    assert!(Visibility::Limited.is_hidden() && Visibility::Direct.is_hidden());
}

#[test]
fn object_type_and_verb_vary_independently() {
    let reply_only = Status {
        in_reply_to_id: Some(1),
        ..Status::default()
    };
    let reblog_only = Status {
        reblog_of_id: Some(1),
        ..Status::default()
    };

    assert_eq!(reply_only.object_type(), ObjectType::Comment);
    assert_eq!(reply_only.verb(), Verb::Post);
    assert_eq!(reblog_only.object_type(), ObjectType::Note);
    assert_eq!(reblog_only.verb(), Verb::Share);
}
