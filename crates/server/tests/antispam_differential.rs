use mastodon::app::lib::antispam::status_text;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/antispam.json")).expect("valid JSON")
}

#[test]
fn status_text_matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let input = case["input"].as_str().unwrap();
        let want = case["status_text"].as_str().unwrap();
        assert_eq!(status_text(input), want, "status_text({input:?})");
    }
}
