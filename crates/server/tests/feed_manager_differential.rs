use mastodon::app::lib::feed_manager::{
    filter_from_home, filter_from_tags, push_update_message, Crutches, FeedStatus, HomeFilter,
    ReblogFacts,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/feed_filter.jsonl"
);

fn set_i64(value: &Value) -> HashSet<i64> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect()
}

fn set_str(value: &Value) -> HashSet<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

fn vec_i64(value: &Value) -> Vec<i64> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect()
}

fn build_status(st: &Value) -> FeedStatus {
    let reblog = if st["reblog"].is_null() {
        None
    } else {
        Some(ReblogFacts {
            account_id: st["reblog"]["account_id"].as_i64().unwrap(),
            account_domain: st["reblog"]["account_domain"].as_str().map(str::to_owned),
        })
    };
    FeedStatus {
        id: st["id"].as_i64().unwrap(),
        account_id: st["account_id"].as_i64().unwrap(),
        account_domain: st["account_domain"].as_str().map(str::to_owned),
        reply: st["reply"].as_bool().unwrap(),
        in_reply_to_id: st["in_reply_to_id"].as_i64(),
        in_reply_to_account_id: st["in_reply_to_account_id"].as_i64(),
        is_reblog: st["is_reblog"].as_bool().unwrap(),
        reblog,
        reblog_of_id: st["reblog_of_id"].as_i64(),
        language: st["language"].as_str().map(str::to_owned),
    }
}

fn build_crutches(cr: &Value) -> Crutches {
    let active_mentions = cr["active_mentions"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.parse().unwrap(), vec_i64(v)))
        .collect::<HashMap<i64, Vec<i64>>>();
    let languages = cr["languages"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| {
            let langs = v
                .as_array()
                .unwrap()
                .iter()
                .map(|l| l.as_str().unwrap().to_owned())
                .collect();
            (k.parse().unwrap(), langs)
        })
        .collect::<HashMap<i64, Vec<String>>>();
    Crutches {
        active_mentions,
        following: set_i64(&cr["following"]),
        languages,
        hiding_reblogs: set_i64(&cr["hiding_reblogs"]),
        blocking: set_i64(&cr["blocking"]),
        muting: set_i64(&cr["muting"]),
        domain_blocking: set_str(&cr["domain_blocking"]),
        blocked_by: set_i64(&cr["blocked_by"]),
        exclusive_list_users: set_i64(&cr["exclusive_list_users"]),
    }
}

#[test]
fn feed_filters_match_ruby() {
    let body = std::fs::read_to_string(FIXTURE)
        .unwrap_or_else(|e| panic!("{FIXTURE}: {e} — regenerate the fixtures"));
    let rows: Vec<Value> = body
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 30, "feed_filter corpus changed size");

    for row in &rows {
        let label = row["label"].as_str().unwrap();
        let receiver_id = row["receiver_id"].as_i64().unwrap();
        let is_list = row["is_list"].as_bool().unwrap();
        let status = build_status(&row["status"]);
        let crutches = build_crutches(&row["crutches"]);

        let expected_home = match row["home"].as_str().unwrap() {
            "nil" => HomeFilter::Keep,
            "skip_home" => HomeFilter::SkipHome,
            "filter" => HomeFilter::Filter,
            other => panic!("unknown home outcome: {other}"),
        };
        assert_eq!(
            filter_from_home(&status, receiver_id, &crutches, is_list),
            expected_home,
            "filter_from_home: {label}"
        );
        assert_eq!(
            filter_from_tags(&status, receiver_id, &crutches),
            row["tags"].as_bool().unwrap_or(false),
            "filter_from_tags: {label}"
        );
    }
}

#[test]
fn push_update_keeps_the_hydrated_payload_as_json() {
    let payload = serde_json::json!({"id": "42", "content": "<p>hello</p>"});
    let raw = push_update_message(&payload, false);
    let message: Value = serde_json::from_str(&raw).expect("worker JSON");
    assert_eq!(message["event"], "update");
    assert_eq!(message["payload"], payload);
    assert!(message["payload"].is_object());

    assert!(
        raw.contains("\\u003cp\\u003ehello"),
        "the publish boundary must use the ActiveSupport encoder: {raw}"
    );
}
