use mastodon::support::feature::enabled_features;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/feature.json")).expect("valid JSON")
}

#[test]
fn enabled_features_matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let config = case["config"].as_str();
        let want: Vec<&str> = case["enabled_features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(enabled_features(config), want, "config={config:?}");
    }
}
