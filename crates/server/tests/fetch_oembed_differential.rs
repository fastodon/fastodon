use mastodon::app::services::fetch_oembed::{discover_endpoint, is_valid, Discovery, Format};
use serde_json::Value;

const DISCOVER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/fetch_oembed_discover.jsonl"
);
const VALIDATE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/fetch_oembed_validate.jsonl"
);

fn parse_format(value: &Value) -> Option<Format> {
    match value.as_str() {
        Some("json") => Some(Format::Json),
        Some("xml") => Some(Format::Xml),
        None => None,
        other => panic!("unknown format {other:?}"),
    }
}

fn rows(path: &str) -> impl Iterator<Item = Value> {
    crate::support::corpus::json_lines(path).into_iter()
}

#[test]
fn discover_endpoint_matches_ruby() {
    let mut count = 0;
    for row in rows(DISCOVER) {
        let label = row["label"].as_str().unwrap();
        let url = row["url"].as_str().unwrap();
        let html = row["html"].as_str();
        let format = parse_format(&row["format"]);

        let got = discover_endpoint(url, html, format);
        let want = Discovery {
            endpoint: row["endpoint_url"].as_str().map(str::to_owned),
            format: parse_format(&row["result_format"]),
        };
        assert_eq!(got, want, "row {label:?}");
        count += 1;
    }
    assert!(count >= 20, "discover corpus shrank: {count}");
}

#[test]
fn validate_matches_ruby() {
    let mut count = 0;
    for row in rows(VALIDATE) {
        let label = row["label"].as_str().unwrap();
        let got = is_valid(&row["oembed"]);
        let want = row["valid"].as_bool().unwrap();
        assert_eq!(got, want, "row {label:?}: {}", row["oembed"]);
        count += 1;
    }
    assert!(count >= 14, "validate corpus shrank: {count}");
}
