use mastodon::app::lib::validation_error_formatter::{AttributeErrors, ValidationError};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/validation_error_formatter.json"))
        .expect("valid JSON")
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn as_json_matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());

    for case in cases {
        let label = case["label"].as_str().unwrap();

        let aliases = case["aliases"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
            .collect::<Vec<_>>();

        let details = case["details"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| AttributeErrors {
                attribute: d["attribute"].as_str().unwrap().to_owned(),
                errors: strings(&d["errors"]),
                messages: strings(&d["messages"]),
            })
            .collect::<Vec<_>>();

        let ve = ValidationError::rendered("account", case["error"].as_str().unwrap(), &details)
            .with_aliases(aliases);

        let got = serde_json::to_string(&ve.as_json("en")).unwrap();
        let want = serde_json::to_string(&case["as_json"]).unwrap();
        assert_eq!(got, want, "[{label}] as_json");
    }
}
