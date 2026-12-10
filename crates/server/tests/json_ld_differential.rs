use crate::support::corpus::boolean;
use mastodon::app::helpers::json_ld_helper as jl;
use serde_json::Value;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

fn json(cell: &str) -> Value {
    serde_json::from_str(cell).unwrap_or_else(|error| panic!("{cell:?}: {error}"))
}

#[test]
fn value_helpers_match_ruby() {
    let corpus = rows("jsonld_values.tsv");
    assert!(corpus.len() > 15, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let input = json(&row[0]);

        assert_eq!(
            Value::Array(jl::as_array(&input)),
            json(&row[1]),
            "as_array({:?})",
            row[0]
        );
        assert_eq!(
            jl::first_of_value(&input),
            json(&row[2]),
            "first_of_value({:?})",
            row[0]
        );

        let expected = &row[3];
        match jl::value_or_id(&input) {
            Some(value) => assert_eq!(value, json(expected), "value_or_id({:?})", row[0]),
            None => assert!(
                expected.contains("Error"),
                "value_or_id({:?}) returned None but Ruby gave {expected}",
                row[0]
            ),
        }
    }
}

#[test]
fn equals_or_includes_matches_ruby() {
    let corpus = rows("jsonld_includes.tsv");
    assert_eq!(corpus.len(), 32, "the sweep is no longer exhaustive");

    for row in &corpus {
        let haystack = json(&row[0]);
        let needle = json(&row[1]);

        assert_eq!(
            jl::equals_or_includes(&haystack, &needle),
            boolean(&row[2]),
            "equals_or_includes({:?}, {:?})",
            row[0],
            row[1]
        );
        assert_eq!(
            jl::equals_or_includes_any(&haystack, &[needle, Value::String("sentinel".into())]),
            boolean(&row[3]),
            "equals_or_includes_any({:?}, {:?})",
            row[0],
            row[1]
        );
    }
}

#[test]
fn url_helpers_match_ruby() {
    let corpus = rows("jsonld_url.tsv");
    assert!(corpus.len() > 40, "corpus shrank to {}", corpus.len());

    let mut resolved = 0;

    for row in &corpus {
        let value = json(&row[0]);
        let preferred = (row[1] != "<nil>").then(|| row[1].as_str());

        let expected_href = json(&row[2]);
        let expected_media = json(&row[3]);

        if row[2].contains("Error") || row[3].contains("Error") {
            continue;
        }

        assert_eq!(
            jl::url_to_href(&value, preferred),
            expected_href,
            "url_to_href({:?}, {:?})",
            row[0],
            row[1]
        );
        assert_eq!(
            jl::url_to_media_type(&value, preferred),
            expected_media,
            "url_to_media_type({:?}, {:?})",
            row[0],
            row[1]
        );

        if !expected_href.is_null() {
            resolved += 1;
        }
    }

    assert!(resolved > 15, "only {resolved} rows resolved an href");
}

#[test]
fn uri_scheme_matches_ruby() {
    for row in rows("jsonld_uri_scheme.tsv") {
        let uri = (row[0] != "<nil>").then(|| row[0].as_str());

        assert_eq!(
            jl::unsupported_uri_scheme(uri),
            boolean(&row[1]),
            "unsupported_uri_scheme({:?})",
            row[0]
        );
    }
}

#[test]
fn host_comparison_matches_ruby() {
    let corpus = rows("jsonld_hosts.tsv");
    assert!(corpus.len() > 8, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let comparison = (row[1] != "<nil>").then(|| row[1].as_str());

        match jl::non_matching_uri_hosts(&row[0], comparison) {
            Some(actual) => assert_eq!(
                actual,
                boolean(&row[2]),
                "non_matching_uri_hosts({:?}, {:?})",
                row[0],
                row[1]
            ),
            None => assert!(
                row[2].contains("Error"),
                "returned None but Ruby gave {}",
                row[2]
            ),
        }
    }
}

#[test]
fn unsupported_features_match_ruby() {
    let corpus = rows("jsonld_features.tsv");
    assert!(corpus.len() > 12, "corpus shrank to {}", corpus.len());

    assert!(corpus.iter().any(|row| boolean(&row[1])));
    assert!(corpus.iter().any(|row| !boolean(&row[1])));

    for row in &corpus {
        assert_eq!(
            jl::unsupported_jsonld_features(&json(&row[0])),
            boolean(&row[1]),
            "unsupported_jsonld_features({:?})",
            row[0]
        );
    }
}

#[test]
fn ambiguous_structure_matches_ruby() {
    let corpus = rows("jsonld_ambiguous.tsv");
    assert!(corpus.len() > 20, "corpus shrank to {}", corpus.len());

    assert!(corpus.iter().any(|row| boolean(&row[1])));
    assert!(corpus.iter().any(|row| !boolean(&row[1])));

    for row in &corpus {
        assert_eq!(
            jl::ambiguous_jsonld_structure(&json(&row[0])),
            boolean(&row[1]),
            "ambiguous_jsonld_structure({:?})",
            row[0]
        );
    }
}
