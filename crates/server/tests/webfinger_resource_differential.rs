use mastodon::app::lib::webfinger_resource::{account, Config, Resolution};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/webfinger_resource.json")).expect("valid JSON")
}

fn expected(outcome: &Value) -> Resolution {
    match outcome["kind"].as_str().unwrap() {
        "representative" => Resolution::Representative,
        "find_local_by_id" => Resolution::FindLocalById(
            outcome["id"]
                .as_str()
                .expect("id is stringified by the router")
                .parse()
                .expect("numeric id"),
        ),
        "record_not_found" => Resolution::RecordNotFound,
        "invalid_request" => Resolution::InvalidRequest,
        "find_local" => Resolution::FindLocal(match &outcome["username"] {
            Value::Null => None,
            v => Some(v.as_str().unwrap().to_owned()),
        }),
        other => panic!("unexpected outcome kind: {other}"),
    }
}

#[test]
fn account_matches_ruby() {
    let fixture = fixture();
    let cfg = &fixture["config"];
    let config = Config {
        local_domain: cfg["local_domain"].as_str().unwrap().to_owned(),
        web_domain: cfg["web_domain"].as_str().unwrap().to_owned(),
        alternate_domains: cfg["alternate_domains"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect(),
    };

    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let resource = case["resource"].as_str().unwrap();
        assert_eq!(
            account(resource, &config),
            expected(&case["outcome"]),
            "account({resource:?})"
        );
    }
}
