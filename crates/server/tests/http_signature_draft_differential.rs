use mastodon::app::lib::http_signature_draft::{request_target, sign, signing_string};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/http_signature_draft.json")).expect("valid JSON")
}

fn signature_field(header: &str) -> &str {
    let marker = "signature=\"";
    let start = header.rfind(marker).unwrap() + marker.len();
    let rest = &header[start..];
    &rest[..rest.rfind('"').unwrap()]
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());

    for case in cases {
        let key_id = case["key_id"].as_str().unwrap();
        let verb = case["verb"].as_str().unwrap();
        let path = case["path"].as_str().unwrap();
        let query = case["query"].as_str();

        let headers: Vec<(&str, String)> = case["headers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                let pair = pair.as_array().unwrap();
                (
                    pair[0].as_str().unwrap(),
                    pair[1].as_str().unwrap().to_owned(),
                )
            })
            .collect();

        assert_eq!(
            request_target(verb, path, query),
            case["request_target"].as_str().unwrap(),
            "request_target"
        );

        assert_eq!(
            signing_string(&headers, verb, path, query),
            case["signing_string"].as_str().unwrap(),
            "signing_string for {headers:?}"
        );

        let want_header = case["header"].as_str().unwrap();
        let signature = signature_field(want_header);
        assert_eq!(
            sign(key_id, signature, &headers, verb, path, query),
            want_header,
            "header for {headers:?}"
        );
    }
}
