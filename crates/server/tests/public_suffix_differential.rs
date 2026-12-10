use mastodon::vendor::public_suffix;
use mastodon::vendor::public_suffix_data::{RULE_INFO, RULE_VALUES};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/public_suffix.json")).expect("fixture parses")
}

#[test]
fn the_rule_table_is_the_gems() {
    let fixture = fixture();
    assert_eq!(
        RULE_VALUES.len() as u64,
        fixture["rule_count"].as_u64().expect("rule_count"),
        "rule count"
    );
    assert_eq!(RULE_INFO.len(), RULE_VALUES.len(), "one info row per rule");

    for (value, expected) in fixture["spot_checks"].as_object().expect("spot_checks") {
        let index = RULE_VALUES
            .position(value)
            .unwrap_or_else(|| panic!("{value} missing from the table"));
        let (kind, length, private) = RULE_INFO[index as usize];
        assert_eq!(
            format!("{kind:?}"),
            expected["type"].as_str().unwrap(),
            "{value}: rule type"
        );
        assert_eq!(
            length as u64,
            expected["length"].as_u64().unwrap(),
            "{value}: length"
        );
        assert_eq!(
            private,
            expected["private"].as_bool().unwrap(),
            "{value}: private"
        );
    }
}

#[test]
fn domain_and_valid_match_the_gem() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(cases.len() > 30_000, "corpus is {} rows", cases.len());

    let mut failures: Vec<String> = Vec::new();
    let mut with_domain = 0usize;
    let mut private_differs = 0usize;

    for case in cases {
        let name = case["name"].as_str().expect("name");

        for (key, ignore_private) in [("domain_ignore_private", true), ("domain", false)] {
            let expected = case[key].as_str();
            let actual = public_suffix::domain(name, ignore_private);
            if actual.as_deref() != expected {
                failures.push(format!(
                    "domain({name:?}, ignore_private: {ignore_private}) ruby {expected:?} rust {actual:?}"
                ));
            }
        }

        let expected_valid = case["valid_ignore_private"].as_bool().expect("valid");
        let actual_valid = public_suffix::is_valid(name, true);
        if actual_valid != expected_valid {
            failures.push(format!(
                "valid?({name:?}) ruby {expected_valid} rust {actual_valid}"
            ));
        }

        if case["domain_ignore_private"].is_string() {
            with_domain += 1;
        }
        if case["domain_ignore_private"] != case["domain"] {
            private_differs += 1;
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {} cases diverged:\n{}",
        failures.len(),
        cases.len(),
        failures
            .iter()
            .take(25)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );

    assert!(
        with_domain > 20_000,
        "only {with_domain} rows have a domain"
    );
    assert!(
        private_differs > 1_000,
        "only {private_differs} rows are changed by ignore_private"
    );
}
