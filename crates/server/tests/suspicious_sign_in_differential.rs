use mastodon::app::lib::suspicious_sign_in_detector::masked_ip;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/suspicious_sign_in.json")).expect("valid JSON")
}

#[test]
fn masked_ip_matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let input = case["input"].as_str().unwrap();
        let want = case["masked"].as_str().unwrap();
        assert_eq!(
            masked_ip(input).as_deref(),
            Some(want),
            "masked_ip({input:?})"
        );
    }
}
