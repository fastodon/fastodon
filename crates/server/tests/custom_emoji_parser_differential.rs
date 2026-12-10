use mastodon::app::lib::activitypub_custom_emoji_parser::{
    image_remote_url, shortcode, updated_at, updated_source, uri, UpdatedAt,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/custom_emoji_parser.json")).expect("valid JSON")
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() > 20);

    let mut saw_url_crash = false;
    let mut saw_name_crash = false;
    let mut saw_updated_crash = false;
    let mut saw_name_divergence = false;

    for (i, case) in cases.iter().enumerate() {
        let json: Value = serde_json::from_str(case["json"].as_str().unwrap()).unwrap();

        match uri(&json) {
            Some(v) => assert_eq!(v, &case["uri"]["ok"], "case {i}: uri"),
            None => assert!(case["uri"]["ok"].is_null(), "case {i}: uri nil"),
        }

        match &case["image_remote_url"]["ok"] {
            _ if case["image_remote_url"].get("crash").is_some() => {
                saw_url_crash = true;
                assert_eq!(image_remote_url(&json), None, "case {i}: url fail closed");
            }
            Value::Null => assert_eq!(image_remote_url(&json), None, "case {i}: url nil"),
            expected => assert_eq!(image_remote_url(&json), Some(expected), "case {i}: url"),
        }

        let name = json.get("name");
        if case["shortcode"].get("crash").is_some() {
            saw_name_crash = true;
            assert_eq!(shortcode(&json), None, "case {i}: shortcode fail closed");
        } else {
            let ruby = &case["shortcode"]["ok"];
            match name {
                Some(Value::String(_)) => match ruby {
                    Value::String(s) => {
                        assert_eq!(shortcode(&json), Some(s.clone()), "case {i}: shortcode")
                    }
                    _ => panic!("case {i}: string name but non-string ruby shortcode"),
                },
                Some(Value::Array(_)) | Some(Value::Object(_)) => {
                    saw_name_divergence = true;
                    assert!(!ruby.is_null(), "case {i}: ruby returned nonsense value");
                    assert_eq!(shortcode(&json), None, "case {i}: shortcode divergence");
                }
                _ => assert_eq!(shortcode(&json), None, "case {i}: shortcode nil"),
            }
        }

        let updated = &case["updated"];
        if updated.get("crash").is_some() {
            saw_updated_crash = true;
            assert_eq!(
                updated_source(&json),
                UpdatedAt::None,
                "case {i}: updated fail closed"
            );
        } else {
            let expected = match updated["kind"].as_str().unwrap() {
                "FromString" => {
                    UpdatedAt::FromString(updated["string"].as_str().unwrap().to_string())
                }
                "None" => UpdatedAt::None,
                other => panic!("case {i}: unknown updated kind {other}"),
            };
            assert_eq!(updated_source(&json), expected, "case {i}: updated");
            let actual =
                updated_at(&json).map(|value| value.format("%Y-%m-%dT%H:%M:%S%.9fZ").to_string());
            assert_eq!(
                actual.as_deref(),
                updated["value"].as_str(),
                "case {i}: updated_at"
            );
        }
    }

    assert!(
        saw_url_crash,
        "fixture never exercised a non-hash icon crash"
    );
    assert!(saw_name_crash, "fixture never exercised a name crash");
    assert!(
        saw_updated_crash,
        "fixture never exercised an updated crash"
    );
    assert!(
        saw_name_divergence,
        "fixture never exercised the array/hash name deviation"
    );
}
