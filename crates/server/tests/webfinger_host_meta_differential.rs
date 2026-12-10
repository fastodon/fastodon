use mastodon::app::lib::webfinger::{self, FetchError};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/webfinger_host_meta.json")).expect("fixture")
}

const DECLARED_DEVIATIONS: [(&str, &str); 2] = [
    ("template_missing", "NoMethodError"),
    ("utf32_declaration", "Nokogiri::XML::SyntaxError"),
];

#[test]
fn url_from_template_matches_nokogiri() {
    let fixture = fixture();
    let uri = fixture["uri"].as_str().expect("uri");
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(cases.len() >= 30, "corpus is {} rows", cases.len());

    let mut matched = 0usize;
    let mut rejected = 0usize;
    let mut deviations = 0usize;
    let mut failures: Vec<String> = Vec::new();

    for case in cases {
        let name = case["name"].as_str().expect("name");
        let body = case["body"].as_str().expect("body");
        let actual = webfinger::url_from_template(body, uri);

        if let Some((_, expected_class)) = DECLARED_DEVIATIONS
            .iter()
            .find(|(deviation, _)| *deviation == name)
        {
            deviations += 1;
            assert_eq!(
                case["raise"].as_str(),
                Some(*expected_class),
                "{name}: upstream no longer crashes -- revisit CLAUDE.md D46"
            );
            assert!(
                matches!(actual, Err(FetchError::Error(_))),
                "{name}: the port must reject it cleanly, got {actual:?}"
            );
            continue;
        }
        if case.get("value").is_none() {
            assert_eq!(
                case["raise"].as_str(),
                Some("Webfinger::Error"),
                "{name}: an unexpected upstream exception class"
            );
        }

        match case.get("value").and_then(Value::as_str) {
            Some(expected) => {
                matched += 1;
                if actual.as_deref() != Ok(expected) {
                    failures.push(format!("{name}: ruby {expected:?} rust {actual:?}"));
                }
            }
            None => {
                rejected += 1;
                if actual.is_ok() {
                    failures.push(format!(
                        "{name}: ruby raised {:?}, rust {actual:?}",
                        case["raise"].as_str()
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} diverged:\n{}",
        failures.len(),
        failures.join("\n")
    );

    assert!(matched >= 15, "only {matched} rows produced a URL");
    assert!(rejected >= 10, "only {rejected} rows were rejected");
    assert_eq!(deviations, DECLARED_DEVIATIONS.len());
}
