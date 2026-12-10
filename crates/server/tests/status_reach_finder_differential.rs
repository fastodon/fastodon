use mastodon::app::lib::status_reach_finder::{
    apply_without_suspended, followers_scope, reached_account_ids, relay_included, FollowersScope,
    ReachStatus,
};
use mastodon::models::status::Visibility;
use serde_json::Value;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/status_reach.jsonl"
);

fn vec_i64(value: &Value) -> Vec<i64> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect()
}

fn build_status(st: &Value) -> ReachStatus {
    ReachStatus {
        is_reblog: st["is_reblog"].as_bool().unwrap(),
        visibility: Visibility::from_name(st["vis"].as_str().unwrap()).unwrap(),
        in_reply_to_account_id: st["in_reply_to_account_id"].as_i64(),
        quoted_account_id: st["quoted_account_id"].as_i64(),
        reblog_account_id: st["reblog_account_id"].as_i64(),
        in_reply_to_local_account: st["in_reply_to_local_account"].as_bool().unwrap(),
        mentioned_account_ids: vec_i64(&st["mentions"]),
        reblogs_account_ids: vec_i64(&st["reblogs"]),
        quotes_account_ids: vec_i64(&st["quotes"]),
        favourites_account_ids: vec_i64(&st["favourites"]),
        replies_account_ids: vec_i64(&st["replies"]),
    }
}

fn reached_to_json(reached: &[Option<i64>]) -> Value {
    Value::Array(
        reached
            .iter()
            .map(|id| match id {
                Some(v) => Value::from(*v),
                None => Value::Null,
            })
            .collect(),
    )
}

#[test]
fn status_reach_matches_ruby() {
    let body = std::fs::read_to_string(FIXTURE)
        .unwrap_or_else(|e| panic!("{FIXTURE}: {e} — regenerate the fixtures"));
    let rows: Vec<Value> = body
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 24, "status_reach corpus changed size");

    for row in &rows {
        let label = row["label"].as_str().unwrap();
        let unsafe_ = row["unsafe"].as_bool().unwrap();
        let status = build_status(&row["status"]);

        assert_eq!(
            reached_to_json(&reached_account_ids(&status, unsafe_)),
            row["reached"],
            "reached_account_ids: {label}"
        );

        let expected_branch = match row["followers_scope"].as_str().unwrap() {
            "author_and_thread" => FollowersScope::AuthorAndThread,
            "none" => FollowersScope::None,
            "author" => FollowersScope::Author,
            other => panic!("unknown followers_scope: {other}"),
        };
        assert_eq!(
            followers_scope(&status),
            expected_branch,
            "followers_scope: {label}"
        );

        assert_eq!(
            relay_included(&status),
            row["relay_included"].as_bool().unwrap(),
            "relay_included: {label}"
        );
        assert_eq!(
            apply_without_suspended(unsafe_),
            row["without_suspended_applied"].as_bool().unwrap(),
            "without_suspended_applied: {label}"
        );
    }
}
