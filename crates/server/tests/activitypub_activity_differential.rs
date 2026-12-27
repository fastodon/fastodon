use mastodon::app::lib::activitypub_activity as ap;
use serde_json::Value;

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

fn json(cell: &str) -> Value {
    serde_json::from_str(cell).unwrap_or_else(|error| panic!("{cell:?}: {error}"))
}

#[test]
fn the_dispatch_table_matches_ruby() {
    let header = all_rows("ap_activity_dispatch.tsv");
    assert_eq!(header[0][1], ap::SUPPORTED_TYPES.join(","));
    assert_eq!(header[1][1], ap::CONVERTED_TYPES.join(","));
    assert_eq!(
        header[2][1].parse::<usize>().expect("a size"),
        ap::MAX_JSON_SIZE
    );

    let corpus = rows("ap_activity_dispatch.tsv");
    assert!(corpus.len() > 20, "corpus shrank to {}", corpus.len());

    let mut dispatched = 0;

    for row in &corpus {
        let value = if let Some(list) = row[0]
            .strip_prefix("<array:")
            .and_then(|r| r.strip_suffix('>'))
        {
            serde_json::json!({ "type": list.split(',').collect::<Vec<_>>() })
        } else if row[0] == "<nil>" {
            serde_json::json!({ "type": null })
        } else {
            serde_json::json!({ "type": row[0] })
        };

        let actual = ap::klass_for(&value)
            .map(ap::ActivityType::name)
            .unwrap_or("<nil>");

        assert_eq!(actual, row[1], "klass_for({:?})", row[0]);

        if row[1] != "<nil>" {
            dispatched += 1;
        }
    }

    assert_eq!(dispatched, 16, "every declared activity type must dispatch");
}

#[test]
fn object_type_predicates_match_ruby() {
    let corpus = rows("ap_activity_object_type.tsv");
    assert!(corpus.len() > 15, "corpus shrank to {}", corpus.len());

    let mut crashes = 0;

    for row in &corpus {
        let object = json(&row[0]);

        if row[1].contains("Error") {
            crashes += 1;
            assert_eq!(
                object,
                Value::Null,
                "only a nil object should crash upstream"
            );
            assert!(!ap::supported_object_type(&object));
            assert!(!ap::converted_object_type(&object));
            assert!(ap::unsupported_object_type(&object));
            continue;
        }

        assert_eq!(
            ap::supported_object_type(&object).to_string(),
            row[1],
            "supported_object_type?({:?})",
            row[0]
        );
        assert_eq!(
            ap::converted_object_type(&object).to_string(),
            row[2],
            "converted_object_type?({:?})",
            row[0]
        );
        assert_eq!(
            ap::unsupported_object_type(&object).to_string(),
            row[3],
            "unsupported_object_type?({:?})",
            row[0]
        );
    }

    assert_eq!(crashes, 1, "the nil-object row vanished from the corpus");
}

#[test]
fn bearcap_matches_ruby_where_upstream_survives() {
    let corpus = rows("ap_activity_bearcap.tsv");
    assert!(corpus.len() > 10, "corpus shrank to {}", corpus.len());

    let mut crashes = 0;

    for row in &corpus {
        let input = (row[0] != "<nil>").then(|| row[0].as_str());

        if row[1].contains("Error") {
            crashes += 1;
            assert_eq!(
                ap::uri_from_bearcap(input),
                None,
                "the fix should yield None for {:?}",
                row[0]
            );
            continue;
        }

        let expected = match json(&row[1]) {
            Value::Null => None,
            Value::String(text) => Some(text),
            other => panic!("unexpected fixture value {other}"),
        };

        assert_eq!(
            ap::uri_from_bearcap(input),
            expected,
            "uri_from_bearcap({:?})",
            row[0]
        );
    }

    assert!(crashes >= 2, "the crashing bearcap rows vanished");
}

#[test]
fn object_uri_matches_ruby_where_upstream_survives() {
    let corpus = rows("ap_activity_object_uri.tsv");
    assert!(corpus.len() > 15, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let object = json(&row[0]);

        if row[1].contains("Error") {
            assert_eq!(ap::object_uri(&object), None, "{:?}", row[0]);
            continue;
        }

        let expected = match json(&row[1]) {
            Value::Null => None,
            Value::String(text) => Some(text),
            other => panic!("unexpected fixture value {other}"),
        };

        assert_eq!(
            ap::object_uri(&object),
            expected,
            "object_uri({:?})",
            row[0]
        );
    }
}

#[test]
fn neither_rescue_list_catches_a_no_method_error() {
    let corpus = rows("ap_activity_rescues.tsv");
    assert_eq!(corpus.len(), 2, "both rescue lists must be recorded");

    for row in &corpus {
        let rescued: Vec<&str> = row[1].split('|').collect();

        assert!(
            !rescued.contains(&"NoMethodError") && !rescued.contains(&"StandardError"),
            "{} now rescues the crash ({}); revisit CLAUDE.md D20/D21",
            row[0],
            row[1]
        );
    }

    assert!(corpus.iter().all(|row| !row[1].is_empty()));
}

#[test]
fn a_create_with_no_object_is_rejected_rather_than_crashing() {
    let activity = serde_json::json!({ "type": "Create", "actor": "https://example.com/u/1" });

    assert_eq!(ap::klass_for(&activity), Some(ap::ActivityType::Create));

    let object = activity.get("object").cloned().unwrap_or(Value::Null);
    assert!(
        ap::unsupported_object_type(&object),
        "a missing object must be unsupported, which makes the caller reject the payload"
    );
}

#[test]
fn the_dereferencer_plan_matches_ruby_where_upstream_survives() {
    use mastodon::app::lib::activitypub::dereferencer::{Dereferencer, Plan};

    let corpus = rows("ap_activity_dereferencer.tsv");
    assert!(corpus.len() > 15, "corpus shrank to {}", corpus.len());

    let mut crashes = 0;
    let mut refusals = 0;
    let mut fetches = 0;
    let mut bearer = 0;

    for row in &corpus {
        let uri = row[0].as_str();
        let origin = (row[1] != "<nil>").then(|| row[1].as_str());
        let plan = Dereferencer::new(uri, origin).plan();

        if row[2].contains("Error") {
            crashes += 1;
            assert_eq!(
                plan,
                Plan::Refuse,
                "CLAUDE.md D62: {uri:?} must refuse rather than crash"
            );
            continue;
        }

        if row[2] == "<refused>" {
            refusals += 1;
            assert_eq!(plan, Plan::Refuse, "{uri:?} with origin {origin:?}");
            assert_eq!(row[3], "true", "{uri:?} was refused by something else");
            continue;
        }

        let requested = json(&row[2]);
        let url = requested[0].as_str().expect("a url").to_owned();
        let authorization = requested[1]
            .get("Authorization")
            .and_then(Value::as_str)
            .map(str::to_owned);

        if authorization.is_some() {
            bearer += 1;
        }
        fetches += 1;

        assert_eq!(
            plan,
            Plan::Fetch { url, authorization },
            "dereferencer plan for {uri:?}"
        );
        assert_eq!(row[3], "false");
    }

    assert!(crashes >= 4, "only {crashes} CLAUDE.md D62 rows");
    assert!(
        refusals >= 6,
        "only {refusals} refusals — the gate is untested"
    );
    assert!(fetches >= 4, "only {fetches} fetches");
    assert!(bearer >= 3, "only {bearer} bearcap rows carried a token");
}

#[test]
fn the_rejection_log_line_matches_rails() {
    use mastodon::app::lib::activitypub::activity::{Activity, ActivityOptions, RelayedActor};
    use mastodon::models::account::AccountRow;

    let corpus = rows("ap_activity_reject_payload.tsv");
    assert_eq!(corpus.len(), 3);

    let mut relayed = 0;

    for row in &corpus {
        let relay = (row[1] != "<nil>").then(|| RelayedActor {
            id: 77,
            uri: row[1].clone(),
            inbox_url: String::new(),
        });
        if relay.is_some() {
            relayed += 1;
        }

        let activity = Activity::new(
            json(&row[0]),
            AccountRow {
                id: 4242,
                uri: "https://remote.example/users/alice".into(),
                ..AccountRow::blank()
            },
            ActivityOptions {
                relayed_through_actor: relay,
                ..ActivityOptions::default()
            },
        );

        assert_eq!(activity.rejection_message(), row[2], "{:?}", row[0]);
        assert!(activity.reject_payload().is_none());
        assert_eq!(row[3], "null");
    }

    assert_eq!(relayed, 1, "the relayed row is what pins the missing space");
}
