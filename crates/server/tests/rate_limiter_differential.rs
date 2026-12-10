use mastodon::app::lib::rate_limiter::{
    expire_seconds, key, over_limit, remaining, reset_epoch, Family,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/rate_limiter.json")).expect("valid JSON")
}

fn family(name: &str) -> Family {
    match name {
        "follows" => Family::Follows,
        "statuses" => Family::Statuses,
        "reports" => Family::Reports,
        other => panic!("unknown family {other}"),
    }
}

#[test]
fn family_table_matches_constant() {
    let f = fixture();
    for (name, cfg) in f["families"].as_object().unwrap() {
        let fam = family(name);
        assert_eq!(fam.limit(), cfg["limit"].as_i64().unwrap(), "{name} limit");
        assert_eq!(
            fam.period(),
            cfg["period"].as_i64().unwrap(),
            "{name} period"
        );
    }
}

#[test]
fn arithmetic_matches_ruby() {
    let f = fixture();
    for case in f["arithmetic"].as_array().unwrap() {
        let fam = family(case["family"].as_str().unwrap());
        let by_id = case["by_id"].as_i64().unwrap();
        let now = case["now_epoch"].as_i64().unwrap();

        assert_eq!(key(by_id, fam, now), case["key"].as_str().unwrap(), "key");
        assert_eq!(
            expire_seconds(fam, now),
            case["expire_seconds"].as_i64().unwrap(),
            "expire"
        );
        assert_eq!(
            reset_epoch(fam, now),
            case["reset_epoch"].as_i64().unwrap(),
            "reset"
        );
    }
}

#[test]
fn remaining_and_over_limit_match_ruby() {
    let f = fixture();
    for case in f["remaining"].as_array().unwrap() {
        let fam = family(case["family"].as_str().unwrap());
        let count = case["count"].as_i64();
        assert_eq!(
            remaining(fam, count.unwrap_or(0)),
            case["remaining"].as_i64().unwrap(),
            "remaining"
        );
        assert_eq!(
            over_limit(fam, count),
            case["over_limit"].as_bool().unwrap(),
            "over_limit"
        );
    }
}
