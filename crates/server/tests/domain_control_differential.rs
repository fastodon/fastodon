use mastodon::app::helpers::domain_control::domain_not_allowed;
use serde_json::Value;
use std::cell::RefCell;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/domain_control.jsonl"
);

fn expected_seam(value: &Value) -> Option<Option<String>> {
    match value {
        Value::Null => None,
        Value::String(text) if text == "__nil__" => Some(None),
        Value::String(text) => Some(Some(text.clone())),
        other => panic!("bad seam_domain {other:?}"),
    }
}

#[test]
fn domain_not_allowed_matches_ruby() {
    let body = std::fs::read_to_string(FIXTURE).unwrap();
    let mut count = 0;
    for line in body.lines().filter(|l| !l.trim().is_empty()) {
        let row: Value = serde_json::from_str(line).unwrap();
        let label = row["label"].as_str().unwrap();
        let input = row["input"].as_str().unwrap();
        let limited = row["limited"].as_bool().unwrap();
        let allowed = row["allowed"].as_bool().unwrap();
        let blocked = row["blocked"].as_bool().unwrap();

        let seen: RefCell<Option<Option<String>>> = RefCell::new(None);
        let record = |domain: Option<&str>| *seen.borrow_mut() = Some(domain.map(str::to_owned));
        let allowed_fn = |domain: Option<&str>| {
            record(domain);
            allowed
        };
        let blocked_fn = |domain: Option<&str>| {
            record(domain);
            blocked
        };

        let got = domain_not_allowed(input, limited, allowed_fn, blocked_fn);

        match row.get("error") {
            Some(_) => assert!(got.is_err(), "row {label:?} should raise"),
            None => {
                let want = row["result"].as_bool().unwrap();
                assert_eq!(got.unwrap(), want, "row {label:?} result");
                let seen = seen.into_inner();
                assert_eq!(
                    seen.is_some(),
                    row["seam_called"].as_bool().unwrap(),
                    "row {label:?} called"
                );
                assert_eq!(
                    seen,
                    expected_seam(&row["seam_domain"]),
                    "row {label:?} seam domain"
                );
            }
        }
        count += 1;
    }
    assert!(count >= 12, "corpus shrank: {count}");
}
