use std::collections::BTreeMap;

use mastodon::config::route_recognition::{recognize_path, route_count, uncompilable_route_count};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/route_recognition.json")).expect("valid JSON")
}

#[test]
fn matches_rails() {
    let fixture = fixture();
    let corpus = fixture["corpus"].as_array().expect("corpus");
    assert!(!corpus.is_empty());

    for case in corpus {
        let path = case["path"].as_str().expect("path");
        let method = case["method"].as_str().expect("method");
        let got = recognize_path(path, method);

        if let Some(class) = case["crash"].as_str() {
            assert!(
                got.is_none(),
                "{method} {path}: Rails raised {class}, port returned {got:?}"
            );
            continue;
        }

        let expected: BTreeMap<String, String> = case["params"]
            .as_object()
            .expect("params")
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    },
                )
            })
            .collect();

        assert_eq!(got.unwrap_or_default(), expected, "{method} {path}");
    }
}

#[test]
fn the_whole_table_compiles() {
    assert_eq!(uncompilable_route_count(), 0);
}

#[test]
fn the_table_is_the_one_the_corpus_was_generated_against() {
    assert_eq!(
        route_count() as u64,
        fixture()["route_count"].as_u64().expect("route_count")
    );
}
