use std::collections::BTreeMap;

use mastodon::support::redis_configuration as rc;
use serde_json::Value;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

fn env_from(json: &str) -> rc::Env {
    let value: Value = serde_json::from_str(json).expect("an env object");

    value
        .as_object()
        .expect("an object")
        .iter()
        .map(|(key, value)| {
            (
                key.clone(),
                value.as_str().expect("a string value").to_owned(),
            )
        })
        .collect::<BTreeMap<_, _>>()
}

#[test]
fn sentinel_parsing_matches_ruby_where_upstream_is_correct() {
    let corpus = rows("redis_sentinels.tsv");
    assert!(corpus.len() > 25, "corpus shrank to {}", corpus.len());

    let mut compared = 0;
    let mut ipv6_rows = 0;

    for row in &corpus {
        let list = (row[0] != "<nil>").then(|| row[0].as_str());
        let default_port: u16 = row[1].parse().expect("a port");
        let expected: Value = serde_json::from_str(&row[2]).expect("JSON");

        if list.is_some_and(|list| list.contains('[')) {
            ipv6_rows += 1;
            continue;
        }

        let actual = rc::parse_sentinels(list, default_port);

        match (&actual, &expected) {
            (None, Value::Null) => {}
            (Some(sentinels), Value::Array(items)) => {
                assert_eq!(sentinels.len(), items.len(), "count for {:?}", row[0]);

                for (sentinel, item) in sentinels.iter().zip(items) {
                    assert_eq!(
                        sentinel.host,
                        item["host"].as_str().unwrap_or_default(),
                        "host for {:?}",
                        row[0]
                    );
                    assert_eq!(
                        i64::from(sentinel.port),
                        item["port"].as_i64().expect("a port"),
                        "port for {:?}",
                        row[0]
                    );
                }
            }
            _ => panic!("{:?}: got {actual:?}, Ruby gave {expected}", row[0]),
        }

        compared += 1;
    }

    assert!(compared > 20, "only {compared} rows compared");
    assert!(ipv6_rows >= 4, "the IPv6 rows vanished from the corpus");
}

#[test]
fn bracketed_ipv6_sentinels_are_fixed_and_upstream_is_not() {
    let corpus = rows("redis_sentinels.tsv");

    let row = corpus
        .iter()
        .find(|row| row[0] == "[::1]:26379" && row[1] == "26379")
        .expect("the IPv6 case is in the corpus");

    let ruby: Value = serde_json::from_str(&row[2]).expect("JSON");
    assert_eq!(ruby[0]["host"], "[", "upstream stopped mangling; revisit");
    assert_eq!(ruby[0]["port"], 0);

    let parsed = rc::parse_sentinels(Some("[::1]:26379"), 26_379).expect("parsed");
    assert_eq!(parsed[0].host, "::1");
    assert_eq!(parsed[0].port, 26_379);
}

#[test]
fn construct_uri_matches_ruby() {
    let corpus = rows("redis_uri.tsv");
    assert!(corpus.len() > 14, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let host = &row[0];
        let optional = |cell: &str| (cell != "<nil>").then(|| cell.to_owned());

        let port = optional(&row[1]).map(|p| p.parse::<u16>().expect("a port"));
        let db = optional(&row[2]).map(|d| d.parse::<i64>().expect("a db"));
        let user = optional(&row[3]);
        let password = optional(&row[4]);

        let actual = rc::construct_uri(
            if host == "<nil>" { "" } else { host },
            port,
            db,
            user.as_deref(),
            password.as_deref(),
        )
        .unwrap_or_else(|_| Some("<Addressable::URI::InvalidURIError>".to_owned()));

        let expected = (row[5] != "<nil>").then(|| row[5].clone());

        assert_eq!(
            actual, expected,
            "construct_uri({host:?}, {:?}, {:?}, {:?}, {:?})",
            row[1], row[2], row[3], row[4]
        );
    }
}

#[test]
fn config_resolution_matches_ruby_where_upstream_survives() {
    let corpus = rows("redis_config.tsv");
    assert!(corpus.len() > 100, "corpus shrank to {}", corpus.len());

    let mut compared = 0;
    let mut crashes = 0;

    for row in &corpus {
        if row[1] == "sidekiq" {
            continue;
        }
        let expected_raw = &row[3];

        if expected_raw.contains("SystemStackError") {
            crashes += 1;
            continue;
        }

        let env = env_from(&row[2]);
        let expected: Value = serde_json::from_str(expected_raw).expect("JSON");
        let is_test = row[0] == "true";

        let config = match row[1].as_str() {
            "base" => rc::Config::base_in(&env, is_test),
            "cache" => rc::Config::cache_in(&env, is_test),
            other => panic!("unknown kind {other:?}"),
        };

        assert_eq!(
            config.url,
            expected["url"].as_str().unwrap_or_default(),
            "{} url for {}",
            row[1],
            row[2]
        );
        assert_eq!(
            config.driver.name(),
            expected["driver"].as_str().unwrap_or_default(),
            "{} driver for {}",
            row[1],
            row[2]
        );

        match (&config.sentinels, expected.get("name")) {
            (Some(sentinels), Some(name)) => {
                assert_eq!(sentinels.name, name.as_str().unwrap_or_default());
                assert_eq!(
                    sentinels.sentinels.len(),
                    expected["sentinels"].as_array().map_or(0, Vec::len),
                    "sentinel count for {}",
                    row[2]
                );
            }
            (None, None) => {}
            _ => panic!(
                "{} sentinels mismatch for {}: {:?} vs {expected}",
                row[1], row[2], config.sentinels
            ),
        }

        compared += 1;
    }

    assert!(compared > 40, "only {compared} rows compared");
    assert!(crashes >= 3, "the crashing rows vanished from the corpus");
}

#[test]
fn a_blank_host_crashes_upstream_and_is_fixed_here() {
    let corpus = rows("redis_config.tsv");

    let crashing: Vec<_> = corpus
        .iter()
        .filter(|row| row[1] != "sidekiq" && row[3].contains("SystemStackError"))
        .collect();

    assert!(
        !crashing.is_empty(),
        "upstream stopped crashing on a blank host; revisit CLAUDE.md D19"
    );

    for row in &crashing {
        let env = env_from(&row[2]);
        let is_test = row[0] == "true";

        let config = match row[1].as_str() {
            "base" => rc::Config::base_in(&env, is_test),
            "cache" => rc::Config::cache_in(&env, is_test),
            other => panic!("unknown kind {other:?}"),
        };

        assert_eq!(
            config.url, "redis://localhost:6379/0",
            "{} with {} should fall back to the defaults",
            row[1], row[2]
        );
    }
}

#[test]
fn the_corpus_covers_the_branches_that_matter() {
    let corpus = rows("redis_config.tsv");

    let has = |needle: &str| corpus.iter().any(|row| row[2].contains(needle));

    assert!(has("REDIS_URL"), "no explicit-URL case");
    assert!(has("REDIS_SENTINEL_MASTER"), "no sentinel case");
    assert!(has("REDIS_DRIVER"), "no driver case");

    let with_sentinels = corpus
        .iter()
        .filter(|row| row[0] == "false" && row[3].contains("\"name\""))
        .count();

    assert!(
        with_sentinels > 3,
        "only {with_sentinels} rows had sentinels"
    );
}
