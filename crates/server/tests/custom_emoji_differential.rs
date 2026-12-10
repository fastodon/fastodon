use mastodon::models::custom_emoji::{
    normalize_domain, scan_shortcodes, shortcode_format_valid, shortcode_valid,
    MAX_FEDERATED_SHORTCODE_SIZE, MAX_SHORTCODE_SIZE, MINIMUM_SHORTCODE_SIZE,
};
use serde_json::Value;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn rows(name: &str) -> Vec<Value> {
    crate::support::corpus::json_lines(&format!("{DIR}/{name}"))
}

#[test]
fn constants_match_ruby() {
    let c: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{DIR}/custom_emoji_constants.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        c["minimum"].as_u64().unwrap() as usize,
        MINIMUM_SHORTCODE_SIZE
    );
    assert_eq!(
        c["max_local"].as_u64().unwrap() as usize,
        MAX_SHORTCODE_SIZE
    );
    assert_eq!(
        c["max_federated"].as_u64().unwrap() as usize,
        MAX_FEDERATED_SHORTCODE_SIZE
    );
}

#[test]
fn scan_matches_ruby() {
    let mut count = 0;
    for row in rows("custom_emoji_scan.jsonl") {
        let text = row["text"].as_str().unwrap();
        let want: Vec<String> = row["shortcodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(scan_shortcodes(text), want, "text {text:?}");
        count += 1;
    }
    assert!(count >= 20, "scan corpus shrank: {count}");
}

#[test]
fn validation_matches_ruby() {
    let mut count = 0;
    for row in rows("custom_emoji_validate.jsonl") {
        let sc = row["shortcode"].as_str().unwrap();
        assert_eq!(
            shortcode_format_valid(sc),
            row["format"].as_bool().unwrap(),
            "format {sc:?}"
        );
        assert_eq!(
            shortcode_valid(sc, true),
            row["valid_local"].as_bool().unwrap(),
            "local {sc:?}"
        );
        assert_eq!(
            shortcode_valid(sc, false),
            row["valid_federated"].as_bool().unwrap(),
            "federated {sc:?}"
        );
        count += 1;
    }
    assert!(count >= 15, "validate corpus shrank: {count}");
}

#[test]
fn domain_normalize_matches_ruby() {
    for row in rows("custom_emoji_domain.jsonl") {
        let domain = row["domain"].as_str().unwrap();
        assert_eq!(
            normalize_domain(domain),
            row["normalized"].as_str().unwrap(),
            "domain {domain:?}"
        );
    }
}

#[test]
fn the_like_scopes_are_case_insensitive_and_only_one_is_escaped_upstream() {
    let raw = std::fs::read(format!("{DIR}/custom_emoji_scopes.json")).expect("scopes fixture");
    let fixture: Value = serde_json::from_slice(&raw).expect("JSON");

    for key in ["by_domain_and_subdomains", "search"] {
        let rows = fixture[key].as_array().expect(key);
        assert!(!rows.is_empty());
        for row in rows {
            let sql = row["sql"].as_str().expect("sql");
            assert!(sql.contains("ILIKE"), "{key}: {sql}");
            assert!(
                !sql.contains(" LIKE "),
                "{key} must not be case-sensitive: {sql}"
            );
        }
    }

    for row in fixture["sanitize_sql_like"].as_array().expect("sanitize") {
        let argument = row["argument"].as_str().expect("argument");
        let sanitized = row["sanitized"].as_str().expect("sanitized");
        assert_eq!(
            mastodon::models::application_record::sanitize_sql_like(argument),
            sanitized,
            "{argument:?}"
        );
    }

    let metacharacters = "ex_am%ple.com";
    let sanitized = mastodon::models::application_record::sanitize_sql_like(metacharacters);
    assert_ne!(
        sanitized, metacharacters,
        "the corpus must exercise escaping"
    );

    let domain_sql = fixture["by_domain_and_subdomains"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["argument"] == metacharacters)
        .and_then(|row| row["sql"].as_str())
        .expect("row");
    assert!(
        domain_sql.contains(&format!("'%.{metacharacters}'")),
        "upstream is escaping now; CLAUDE.md D58 no longer applies: {domain_sql}"
    );

    let search_sql = fixture["search"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["argument"] == metacharacters)
        .and_then(|row| row["sql"].as_str())
        .expect("row");
    assert!(
        search_sql.contains(&format!("'%{sanitized}%'")),
        "search should already escape: {search_sql}"
    );
}
