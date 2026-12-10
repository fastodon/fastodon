use mastodon::app::lib::seo_case_transform::{camel_lower, camel_lower_str};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/seo_case_transform.json")).expect("valid JSON")
}

#[test]
fn strings_match_ruby() {
    let fixture = fixture();
    let rows = fixture["strings"].as_array().unwrap();
    assert!(rows.len() > 40);

    for (i, row) in rows.iter().enumerate() {
        let input = row["input"].as_str().unwrap();
        let expected = row["output"].as_str().unwrap();
        assert_eq!(
            camel_lower_str(input),
            expected,
            "string case {i}: {input:?}"
        );
    }
}

#[test]
fn structures_match_ruby() {
    let fixture = fixture();
    let rows = fixture["structures"].as_array().unwrap();
    assert!(!rows.is_empty());

    for (i, row) in rows.iter().enumerate() {
        let input: Value = serde_json::from_str(row["input"].as_str().unwrap()).unwrap();
        let expected: Value = serde_json::from_str(row["output"].as_str().unwrap()).unwrap();
        let actual = camel_lower(&input);
        assert_eq!(
            serde_json::to_string(&actual).unwrap(),
            serde_json::to_string(&expected).unwrap(),
            "structure case {i}: {}",
            row["input"]
        );
    }
}
