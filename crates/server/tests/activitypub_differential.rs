use crate::support::corpus::unescape;
use mastodon::app::lib::activitypub as ap;
use serde_json::Value;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape)
        .into_iter()
        .skip(1)
        .collect()
}

#[test]
fn camel_lower_matches_ruby() {
    let corpus = rows("activitypub_camel_lower.tsv");
    assert!(corpus.len() > 150, "corpus shrank to {}", corpus.len());

    let mut changed = 0;
    let mut acronym_cases = 0;

    for row in &corpus {
        let (input, expected) = (&row[0], &row[1]);

        assert_eq!(
            &ap::camel_lower_str(input),
            expected,
            "camel_lower({input:?})"
        );

        if input != expected {
            changed += 1;
        }
        if expected.chars().filter(|c| c.is_uppercase()).count() >= 2
            && expected.contains(char::is_uppercase)
        {
            acronym_cases += 1;
        }
    }

    assert!(changed > 80, "only {changed} inputs were transformed");
    assert!(acronym_cases > 20, "only {acronym_cases} acronym cases");
}

#[test]
fn humanize_and_titleize_match_rails() {
    use mastodon::vendor::active_model_i18n::{humanize, titleize};

    let corpus = rows("inflector_titleize.tsv");
    assert!(corpus.len() > 200, "corpus shrank to {}", corpus.len());
    for row in &corpus {
        let (input, expected_humanize, expected_titleize) = (&row[0], &row[1], &row[2]);
        assert_eq!(&humanize(input), expected_humanize, "humanize({input:?})");
        assert_eq!(&titleize(input), expected_titleize, "titleize({input:?})");
    }
}

#[test]
fn the_inflector_halves_match_rails() {
    let corpus = rows("activitypub_inflector.tsv");
    assert!(corpus.len() > 150, "corpus shrank to {}", corpus.len());

    let mut uppercase_inputs = 0;

    for row in &corpus {
        let (input, expected_underscore, expected_camelize) = (&row[0], &row[1], &row[2]);

        assert_eq!(
            &ap::underscore(input),
            expected_underscore,
            "underscore({input:?})"
        );
        assert_eq!(
            &ap::camelize_lower(expected_underscore),
            expected_camelize,
            "camelize_lower({expected_underscore:?})"
        );

        if input.chars().any(char::is_uppercase) {
            uppercase_inputs += 1;
        }
    }

    assert!(
        uppercase_inputs > 20,
        "only {uppercase_inputs} inputs had uppercase; camelize's branches stay unreachable"
    );
}

#[test]
fn camelize_lower_matches_rails_on_raw_input() {
    let corpus = rows("activitypub_camelize_direct.tsv");
    assert!(corpus.len() > 150, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        assert_eq!(
            &ap::camelize_lower(&row[0]),
            &row[1],
            "camelize_lower({:?})",
            row[0]
        );
    }
}

#[test]
fn the_acronym_table_matches_rails() {
    let corpus = rows("activitypub_acronyms.tsv");
    assert_eq!(corpus.len(), 18, "the acronym set changed");

    for row in &corpus {
        let (key, value) = (&row[0], &row[1]);

        assert_eq!(
            ap::camel_lower_str(&format!("thing_{key}")),
            format!("thing{value}"),
            "acronym {key} in a later position"
        );
    }
}

#[test]
fn camel_lower_over_structures_matches_ruby() {
    let corpus = rows("activitypub_camel_lower_structures.tsv");
    assert!(corpus.len() > 12, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        if row[0].starts_with("SYMBOLS:") {
            continue;
        }

        let input: Value =
            serde_json::from_str(&row[0]).unwrap_or_else(|error| panic!("{:?}: {error}", row[0]));

        assert_eq!(
            serde_json::to_string(&ap::camel_lower(&input)).expect("JSON"),
            row[1],
            "camel_lower({:?})",
            row[0]
        );
    }
}

#[test]
fn values_are_never_renamed() {
    let corpus = rows("activitypub_camel_lower_structures.tsv");

    let row = corpus
        .iter()
        .find(|row| row[0].contains("\"in_reply_to\":\"a_value\""))
        .expect("the key-vs-value case is in the corpus");

    assert!(
        row[1].contains("\"a_value\""),
        "the value was transformed: {}",
        row[1]
    );
    assert!(
        row[1].contains("\"inReplyTo\""),
        "the key was not: {}",
        row[1]
    );
}

#[test]
fn the_context_map_matches_ruby() {
    let corpus = rows("activitypub_context_map.tsv");

    let named: Vec<_> = corpus.iter().filter(|row| row[0] == "named").collect();
    assert_eq!(named.len(), ap::NAMED_CONTEXTS.len(), "named context count");

    for row in &named {
        let found = ap::NAMED_CONTEXTS
            .iter()
            .find(|(name, _)| *name == row[1])
            .unwrap_or_else(|| panic!("no named context {}", row[1]));

        assert_eq!(found.1, row[2], "named context {}", row[1]);
    }

    let extensions: Vec<_> = corpus.iter().filter(|row| row[0] == "extension").collect();
    assert_eq!(extensions.len(), 27, "the extension count changed");

    for row in &extensions {
        let actual = ap::extension(&row[1]).unwrap_or_else(|| panic!("no extension {}", row[1]));

        assert_eq!(
            serde_json::to_string(actual).expect("JSON"),
            row[2],
            "extension {}",
            row[1]
        );
    }
}

#[test]
fn serialized_context_matches_ruby() {
    let corpus = rows("activitypub_context.tsv");
    assert!(corpus.len() > 12, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let actual = if row[0] == "<full_context>" {
            ap::full_context()
        } else {
            let named: Vec<&str> = if row[0].is_empty() {
                Vec::new()
            } else {
                row[0].split('|').collect()
            };
            let extension_names: Vec<&str> = if row[1].is_empty() {
                Vec::new()
            } else {
                row[1].split('|').collect()
            };

            ap::serialized_context(&named, &extension_names)
        };

        assert_eq!(
            serde_json::to_string(&actual).expect("JSON"),
            row[2],
            "serialized_context({:?}, {:?})",
            row[0],
            row[1]
        );
    }
}

#[test]
fn a_single_context_is_a_bare_string() {
    let context = ap::serialized_context(&["activitystreams"], &[]);

    assert!(context.is_string(), "expected a string, got {context}");
    assert_eq!(
        context,
        Value::String("https://www.w3.org/ns/activitystreams".into())
    );

    assert!(ap::serialized_context(&["activitystreams", "security"], &[]).is_array());
}

#[test]
fn overlapping_extension_keys_agree_on_their_values() {
    let corpus = rows("activitypub_context_map.tsv");
    let mut seen: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    let mut overlaps = 0;

    for row in corpus.iter().filter(|row| row[0] == "extension") {
        let object: Value = serde_json::from_str(&row[2]).expect("JSON");

        for (key, value) in object.as_object().expect("an object") {
            if let Some(previous) = seen.get(key) {
                overlaps += 1;
                assert_eq!(
                    previous, value,
                    "extension key {key:?} has two different values; the merge order is now observable"
                );
            } else {
                seen.insert(key.clone(), value.clone());
            }
        }
    }

    assert!(
        overlaps > 5,
        "only {overlaps} overlapping keys; expected several"
    );
}
