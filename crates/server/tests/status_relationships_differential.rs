use mastodon::app::presenters::status_relationships_presenter::{
    build, build_nil_account, Quote, Status,
};
use mastodon::models::custom_filter::{Action, CachedFilter, FilterResult};
use serde_json::Value;
use std::collections::HashMap;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/status_relationships.json")).expect("valid JSON")
}

fn opt_i64(v: &Value) -> Option<i64> {
    if v.is_null() {
        None
    } else {
        Some(v.as_i64().unwrap())
    }
}

fn opt_usize(v: &Value) -> Option<usize> {
    if v.is_null() {
        None
    } else {
        Some(v.as_u64().unwrap() as usize)
    }
}

fn build_arena(nodes: &[Value]) -> Vec<Status> {
    nodes
        .iter()
        .map(|n| {
            let quote = if n["quote"].is_null() {
                None
            } else {
                Some(Quote {
                    quoted_status_id: opt_i64(&n["quote"]["quoted_status_id"]),
                    quoted_status_idx: opt_usize(&n["quote"]["quoted_status_idx"]),
                })
            };
            Status {
                id: n["id"].as_i64().unwrap(),
                reblog_of_id: opt_i64(&n["reblog_of_id"]),
                account_id: n["account_id"].as_i64().unwrap(),
                visibility: n["visibility"].as_str().unwrap().to_owned(),
                conversation_id: opt_i64(&n["conversation_id"]),
                proper_idx: n["proper_idx"].as_u64().unwrap() as usize,
                quote,
                searchable_text: String::new(),
            }
        })
        .collect()
}

fn cached_filters(matching: &[i64]) -> Vec<CachedFilter> {
    if matching.is_empty() {
        return Vec::new();
    }
    vec![CachedFilter {
        id: 900,
        title: String::new(),
        action: Action::Warn,
        context: Vec::new(),
        expires_at: None,
        keywords: Vec::new(),
        status_ids: matching.to_vec(),
    }]
}

fn i64_vec(v: &Value) -> Vec<i64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_i64().unwrap())
        .collect()
}

fn expected_filters(v: &Value) -> HashMap<i64, Vec<FilterResult>> {
    v.as_object()
        .unwrap()
        .iter()
        .map(|(k, results)| {
            let key: i64 = k.parse().unwrap();
            let list = results
                .as_array()
                .unwrap()
                .iter()
                .map(|r| FilterResult {
                    filter_id: r["filter_id"].as_i64().unwrap(),
                    keyword_matches: r["keyword_matches"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|s| s.as_str().unwrap().to_owned())
                        .collect(),
                    status_matches: i64_vec(&r["status_matches"]),
                })
                .collect();
            (key, list)
        })
        .collect()
}

#[test]
fn presenter_matches_ruby() {
    let fixture = fixture();
    let scenarios = fixture["scenarios"].as_array().unwrap();
    assert!(scenarios.len() >= 11);

    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let arena = build_arena(scenario["nodes"].as_array().unwrap());
        let input: Vec<Option<usize>> = scenario["input"]
            .as_array()
            .unwrap()
            .iter()
            .map(opt_usize)
            .collect();
        let matching = i64_vec(&scenario["matching_ids"]);
        let expected = &scenario["expected"];

        let got = if scenario["current_account_id"].is_null() {
            build_nil_account()
        } else {
            let cur = scenario["current_account_id"].as_i64().unwrap();
            build(&arena, &input, cur, &cached_filters(&matching))
        };

        if expected["nil_account"].as_bool().unwrap() {
            assert!(got.status_ids.is_empty(), "{name}: nil status_ids");
            assert!(got.conversation_ids.is_empty(), "{name}: nil conv");
            assert!(got.pinnable_status_ids.is_empty(), "{name}: nil pin");
            assert!(got.filters_map.is_empty(), "{name}: nil filters");
            continue;
        }

        assert_eq!(
            got.status_ids,
            i64_vec(&expected["status_ids"]),
            "{name}: status_ids"
        );
        assert_eq!(
            got.conversation_ids,
            i64_vec(&expected["conversation_ids"]),
            "{name}: conversation_ids"
        );
        assert_eq!(
            got.pinnable_status_ids,
            i64_vec(&expected["pinnable_status_ids"]),
            "{name}: pinnable_status_ids"
        );
        assert_eq!(
            got.filters_map,
            expected_filters(&expected["filters_map"]),
            "{name}: filters_map"
        );
    }
}
