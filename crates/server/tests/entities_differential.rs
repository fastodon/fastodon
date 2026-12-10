use crate::support::corpus::unhex_text;
use mastodon::app::lib::extractor::{extract_entities, Entity};
use serde_json::{json, Value};

fn as_json(entities: Vec<Entity>) -> Value {
    Value::Array(
        entities
            .into_iter()
            .map(|entity| {
                let indices = entity.indices();
                let (kind, value) = match &entity {
                    Entity::Url(u) => ("url", u.url.clone()),
                    Entity::Hashtag(h) => ("hashtag", h.hashtag.clone()),
                    Entity::Mention(m) => ("mention", m.screen_name.clone()),
                };
                json!({
                    "kind": kind,
                    "value": value,
                    "begin": indices[0],
                    "end": indices[1],
                })
            })
            .collect(),
    )
}

#[test]
fn entity_extraction_matches_ruby() {
    let fixture = include_str!("fixtures/entities.tsv");

    let mut checked = 0usize;
    let mut with_entities = 0usize;
    let mut failures = Vec::new();

    for line in fixture.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (text_hex, expected_hex) = line.split_once('\t').expect("two columns");
        let text = unhex_text(text_hex);
        let expected = unhex_text(expected_hex);

        assert!(
            !expected.starts_with('!'),
            "the fixture should contain no upstream errors, got {expected} for {text:?}"
        );

        let expected_value: Value = serde_json::from_str(&expected).expect("fixture JSON");
        let actual_value = as_json(extract_entities(&text));

        if actual_value != expected_value {
            failures.push(format!(
                "text {text:?}\n  ruby: {expected_value}\n  rust: {actual_value}"
            ));
        }
        checked += 1;
        if expected_value.as_array().is_some_and(|a| !a.is_empty()) {
            with_entities += 1;
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} cases diverged:\n{}",
        failures.len(),
        failures
            .iter()
            .take(25)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        checked >= 600,
        "expected the full corpus, got {checked} cases"
    );
    assert!(
        with_entities >= 120,
        "corpus should contain real entities, got {with_entities}"
    );
}
