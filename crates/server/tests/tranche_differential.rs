use std::collections::BTreeMap;
use std::net::IpAddr;

use crate::support::corpus::unhex_text;
use mastodon::app::lib::fast_ip_map::FastIpMap;
use mastodon::app::lib::oauth_scope::Scope;
use mastodon::app::lib::private_address_check::private_address;
use mastodon::app::lib::signature_parser::{self, ParsingError};
use mastodon::vendor::cidr::Cidr;

fn rows(fixture: &str) -> impl Iterator<Item = (usize, Vec<&str>)> {
    fixture.lines().enumerate().filter_map(|(index, line)| {
        if line.trim().is_empty() || line.starts_with('#') {
            return None;
        }
        Some((index + 1, line.split('\t').collect()))
    })
}

#[test]
fn private_address_check_matches_ruby() {
    let fixture = include_str!("fixtures/private_address_check.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let text = unhex_text(columns[0]);
        let expected = columns[1] == "1";

        let address: IpAddr = text.parse().expect("fixture addresses are valid");
        let actual = private_address(address);

        if actual != expected {
            mismatches.push(format!(
                "  line {line}: {text} -> ruby={expected} rust={actual}"
            ));
        }
        checked += 1;
    }

    assert!(checked > 90, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} addresses classified differently to Ruby:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

const MAPS: &[&[&str]] = &[
    &["20.4.0.0/16", "145.22.30.0/24", "189.45.86.3"],
    &[],
    &["10.0.0.0/8"],
    &["1.2.3.4", "5.6.7.8"],
    &["10.0.0.0/24", "10.0.0.0/8", "10.0.0.0/16"],
    &["2001:db8::/32", "192.168.0.0/16", "::1"],
    &["0.0.0.0/0"],
];

#[test]
fn fast_ip_map_matches_ruby() {
    let fixture = include_str!("fixtures/fast_ip_map.tsv");
    let maps: Vec<FastIpMap> = MAPS
        .iter()
        .map(|entries| {
            entries
                .iter()
                .map(|entry| Cidr::parse(entry).expect("valid CIDR"))
                .collect()
        })
        .collect();

    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let index: usize = columns[0].parse().expect("map index");
        let query = unhex_text(columns[1]);
        let expected = columns[2] == "1";

        let address: IpAddr = query.parse().expect("fixture addresses are valid");
        let actual = maps[index].contains(address);

        if actual != expected {
            mismatches.push(format!(
                "  line {line}: map {index} query {query} -> ruby={expected} rust={actual}"
            ));
        }
        checked += 1;
    }

    assert!(checked > 100, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} lookups differ from Ruby:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

const DUPLICATE_KEY_INPUTS: &[&str] = &[
    r#"keyId="a",keyId="b""#,
    "algorithm=rsa,algorithm=hs2019",
    r#"a="1",b="2",a="3""#,
];

#[test]
fn signature_parser_matches_ruby_except_for_declared_deviations() {
    let fixture = include_str!("fixtures/signature_parser.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();
    let mut deviations_seen = vec![false; DUPLICATE_KEY_INPUTS.len()];

    for (line, columns) in rows(fixture) {
        let input = unhex_text(columns[0]);
        let expected = unhex_text(columns[1]);
        checked += 1;

        let actual = signature_parser::parse(&input);

        if let Some(index) = DUPLICATE_KEY_INPUTS.iter().position(|i| *i == input) {
            assert_eq!(
                expected, "!ERROR:Mastodon::SignatureVerificationError",
                "line {line}: {input:?} no longer raises the upstream class"
            );
            assert!(
                matches!(actual, Err(ParsingError::DuplicateKey(_))),
                "line {line}: {input:?} should be a DuplicateKey error, got {actual:?}"
            );
            deviations_seen[index] = true;
            continue;
        }

        match (&actual, expected.strip_prefix("!ERROR:")) {
            (Err(_), Some(class)) => {
                if class != "SignatureParser::ParsingError" {
                    mismatches.push(format!("  line {line}: {input:?} ruby raised {class}"));
                }
            }
            (Ok(params), None) => {
                let ruby: BTreeMap<String, String> =
                    serde_json::from_str(&expected).expect("fixture JSON");
                if *params != ruby {
                    mismatches.push(format!(
                        "  line {line}: {input:?}\n    ruby: {ruby:?}\n    rust: {params:?}"
                    ));
                }
            }
            (Ok(params), Some(class)) => mismatches.push(format!(
                "  line {line}: {input:?} ruby raised {class}, rust accepted {params:?}"
            )),
            (Err(err), None) => mismatches.push(format!(
                "  line {line}: {input:?} ruby accepted {expected}, rust raised {err:?}"
            )),
        }
    }

    assert!(checked > 35, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} headers differ from Ruby:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );

    let stale: Vec<_> = DUPLICATE_KEY_INPUTS
        .iter()
        .zip(&deviations_seen)
        .filter(|(_, seen)| !**seen)
        .map(|(input, _)| *input)
        .collect();
    assert!(
        stale.is_empty(),
        "declared deviations no longer occur (remove them): {stale:?}"
    );
}

#[derive(serde::Deserialize)]
struct RubyScope {
    namespace: Option<String>,
    term: String,
    access: String,
    key: String,
}

#[test]
fn oauth_scope_matches_ruby() {
    let fixture = include_str!("fixtures/oauth_scope.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let input = unhex_text(columns[0]);
        let expected = unhex_text(columns[1]);
        checked += 1;

        match (Scope::parse(&input), expected.strip_prefix("!ERROR:")) {
            (Err(_), Some(_)) => {}
            (Ok(scope), None) => {
                let ruby: RubyScope = serde_json::from_str(&expected).expect("fixture JSON");
                if scope.namespace() != ruby.namespace.as_deref()
                    || scope.term() != ruby.term
                    || scope.access() != ruby.access
                    || scope.key() != ruby.key
                {
                    mismatches.push(format!(
                        "  line {line}: {input:?}\n    ruby: namespace={:?} term={:?} access={:?} key={:?}\n    rust: namespace={:?} term={:?} access={:?} key={:?}",
                        ruby.namespace, ruby.term, ruby.access, ruby.key,
                        scope.namespace(), scope.term(), scope.access(), scope.key()
                    ));
                }
            }
            (Ok(scope), Some(class)) => mismatches.push(format!(
                "  line {line}: {input:?} ruby raised {class}, rust accepted term={:?} access={:?}",
                scope.term(),
                scope.access()
            )),
            (Err(err), None) => mismatches.push(format!(
                "  line {line}: {input:?} ruby accepted {expected}, rust rejected: {err:?}"
            )),
        }
    }

    assert!(checked > 50, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} scopes differ from Ruby:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn interaction_policy_matches_ruby() {
    use mastodon::app::lib::interaction_policy::InteractionPolicy;

    let fixture = include_str!("fixtures/interaction_policy.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let bitmap: u32 = columns[0].parse().expect("bitmap");
        let policy = InteractionPolicy::new(bitmap);
        checked += 1;

        for (half, columns_index, actual) in [
            ("automatic", 1, policy.automatic()),
            ("manual", 2, policy.manual()),
        ] {
            let (keys, missing) = columns[columns_index]
                .rsplit_once(',')
                .expect("keys,missing column");

            let expected_keys: Vec<&str> = if keys.is_empty() {
                Vec::new()
            } else {
                keys.split('|').collect()
            };
            let expected_missing = missing == "true";

            if actual.as_keys() != expected_keys || actual.missing() != expected_missing {
                mismatches.push(format!(
                    "  line {line}: bitmap {bitmap} {half}\n    ruby: keys={expected_keys:?} missing={expected_missing}\n    rust: keys={:?} missing={}",
                    actual.as_keys(),
                    actual.missing()
                ));
            }
        }
    }

    assert!(checked > 4000, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} bitmaps differ from Ruby:\n{}",
        mismatches.len(),
        mismatches
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn tag_manager_domain_predicates_match_ruby() {
    use mastodon::app::lib::tag_manager::TagManager;

    let fixture = include_str!("fixtures/tag_manager_domains.tsv");

    let configured = |key: &str| {
        fixture
            .lines()
            .find_map(|line| line.strip_prefix(&format!("# {key}=")))
            .unwrap_or_else(|| panic!("fixture header is missing {key}"))
            .trim()
    };
    let manager = TagManager::new(configured("local_domain"), configured("web_domain"));

    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let domain = if columns[0] == "NIL" {
            None
        } else {
            Some(unhex_text(columns[0]))
        };
        let expected_web = columns[1] == "1";
        let expected_local = columns[2] == "1";
        checked += 1;

        let actual_web = manager.web_domain(domain.as_deref());
        let actual_local = manager.local_domain(domain.as_deref());

        if actual_web != expected_web || actual_local != expected_local {
            mismatches.push(format!(
                "  line {line}: {domain:?}\n    ruby: web={expected_web} local={expected_local}\n    rust: web={actual_web} local={actual_local}"
            ));
        }
    }

    assert!(checked > 50, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} domains classified differently to Ruby:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn sanitize_allowlists_match_the_frozen_config() {
    use mastodon::support::sanitize_config::{
        ADDED_ANCHOR_ATTRIBUTES, ALLOWED_ATTRIBUTES, ALLOWED_ELEMENTS, HTTP_PROTOCOLS,
        LINK_PROTOCOLS,
    };

    let fixture = include_str!("fixtures/sanitize_config.tsv");
    let value = |key: &str| -> String {
        rows(fixture)
            .find(|(_, columns)| columns[0] == key)
            .map(|(_, columns)| unhex_text(columns[1]))
            .unwrap_or_else(|| panic!("fixture has no key {key}"))
    };

    assert_eq!(value("elements"), ALLOWED_ELEMENTS.join(" "), "elements");
    assert_eq!(
        value("link_protocols"),
        LINK_PROTOCOLS.join(" "),
        "link protocols"
    );
    assert_eq!(
        value("http_protocols"),
        HTTP_PROTOCOLS.join(" "),
        "http protocols"
    );

    for (element, attributes) in ALLOWED_ATTRIBUTES {
        let key = if element == "__all__" {
            "attributes_all".to_string()
        } else {
            format!("attributes_{element}")
        };
        assert_eq!(
            value(&key),
            attributes.join(" "),
            "attributes for {element}"
        );
    }

    let added = ADDED_ANCHOR_ATTRIBUTES
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("|");
    assert_eq!(value("add_attributes_a"), added, "add_attributes for a");
}

#[test]
fn sanitize_href_scheme_matches_ruby() {
    use mastodon::support::sanitize_config::{href_is_linkable, scheme_of};

    let fixture = include_str!("fixtures/sanitize_href.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let href = if columns[0] == "NIL" {
            None
        } else {
            Some(unhex_text(columns[0]))
        };
        let expected_scheme = if columns[1] == "RELATIVE" {
            None
        } else {
            Some(unhex_text(columns[1]))
        };
        let expected_linkable = columns[2] == "1";
        checked += 1;

        let actual_scheme = scheme_of(href.as_deref());
        let actual_linkable = href_is_linkable(href.as_deref());

        if actual_scheme != expected_scheme || actual_linkable != expected_linkable {
            mismatches.push(format!(
                "  line {line}: {href:?}\n    ruby: scheme={expected_scheme:?} linkable={expected_linkable}\n    rust: scheme={actual_scheme:?} linkable={actual_linkable}"
            ));
        }
    }

    assert!(checked > 40, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} hrefs differ from Ruby:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn sanitize_class_filtering_matches_ruby() {
    use mastodon::support::sanitize_config::filter_class;

    let fixture = include_str!("fixtures/sanitize_class.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let (input, expected) = if columns[0] == "NIL" {
            (None, None)
        } else {
            (Some(unhex_text(columns[0])), Some(unhex_text(columns[1])))
        };
        checked += 1;

        let actual = filter_class(input.as_deref());
        if actual != expected {
            mismatches.push(format!(
                "  line {line}: {input:?}\n    ruby: {expected:?}\n    rust: {actual:?}"
            ));
        }
    }

    assert!(checked > 40, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} class values differ from Ruby:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn sanitize_engine_config_matches_the_merged_config() {
    use mastodon::support::sanitize_config::{REMOVE_CONTENTS, WHITESPACE_ELEMENTS};

    let fixture = include_str!("fixtures/sanitize_engine_config.tsv");
    let value = |key: &str| -> String {
        rows(fixture)
            .find(|(_, columns)| columns[0] == key)
            .map(|(_, columns)| unhex_text(columns[1]))
            .unwrap_or_else(|| panic!("fixture has no key {key}"))
    };

    let mut whitespace = WHITESPACE_ELEMENTS.to_vec();
    whitespace.sort_unstable();
    assert_eq!(value("whitespace_elements"), whitespace.join(" "));

    let mut remove = REMOVE_CONTENTS.to_vec();
    remove.sort_unstable();
    assert_eq!(value("remove_contents"), remove.join(" "));

    assert_eq!(value("allow_comments"), "false");
    assert_eq!(value("protocols_empty"), "true");
}

#[test]
fn sanitize_element_attributes_match_ruby() {
    use mastodon::support::sanitize_config::allowed_attributes;

    let fixture = include_str!("fixtures/sanitize_element_attributes.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let element = columns[0];
        let expected = unhex_text(columns[1]);
        checked += 1;

        let actual = allowed_attributes(element).join(" ");
        if actual != expected {
            mismatches.push(format!(
                "  line {line}: {element}\n    ruby: {expected:?}\n    rust: {actual:?}"
            ));
        }
    }

    assert_eq!(checked, 20, "expected one row per allowed element");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} elements differ from Ruby:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn sanitize_libxml_escaping_matches_ruby() {
    use mastodon::support::sanitize_config::escape_unsafe_libxml;

    let fixture = include_str!("fixtures/sanitize_libxml_escape.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let value = unhex_text(columns[0]);
        let expected = unhex_text(columns[1]);
        checked += 1;

        let actual = escape_unsafe_libxml(&value);
        if actual != expected {
            mismatches.push(format!(
                "  line {line}: {value:?}\n    ruby: {expected:?}\n    rust: {actual:?}"
            ));
        }
    }

    assert!(checked > 12, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} values escape differently:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn extractor_matches_ruby() {
    use mastodon::app::lib::extractor::{extract_hashtags, extract_mentions};

    let fixture = include_str!("fixtures/extractor.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let text = unhex_text(columns[0]);
        let expected_mentions = unhex_text(columns[1]);
        let expected_hashtags = unhex_text(columns[2]);
        checked += 1;

        let actual_mentions = extract_mentions(&text)
            .iter()
            .map(|m| format!("{}:{},{}", m.screen_name, m.indices[0], m.indices[1]))
            .collect::<Vec<_>>()
            .join("|");

        let actual_hashtags = extract_hashtags(&text)
            .iter()
            .map(|h| format!("{}:{},{}", h.hashtag, h.indices[0], h.indices[1]))
            .collect::<Vec<_>>()
            .join("|");

        if actual_mentions != expected_mentions {
            mismatches.push(format!(
                "  line {line} mentions {text:?}\n    ruby: {expected_mentions:?}\n    rust: {actual_mentions:?}"
            ));
        }
        if actual_hashtags != expected_hashtags {
            mismatches.push(format!(
                "  line {line} hashtags {text:?}\n    ruby: {expected_hashtags:?}\n    rust: {actual_hashtags:?}"
            ));
        }
    }

    assert!(checked > 90, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} divergences over {checked} texts:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn normalize_domain_matches_ruby() {
    use mastodon::vendor::addressable_host::normalize_domain;

    let fixture = include_str!("fixtures/tag_manager_domains.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let domain = if columns[0] == "NIL" {
            None
        } else {
            Some(unhex_text(columns[0]))
        };
        let expected = unhex_text(columns[3]);
        checked += 1;

        let actual = match normalize_domain(domain.as_deref()) {
            Ok(None) => "nil".to_string(),
            Ok(Some(value)) => format!("{value:?}"),
            Err(_) => "!ERROR".to_string(),
        };

        let matches = if expected.starts_with("!ERROR") {
            actual == "!ERROR"
        } else {
            actual == expected
        };

        if !matches {
            mismatches.push(format!(
                "  line {line}: {domain:?}\n    ruby: {expected}\n    rust: {actual}"
            ));
        }
    }

    assert!(checked > 50, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} domains normalize differently:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn local_url_matches_ruby() {
    use mastodon::app::lib::tag_manager::TagManager;

    let fixture = include_str!("fixtures/tag_manager_urls.tsv");
    let web_domain = fixture
        .lines()
        .find_map(|line| line.strip_prefix("# web_domain="))
        .expect("fixture header has web_domain")
        .trim();
    let manager = TagManager::new(web_domain, web_domain);

    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let url = unhex_text(columns[0]);
        let expected = columns[1] == "1";
        checked += 1;

        let actual = manager.local_url(&url);
        if actual != expected {
            mismatches.push(format!(
                "  line {line}: {url:?} ruby={expected} rust={actual}"
            ));
        }
    }

    assert!(checked > 35, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} urls classified differently:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
