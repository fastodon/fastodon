use mastodon::vendor::ruby_date;
use serde_json::Value;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/ruby_date_parse.json")).expect("valid JSON")
}

#[test]
fn to_date_and_to_datetime_match_ruby() {
    for case in document()["cases"].as_array().expect("cases") {
        let input = case["input"].as_str().expect("input");

        let expected_date = &case["to_date"];
        let got = ruby_date::to_date(input);
        match expected_date["kind"].as_str().expect("kind") {
            "nil" => assert_eq!(got, Ok(None), "to_date {input:?}"),
            "error" => assert!(got.is_err(), "to_date {input:?} should raise"),
            "date" => assert_eq!(
                got.ok().flatten().as_ref().map(ruby_date::iso8601_date),
                expected_date["value"].as_str().map(str::to_owned),
                "to_date {input:?}"
            ),
            other => panic!("unexpected kind {other}"),
        }

        let expected_datetime = &case["to_datetime"];
        let got = ruby_date::to_datetime(input);
        match expected_datetime["kind"].as_str().expect("kind") {
            "nil" => assert_eq!(got, Ok(None), "to_datetime {input:?}"),
            "error" => assert!(got.is_err(), "to_datetime {input:?} should raise"),
            "datetime" => assert_eq!(
                got.ok().flatten().as_ref().map(ruby_date::iso8601_nanos),
                expected_datetime["value"].as_str().map(str::to_owned),
                "to_datetime {input:?}"
            ),
            other => panic!("unexpected kind {other}"),
        }
    }
}
