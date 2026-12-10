use crate::support::corpus::unescape;
use std::collections::BTreeMap;

use mastodon::models::user_settings::{Error, Type, UserSettings, Value};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape)
}

fn data_rows(name: &str) -> Vec<Vec<String>> {
    rows(name)
        .into_iter()
        .skip_while(|row| row[0].starts_with('#'))
        .skip(1)
        .collect()
}

fn parse(cell: &str) -> Value {
    match cell {
        "<nil>" => Value::Absent,
        "<true>" => Value::Bool(true),
        "<false>" => Value::Bool(false),
        other => Value::Str(other.to_owned()),
    }
}

fn render(value: &Value) -> String {
    match value {
        Value::Absent => "<nil>".to_owned(),
        Value::Bool(true) => "<true>".to_owned(),
        Value::Bool(false) => "<false>".to_owned(),
        Value::Str(text) => text.clone(),
    }
}

fn seeds() -> (String, bool) {
    let header = rows("user_settings_definitions.tsv");

    assert_eq!(header[0][0], "# setting_theme");
    assert_eq!(header[1][0], "# setting_noindex");

    (
        header[0][1].clone(),
        match header[1][1].as_str() {
            "<true>" => true,
            "<false>" => false,
            other => panic!("unexpected noindex default {other:?}"),
        },
    )
}

fn settings() -> UserSettings {
    let (theme, noindex) = seeds();
    UserSettings::new(&theme, noindex)
}

#[test]
fn the_definition_table_matches_ruby() {
    let corpus = data_rows("user_settings_definitions.tsv");
    let subject = settings();

    assert_eq!(
        corpus.len(),
        subject.keys().len(),
        "the setting count drifted"
    );

    for (index, row) in corpus.iter().enumerate() {
        let (key, expected_key, namespace, default, value_type, allowed) =
            (&row[0], &row[1], &row[2], &row[3], &row[4], &row[5]);

        assert_eq!(subject.keys()[index], key, "key order at {index}");

        let definition = subject
            .definition_for(key)
            .unwrap_or_else(|| panic!("no definition for {key}"));

        assert_eq!(&definition.key, expected_key, "backing key for {key}");
        assert_eq!(
            definition.namespace.as_deref().unwrap_or("<nil>"),
            namespace,
            "namespace for {key}"
        );
        assert_eq!(&render(&definition.default), default, "default for {key}");

        let expected_type = match value_type.as_str() {
            "Boolean" => Type::Boolean,
            "String" => Type::String,
            other => panic!("unexpected type {other:?}"),
        };
        assert_eq!(definition.value_type, expected_type, "type for {key}");

        let actual_allowed = definition
            .allowed
            .as_ref()
            .map(|list| list.join("|"))
            .unwrap_or_else(|| "<nil>".to_owned());
        assert_eq!(&actual_allowed, allowed, "allow-list for {key}");
    }
}

#[test]
fn reads_match_ruby() {
    let corpus = data_rows("user_settings_read.tsv");
    assert!(corpus.len() > 350, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let (key, stored, expected) = (&row[0], &row[1], &row[2]);

        let subject = settings();
        let definition = subject
            .definition_for(key)
            .unwrap_or_else(|| panic!("no definition for {key}"));

        let mut hash = BTreeMap::new();
        let stored_value = parse(stored);

        if !matches!(stored_value, Value::Absent) {
            hash.insert(definition.key.clone(), stored_value);
        }

        let subject = settings().with_hash(hash);

        assert_eq!(
            render(&subject.get(key).unwrap()),
            *expected,
            "{key} with {stored} stored"
        );
    }
}

#[test]
fn writes_match_ruby() {
    let corpus = data_rows("user_settings_write.tsv");
    assert!(corpus.len() > 1700, "corpus shrank to {}", corpus.len());

    let mut errors = 0;
    let mut deletions = 0;

    for row in &corpus {
        let (key, input, expected_error, stored, read_back) =
            (&row[0], &row[1], &row[2], &row[3], &row[4]);

        let mut subject = settings();
        let result = subject.set(key, parse(input));

        match (expected_error.as_str(), &result) {
            ("", Ok(())) => {}
            ("", Err(actual)) => panic!("{key} = {input}: unexpected error {actual:?}"),
            ("ArgumentError", Err(Error::InvalidValue { .. })) => errors += 1,
            ("UserSettings::KeyError", Err(Error::UnknownKey(_))) => errors += 1,
            (expected, actual) => {
                panic!("{key} = {input}: expected {expected:?}, got {actual:?}")
            }
        }

        if result.is_err() {
            continue;
        }

        let actual_stored = match subject.as_json().values().next() {
            Some(value) => render(value),
            None => "<absent>".to_owned(),
        };
        assert_eq!(&actual_stored, stored, "{key} = {input}: stored value");

        if actual_stored == "<absent>" {
            deletions += 1;
        }

        assert_eq!(
            &render(&subject.get(key).unwrap()),
            read_back,
            "{key} = {input}: read back"
        );
    }

    assert!(errors > 50, "only {errors} rejected values");
    assert!(deletions > 30, "only {deletions} deletions");
}

#[test]
fn the_inverse_alias_matches_ruby() {
    let corpus = data_rows("user_settings_inverse.tsv");

    for row in &corpus {
        match row[0].as_str() {
            "read" => {
                let (key, stored, expected) = (&row[1], &row[2], &row[3]);

                let mut hash = BTreeMap::new();
                let stored_value = parse(stored);
                if !matches!(stored_value, Value::Absent) {
                    hash.insert("noindex".to_owned(), stored_value);
                }

                let subject = settings().with_hash(hash);
                assert_eq!(
                    render(&subject.get(key).unwrap()),
                    *expected,
                    "read {key} with noindex={stored}"
                );
            }
            "write" => {
                let (key, input, expected) = (&row[1], &row[2], &row[3]);

                let mut subject = settings();
                subject.set(key, parse(input)).unwrap();

                let (stored_key, stored_value) = subject
                    .as_json()
                    .iter()
                    .next()
                    .expect("something was stored");

                assert_eq!(
                    format!("{stored_key}={}", render(stored_value)),
                    *expected,
                    "write {key} = {input}"
                );
            }
            "identity" => {
                let subject = settings();
                assert_eq!(subject.definition_for("indexable").unwrap().key, row[3]);
            }
            other => panic!("unknown row kind {other:?}"),
        }
    }
}

#[test]
fn unknown_keys_and_update_match_ruby() {
    for row in data_rows("user_settings_misc.tsv") {
        match row[0].as_str() {
            "unknown_key" => {
                let key = &row[1];
                let mut subject = settings();

                let read_error = subject.get(key).err().map(|_| "UserSettings::KeyError");
                let write_error = subject
                    .set(key, Value::Str("x".into()))
                    .err()
                    .map(|_| "UserSettings::KeyError");

                assert_eq!(read_error.unwrap_or(""), row[2], "read {key}");
                assert_eq!(write_error.unwrap_or(""), row[3], "write {key}");
            }
            "update" => {
                let params: Vec<(String, Value)> = match row[1].as_str() {
                    "0" => vec![
                        ("always_send_emails".into(), Value::Bool(true)),
                        ("aggregate_reblogs".into(), Value::Absent),
                    ],
                    "1" => vec![("always_send_emails".into(), Value::Str(String::new()))],
                    "2" => vec![("default_privacy".into(), Value::Str("private".into()))],
                    "3" => vec![("default_privacy".into(), Value::Absent)],
                    other => panic!("unknown update case {other:?}"),
                };

                let mut hash = BTreeMap::new();
                hash.insert("always_send_emails".to_owned(), Value::Bool(true));

                let mut subject = settings().with_hash(hash);
                subject.update(&params).unwrap();

                let rendered = subject
                    .as_json()
                    .iter()
                    .map(|(key, value)| format!("{key}={}", render(value)))
                    .collect::<Vec<_>>()
                    .join(",");

                assert_eq!(rendered, row[3], "update case {}", row[1]);
            }
            other => panic!("unknown row kind {other:?}"),
        }
    }
}

#[test]
fn a_nil_default_is_a_string_setting() {
    let subject = settings();

    for key in ["default_language", "default_privacy"] {
        let definition = subject.definition_for(key).unwrap();
        assert_eq!(definition.value_type, Type::String, "{key}");
        assert_eq!(definition.default, Value::Absent, "{key}");
    }
}
