use mastodon::app::lib::tag_manager::TagManager;
use mastodon::validators::{disallowed_hashtags, email_address, email_mx, existing_username};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/validators3.json")).expect("valid JSON")
}

#[test]
fn email_address_matches_ruby() {
    let fixture = fixture();
    let rows = fixture["email_address"].as_array().unwrap();
    assert!(rows.len() >= 100, "corpus shrank: {}", rows.len());

    let mut divergences = Vec::new();
    for row in rows {
        let value = row["value"].as_str().unwrap();
        let expected = row["valid"].as_bool().unwrap();
        let actual = email_address::is_valid(value);
        if actual != expected {
            divergences.push(format!("{value:?}: ruby {expected}, port {actual}"));
        }
        assert_eq!(email_address::is_invalid(value), !actual);
    }
    assert!(divergences.is_empty(), "{divergences:#?}");
}

#[test]
fn the_email_corpus_is_not_one_sided() {
    let fixture = fixture();
    let rows = fixture["email_address"].as_array().unwrap();
    let valid = rows
        .iter()
        .filter(|r| r["valid"].as_bool().unwrap())
        .count();
    assert!(valid > 20, "too few accepted cases: {valid}");
    assert!(rows.len() - valid > 40, "too few rejected cases");
}

#[test]
fn email_mx_domain_extraction_matches_ruby() {
    let fixture = fixture();
    let allowlists: Vec<&str> = fixture["email_mx_allowlists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();

    for row in fixture["email_mx_domain"].as_array().unwrap() {
        let value = row["value"].as_str().unwrap();
        let expected = row["domain"].as_str();
        let actual = email_mx::domain_of(value);
        assert_eq!(actual.as_deref(), expected, "domain_of({value:?})");

        for (index, allowlist) in allowlists.iter().enumerate() {
            let expected = row["allowlist_hits"][index].as_bool();
            let actual = actual
                .as_deref()
                .map(|domain| email_mx::on_allowlist(domain, allowlist));
            assert_eq!(actual, expected, "on_allowlist({value:?}, {allowlist:?})");
        }
    }
}

#[test]
fn email_mx_matches_ruby() {
    let fixture = fixture();
    let mut divergences = Vec::new();

    for row in fixture["email_mx"].as_array().unwrap() {
        let value = row["value"].as_str().unwrap();
        let allowlist = row["allowlist"].as_str().unwrap();
        let ip_count = row["ip_count"].as_u64().unwrap() as usize;
        let blocked = row["blocked"].as_bool().unwrap();

        let expected: Vec<&str> = row["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let actual = email_mx::validate(Some(value), allowlist, ip_count, blocked);
        let actual = match actual {
            None => Vec::new(),
            Some(email_mx::Error::Invalid) => vec!["invalid"],
            Some(email_mx::Error::Unreachable) => vec!["unreachable"],
            Some(email_mx::Error::Blocked) => vec!["blocked"],
        };
        if actual != expected {
            divergences.push(format!(
                "{value:?} allowlist={allowlist:?} ips={ip_count} blocked={blocked}: \
                 ruby {expected:?}, port {actual:?}"
            ));
        }
    }
    assert!(divergences.is_empty(), "{divergences:#?}");
}

#[test]
fn email_mx_skips_a_blank_address() {
    assert_eq!(email_mx::validate(None, "", 0, true), None);
    assert_eq!(email_mx::validate(Some("   "), "", 0, true), None);
}

fn tag_manager(fixture: &Value) -> TagManager {
    TagManager::new(
        fixture["local_domain"].as_str().unwrap(),
        fixture["web_domain"].as_str().unwrap(),
    )
}

#[test]
fn existing_username_parse_matches_ruby() {
    let fixture = fixture();
    let tag_manager = tag_manager(&fixture);

    for row in fixture["existing_username_parse"].as_array().unwrap() {
        let value = row["value"].as_str().unwrap();
        let actual = existing_username::candidates(value, &tag_manager);
        let expected = row["candidates"].as_array().unwrap();

        assert_eq!(
            actual.len(),
            expected.len(),
            "candidate count for {value:?}"
        );
        for (candidate, expected) in actual.iter().zip(expected) {
            assert_eq!(
                candidate.source,
                expected["source"].as_str().unwrap(),
                "source for {value:?}"
            );
            assert_eq!(
                candidate.username,
                expected["username"].as_str().unwrap(),
                "username for {value:?}"
            );
            assert_eq!(
                candidate.domain.as_deref(),
                expected["domain"].as_str(),
                "domain for {value:?}"
            );
        }
    }
}

#[test]
fn existing_username_decision_matches_ruby() {
    let fixture = fixture();
    let tag_manager = tag_manager(&fixture);
    let not_found = fixture["existing_username_messages"]["not_found"]
        .as_str()
        .unwrap();
    let multiple_template = fixture["existing_username_messages"]["not_found_multiple"]
        .as_str()
        .unwrap();

    let mut divergences = Vec::new();
    for row in fixture["existing_username"].as_array().unwrap() {
        let value = row["value"].as_str().unwrap();
        let multiple = row["multiple"].as_bool().unwrap();
        let found_sources: Vec<&str> = row["found"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();

        let candidates = existing_username::candidates(value, &tag_manager);
        let found: Vec<bool> = candidates
            .iter()
            .map(|candidate| found_sources.contains(&candidate.source.as_str()))
            .collect();

        let actual = existing_username::validate(Some(value), &candidates, &found, multiple);
        let rendered = match actual {
            None => Vec::new(),
            Some(existing_username::Error::NotFound) => vec![not_found.to_owned()],
            Some(existing_username::Error::NotFoundMultiple(names)) => {
                vec![multiple_template.replace("%{usernames}", &names.join(", "))]
            }
        };

        let expected: Vec<String> = row["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        if rendered != expected {
            divergences.push(format!(
                "{value:?} multiple={multiple} found={found_sources:?}: \
                 ruby {expected:?}, port {rendered:?}"
            ));
        }
    }
    assert!(divergences.is_empty(), "{divergences:#?}");
}

#[test]
fn disallowed_hashtags_extraction_matches_ruby() {
    let fixture = fixture();
    for row in fixture["disallowed_hashtags"].as_array().unwrap() {
        let text = row["text"].as_str().unwrap();
        let expected: Vec<&str> = row["extracted"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            disallowed_hashtags::extracted_names(text),
            expected,
            "extract_hashtags({text:?})"
        );
    }
}

#[test]
fn disallowed_hashtags_gate_is_local_and_not_a_reblog() {
    let names = vec!["banned".to_owned()];
    assert!(disallowed_hashtags::validate(true, false, &names).is_some());
    assert_eq!(disallowed_hashtags::validate(false, false, &names), None);
    assert_eq!(disallowed_hashtags::validate(true, true, &names), None);
    assert_eq!(disallowed_hashtags::validate(false, true, &names), None);
    assert_eq!(disallowed_hashtags::validate(true, false, &[]), None);
}
