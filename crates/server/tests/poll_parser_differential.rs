use mastodon::app::lib::activitypub_poll_parser::{
    cached_tallies, expires_at, expires_source, multiple, options, valid, voters_count, ExpiresAt,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/poll_parser.json")).expect("valid JSON")
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() > 20);

    let mut saw_crash = false;

    for (i, case) in cases.iter().enumerate() {
        let json: Value = serde_json::from_str(case["json"].as_str().unwrap()).unwrap();
        let source_is_array = case["source_is_array"].as_bool().unwrap();

        assert_eq!(
            multiple(&json),
            case["multiple"]["ok"].as_bool().unwrap(),
            "case {i}: multiple"
        );
        let expected_vc = &case["voters_count"]["ok"];
        match voters_count(&json) {
            Some(v) => assert_eq!(v, expected_vc, "case {i}: voters_count"),
            None => assert!(expected_vc.is_null(), "case {i}: voters_count nil"),
        }

        if source_is_array {
            assert_eq!(
                valid(&json),
                case["valid"]["ok"].as_bool().unwrap(),
                "case {i}: valid (parity)"
            );
        } else {
            assert!(!valid(&json), "case {i}: valid must fail closed");
        }

        match case["options"].get("ok") {
            Some(ok) => assert_eq!(&Value::Array(options(&json)), ok, "case {i}: options"),
            None => {
                saw_crash = true;
                let _ = options(&json);
            }
        }
        match case["cached_tallies"].get("ok") {
            Some(ok) => assert_eq!(
                &Value::Array(cached_tallies(&json)),
                ok,
                "case {i}: cached_tallies"
            ),
            None => {
                saw_crash = true;
                let _ = cached_tallies(&json);
            }
        }

        let exp = &case["expires"];
        if let Some(kind) = exp.get("kind").and_then(|k| k.as_str()) {
            let expected = match kind {
                "Now" => ExpiresAt::Now,
                "None" => ExpiresAt::None,
                "FromString" => ExpiresAt::FromString(exp["string"].as_str().unwrap().to_string()),
                other => panic!("case {i}: unknown expires kind {other}"),
            };
            assert_eq!(expires_source(&json), expected, "case {i}: expires_source");

            let now = chrono::DateTime::parse_from_rfc3339("2026-07-22T12:00:00Z")
                .unwrap()
                .naive_utc();
            let actual = expires_at(&json, now)
                .map(|value| value.format("%Y-%m-%dT%H:%M:%S%.9fZ").to_string());
            assert_eq!(
                actual.as_deref(),
                exp["value"].as_str(),
                "case {i}: expires_at"
            );
        } else {
            saw_crash = true;
            let _ = expires_source(&json);
        }
    }

    assert!(saw_crash, "corpus must exercise the upstream crashes");
}
