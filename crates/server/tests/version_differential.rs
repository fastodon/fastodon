use mastodon::support::version::{source_base_url, source_url, to_s};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/version.json")).expect("valid JSON")
}

fn opt<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    match &v[key] {
        Value::Null => None,
        other => Some(other.as_str().unwrap()),
    }
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let cfg = &case["config"];
        let prerelease = opt(cfg, "prerelease").unwrap_or("");
        let metadata = opt(cfg, "metadata").unwrap_or("");
        let base_url = opt(cfg, "base_url");
        let repository = cfg["repository"].as_str().unwrap();
        let tag = opt(cfg, "tag");

        assert_eq!(
            to_s(prerelease, metadata),
            case["to_s"].as_str().unwrap(),
            "to_s"
        );
        assert_eq!(
            source_base_url(base_url, repository),
            case["source_base_url"].as_str().unwrap(),
            "source_base_url"
        );
        assert_eq!(
            source_url(base_url, repository, tag),
            case["source_url"].as_str().unwrap(),
            "source_url"
        );
    }
}
