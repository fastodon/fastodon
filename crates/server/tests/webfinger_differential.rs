use mastodon::app::lib::webfinger::{self as wf, Response};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/webfinger.json")).expect("valid JSON")
}

const FIXED_CRASHES: [&str; 3] = ["TypeError", "NoMethodError", "KeyError"];
const CLEAN_REJECTS: [&str; 2] = ["Webfinger::Error", "JSON::ParserError"];

#[test]
fn response_parsing_matches_or_fixes() {
    let fx = fixture();
    for case in fx["response"].as_array().unwrap() {
        let label = case["label"].as_str().unwrap();
        let body = case["body"].as_str().unwrap();
        let got = Response::parse(body);

        if let Some(err) = case.get("construct_error").and_then(Value::as_str) {
            assert!(
                got.is_err(),
                "[{label}] upstream raised {err}, port must reject"
            );
            assert!(
                CLEAN_REJECTS.contains(&err) || FIXED_CRASHES.contains(&err),
                "[{label}] unexpected upstream error class {err}"
            );
        } else if let Some(err) = case.get("self_href_error").and_then(Value::as_str) {
            assert_eq!(err, "KeyError", "[{label}] unexpected self_href error");
            assert!(got.is_err(), "[{label}] missing-href must be rejected");
        } else {
            let r = got.unwrap_or_else(|_| panic!("[{label}] port rejected a valid response"));
            assert_eq!(r.subject(), &case["subject"], "[{label}] subject");
            assert_eq!(
                r.self_link_href(),
                &case["self_href"],
                "[{label}] self_href"
            );
            for (key, expected) in case["links"].as_object().unwrap() {
                let (rel, attr) = key.split_once('|').unwrap();
                let got_link = r.link(rel, attr).cloned().unwrap_or(Value::Null);
                assert_eq!(&got_link, expected, "[{label}] link({rel}, {attr})");
            }
        }
    }
}

#[test]
fn url_builders_match() {
    let fx = fixture();
    for case in fx["urls"].as_array().unwrap() {
        let uri = case["uri"].as_str().unwrap();
        let domain = case["domain"].as_str().unwrap();
        assert_eq!(
            wf::standard_url(domain, uri),
            case["standard_url"].as_str().unwrap(),
            "standard_url {domain} {uri}"
        );
        assert_eq!(
            wf::host_meta_url(domain),
            case["host_meta_url"].as_str().unwrap(),
            "host_meta_url {domain}"
        );
    }
}

#[test]
fn domain_split_matches() {
    let fx = fixture();
    for case in fx["domain_split"].as_array().unwrap() {
        let uri = case["uri"].as_str().unwrap();
        let expected = case["domain"].as_str();
        assert_eq!(wf::domain_from_uri(uri), expected, "domain_from_uri({uri})");
    }
}
