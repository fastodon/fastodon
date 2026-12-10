use crate::support::corpus::unhex_text;
use mastodon::app::lib::search_query_parser::{parse, Node};
use serde_json::{json, Map, Value};

fn to_json(node: &Node) -> Value {
    match node {
        Node::Slice(s) => json!({ "s": s.text, "off": s.offset }),
        Node::Hash(pairs) => {
            let mut map = Map::new();
            for (key, value) in pairs {
                map.insert((*key).to_string(), to_json(value));
            }
            Value::Object(map)
        }
        Node::Array(items) => Value::Array(items.iter().map(to_json).collect()),
        Node::Nil => Value::Null,
    }
}

#[test]
fn search_query_parser_matches_ruby() {
    let fixture = include_str!("fixtures/search_query_parser.tsv");

    let mut checked = 0usize;
    let mut failures = Vec::new();

    for line in fixture.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (input_hex, expected_hex) = line.split_once('\t').expect("two columns");
        let input = unhex_text(input_hex);
        let expected = unhex_text(expected_hex);

        let actual = match parse(&input) {
            Ok(tree) => to_json(&tree).to_string(),
            Err(e) => format!("!ERROR:{},{}", e.line, e.column),
        };

        let matches = if let Some(rest) = expected.strip_prefix("!ERROR:") {
            actual == format!("!ERROR:{rest}")
        } else {
            let expected_value: Value = serde_json::from_str(&expected).expect("fixture JSON");
            match serde_json::from_str::<Value>(&actual) {
                Ok(actual_value) => actual_value == expected_value,
                Err(_) => false,
            }
        };

        if !matches {
            failures.push(format!(
                "input {input:?}\n  ruby: {expected}\n  rust: {actual}"
            ));
        }
        checked += 1;
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} cases diverged:\n{}",
        failures.len(),
        failures.join("\n")
    );

    assert!(
        checked >= 700,
        "expected the full corpus, got {checked} cases"
    );
}
