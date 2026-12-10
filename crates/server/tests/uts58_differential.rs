//! `Extractor.extract_urls_with_indices` (the uts58 gem behind it) against
//! tests/fixtures/uts58_urls.json, from the gen_uts58_data.rb fixture generator.

use mastodon::app::lib::extractor::extract_urls;
use serde_json::{json, Value};

#[test]
fn url_detection_matches_the_uts58_gem() {
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/uts58_urls.json")).expect("fixture parses");
    assert!(rows.len() >= 80, "corpus shrank to {}", rows.len());

    let mut failures = Vec::new();
    let mut raised = 0;
    for row in &rows {
        let text = row["text"].as_str().expect("text");
        let actual: Vec<Value> = extract_urls(text)
            .into_iter()
            .map(|url| json!({ "url": url.url, "indices": url.indices }))
            .collect();

        if row["urls"].get("raise").is_some() {
            // Upstream lets SimpleIDN's error escape; the port skips that candidate instead.
            raised += 1;
            assert!(
                actual
                    .iter()
                    .all(|url| !url["url"].as_str().unwrap().contains("xn--")),
                "{text:?}: {actual:?}"
            );
            continue;
        }

        if Value::Array(actual.clone()) != row["urls"] {
            failures.push(format!(
                "{text:?}\n  ruby: {}\n  rust: {}",
                row["urls"],
                Value::Array(actual)
            ));
        }
    }

    assert!(
        raised >= 1,
        "the corpus should keep a malformed-punycode case"
    );
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
