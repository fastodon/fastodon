use std::collections::HashSet;

use crate::support::corpus::unhex_text;
use mastodon::app::lib::search_query_parser::parse;
use mastodon::app::lib::search_query_transformer::{Context, Indexes, Operator, Transformer};
use mastodon::app::services::statuses_search_service::request_body;
use serde_json::{json, Value};

struct FixtureContext {
    locales: HashSet<String>,
}

impl FixtureContext {
    fn new() -> Self {
        let locales = include_str!("fixtures/search_locales.txt")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_string)
            .collect();
        Self { locales }
    }
}

impl Context for FixtureContext {
    fn find_remote_account(&self, username: Option<&str>, domain: Option<&str>) -> Option<i64> {
        let username = username?;
        if username.to_lowercase().starts_with("missing") {
            return None;
        }
        let key = format!("{}@{}", username, domain.unwrap_or(""));
        Some((key.bytes().map(u64::from).sum::<u64>() % 1000) as i64)
    }

    fn current_account_id(&self) -> Option<i64> {
        Some(42)
    }

    fn is_local_domain(&self, domain: Option<&str>) -> bool {
        domain == Some("local.example")
    }

    fn user_time_zone(&self) -> Option<String> {
        None
    }

    fn supported_locales(&self) -> &HashSet<String> {
        &self.locales
    }

    fn statuses_index_name(&self) -> &str {
        "statuses"
    }

    fn public_statuses_index_name(&self) -> &str {
        "public_statuses"
    }
}

fn run(context: &FixtureContext, query: &str) -> Result<Value, &'static str> {
    let tree = parse(query).map_err(|_| "!PARSE_FAILED")?;
    let transformed = Transformer::new(context)
        .transform(query, &tree)
        .map_err(|_| "!ERROR:Date::Error")?;

    let clauses: Vec<Value> = transformed
        .clauses
        .iter()
        .map(|clause| {
            let op = match clause.operator {
                Operator::Must => "must",
                Operator::MustNot => "must_not",
                Operator::Filter => "filter",
                Operator::Flag => "flag",
            };
            match clause.flag_value() {
                Some(flag) => json!({ "op": op, "flag": flag }),
                None => {
                    let body = clause.to_query().expect("non-flag clauses serialize");
                    json!({
                        "op": op,
                        "query": serde_json::from_str::<Value>(&body.to_json_string())
                            .expect("valid JSON")
                    })
                }
            }
        })
        .collect();

    let indexes = match transformed.indexes() {
        Indexes::StatusesOnly => vec!["StatusesIndex"],
        Indexes::PublicOnly => vec!["PublicStatusesIndex"],
        Indexes::Both => vec!["PublicStatusesIndex", "StatusesIndex"],
    };

    Ok(json!({ "clauses": clauses, "indexes": indexes }))
}

#[test]
fn search_query_transformer_matches_ruby_except_for_declared_deviations() {
    let context = FixtureContext::new();
    let fixture = include_str!("fixtures/search_query_transformer.tsv");

    let mut checked = 0usize;
    let mut failures = Vec::new();
    let mut fixed_shortcode = 0usize;
    let mut fixed_nomethod = 0usize;

    for line in fixture.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (query_hex, expected_hex) = line.split_once('\t').expect("two columns");
        let query = unhex_text(query_hex);
        let expected = unhex_text(expected_hex);
        checked += 1;

        let actual = run(&context, &query);

        match expected.as_str() {
            "!PARSE_FAILED" => {
                if actual != Err("!PARSE_FAILED") {
                    failures.push(format!(
                        "{query:?}: expected a parse failure, got {actual:?}"
                    ));
                }
            }
            "!ERROR:Date::Error" => {
                if actual != Err("!ERROR:Date::Error") {
                    failures.push(format!("{query:?}: expected InvalidDate, got {actual:?}"));
                }
            }
            "!ERROR:RuntimeError" => match &actual {
                Ok(_) => fixed_shortcode += 1,
                Err(e) => failures.push(format!(
                    "{query:?}: port should have FIXED this upstream crash, got {e}"
                )),
            },
            "!ERROR:NoMethodError" => match &actual {
                Ok(_) | Err("!ERROR:Date::Error") => fixed_nomethod += 1,
                Err(e) => failures.push(format!(
                    "{query:?}: port should have FIXED this upstream crash, got {e}"
                )),
            },
            other if other.starts_with('!') => {
                failures.push(format!("{query:?}: unclassified upstream error {other}"));
            }
            _ => {
                let expected_value: Value = serde_json::from_str(&expected).expect("fixture JSON");
                match actual {
                    Ok(actual_value) if actual_value == expected_value => {}
                    Ok(actual_value) => failures.push(format!(
                        "{query:?}\n  ruby: {expected_value}\n  rust: {actual_value}"
                    )),
                    Err(e) => {
                        failures.push(format!("{query:?}: unexpected error {e}, ruby: {expected}"))
                    }
                }
            }
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} cases diverged:\n{}",
        failures.len(),
        failures
            .iter()
            .take(25)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );

    assert_eq!(
        fixed_shortcode, 26,
        "DEVIATION 9: expected 26 upstream shortcode crashes to be fixed"
    );
    assert_eq!(
        fixed_nomethod, 10,
        "DEVIATION 8/10: expected 10 upstream NoMethodError crashes to be fixed"
    );
    assert!(
        checked >= 550,
        "expected the full corpus, got {checked} cases"
    );
}

#[test]
fn status_search_request_matches_chewy_rendering() {
    let context = FixtureContext::new();
    let query = "hello -world has:media";
    let tree = parse(query).unwrap();
    let request = Transformer::new(&context)
        .transform(query, &tree)
        .unwrap()
        .request(&context);
    assert_eq!(
        request_body(&request, 5, 2),
        json!({
            "collapse": { "field": "id" },
            "sort": [{ "id": { "order": "desc" } }],
            "size": 5,
            "from": 2,
            "query": {
                "bool": {
                    "must": {
                        "multi_match": {
                            "type": "most_fields",
                            "query": "hello",
                            "fields": ["text", "text.stemmed"],
                            "operator": "and",
                        },
                    },
                    "must_not": {
                        "multi_match": {
                            "type": "most_fields",
                            "query": "world",
                            "fields": ["text", "text.stemmed"],
                            "operator": "and",
                        },
                    },
                    "filter": [
                        {
                            "bool": {
                                "should": [
                                    { "term": { "_index": "public_statuses" } },
                                    {
                                        "bool": {
                                            "must": [
                                                { "term": { "_index": "statuses" } },
                                                { "term": { "searchable_by": 42 } },
                                            ],
                                        },
                                    },
                                ],
                                "minimum_should_match": 1,
                            },
                        },
                        { "term": { "properties": "media" } },
                    ],
                },
            },
        })
    );
}
