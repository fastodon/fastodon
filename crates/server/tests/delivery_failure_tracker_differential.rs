use std::collections::HashSet;

use mastodon::app::lib::delivery_failure_tracker::{
    host_for, parse_exhausted_dates, reached_failure_threshold, without_unavailable, Resolution,
    THRESHOLD_DAYS, THRESHOLD_MINUTES,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/delivery_failure_tracker.json"))
        .expect("valid JSON")
}

#[test]
fn thresholds_match_the_constant() {
    let f = fixture();
    assert_eq!(
        THRESHOLD_DAYS as i64,
        f["failure_thresholds"]["days"].as_i64().unwrap()
    );
    assert_eq!(
        THRESHOLD_MINUTES as i64,
        f["failure_thresholds"]["minutes"].as_i64().unwrap()
    );
    assert!(!reached_failure_threshold(
        THRESHOLD_DAYS - 1,
        Resolution::Days
    ));
    assert!(reached_failure_threshold(
        THRESHOLD_MINUTES,
        Resolution::Minutes
    ));
}

#[test]
fn host_extraction_matches_ruby() {
    let f = fixture();
    for case in f["host_cases"].as_array().unwrap() {
        let url = case["url"].as_str().unwrap();
        if case.get("error").is_some() {
            let _ = host_for(url);
        } else {
            let want = case["host"].as_str();
            assert_eq!(host_for(url).as_deref(), want, "host_for({url:?})");
        }
    }
}

#[test]
fn without_unavailable_matches_ruby() {
    let f = fixture();
    let unavailable: HashSet<&str> = ["bad.example", "gone.example"].into_iter().collect();
    for case in f["without_unavailable"].as_array().unwrap() {
        let urls: Vec<&str> = case["urls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let want: Vec<&str> = case["kept"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let got = without_unavailable(&urls, |host| unavailable.contains(host));
        assert_eq!(got, want, "without_unavailable({urls:?})");
    }
}

#[test]
fn date_parse_matches_ruby() {
    let f = fixture();
    for case in f["date_cases"].as_array().unwrap() {
        let members: Vec<&str> = case["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let want: Vec<(i64, i64, i64)> = case["dates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                let t = d.as_array().unwrap();
                (
                    t[0].as_i64().unwrap(),
                    t[1].as_i64().unwrap(),
                    t[2].as_i64().unwrap(),
                )
            })
            .collect();
        assert_eq!(parse_exhausted_dates(&members), want, "dates({members:?})");
    }
}
