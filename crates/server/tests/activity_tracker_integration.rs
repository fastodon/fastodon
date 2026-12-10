use chrono::{TimeZone, Utc};
use mastodon::app::lib::activity_tracker::{ActivityTracker, Kind, EXPIRE_AFTER};
use serde_json::Value;

#[tokio::test]
async fn basic_and_unique_trackers_match_redis_behavior() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/activity_tracker.json")).unwrap();
    let Ok(mut redis) = mastodon::config::redis::connect().await else {
        return;
    };
    let basic_prefix = "codex:activity_tracker:basic";
    let unique_prefix = "codex:activity_tracker:unique";
    let dates = [
        Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 1, 2, 12, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 1, 3, 12, 0, 0).unwrap(),
    ];
    let basic_keys = [
        format!("{basic_prefix}:1767225600"),
        format!("{basic_prefix}:1767312000"),
        format!("{basic_prefix}:1767398400"),
        format!("{basic_prefix}:1"),
    ];
    let unique_keys = [
        format!("{unique_prefix}:1767225600"),
        format!("{unique_prefix}:1767312000"),
        format!("{unique_prefix}:1767398400"),
        format!("{unique_prefix}:1"),
    ];
    redis::cmd("DEL")
        .arg(&basic_keys)
        .arg(&unique_keys)
        .query_async::<i64>(&mut redis)
        .await
        .unwrap();

    let basic = ActivityTracker::new(basic_prefix, Kind::Basic);
    basic.add(&mut redis, "2", dates[0]).await.unwrap();
    basic.add(&mut redis, "3", dates[1]).await.unwrap();
    redis::cmd("SET")
        .arg(&basic_keys[3])
        .arg(7)
        .query_async::<()>(&mut redis)
        .await
        .unwrap();

    let unique = ActivityTracker::new(unique_prefix, Kind::Unique);
    unique.add(&mut redis, "a", dates[0]).await.unwrap();
    unique.add(&mut redis, "b", dates[0]).await.unwrap();
    unique.add(&mut redis, "b", dates[1]).await.unwrap();
    unique.add(&mut redis, "c", dates[1]).await.unwrap();
    redis::cmd("PFADD")
        .arg(&unique_keys[3])
        .arg("z")
        .query_async::<i64>(&mut redis)
        .await
        .unwrap();

    assert_eq!(
        basic.get(&mut redis, dates[0], dates[2]).await.unwrap(),
        [
            (dates[0].date_naive(), 2),
            (dates[1].date_naive(), 3),
            (dates[2].date_naive(), 0)
        ]
    );
    assert_eq!(
        unique.get(&mut redis, dates[0], dates[2]).await.unwrap(),
        [
            (dates[0].date_naive(), 2),
            (dates[1].date_naive(), 2),
            (dates[2].date_naive(), 0)
        ]
    );
    assert_eq!(
        basic.sum(&mut redis, dates[0], dates[2]).await.unwrap(),
        fixture["basic_sum"].as_i64().unwrap()
    );
    assert_eq!(
        unique.sum(&mut redis, dates[0], dates[2]).await.unwrap(),
        fixture["unique_sum"].as_i64().unwrap()
    );
    assert_eq!(EXPIRE_AFTER, fixture["expire_after"].as_i64().unwrap());
    assert_eq!(
        basic.sum(&mut redis, dates[0], dates[0]).await.unwrap(),
        fixture["basic_single_day_sum"].as_i64().unwrap()
    );
    assert_eq!(
        unique.sum(&mut redis, dates[0], dates[0]).await.unwrap(),
        fixture["unique_single_day_sum"].as_i64().unwrap()
    );
    for (key, tracker) in [
        ("empty_basic_error", &basic),
        ("empty_unique_error", &unique),
    ] {
        assert_eq!(fixture[key][0], "Redis::CommandError");
        assert!(fixture[key][1]
            .as_str()
            .unwrap()
            .starts_with("ERR wrong number of arguments"));
        let error = tracker
            .sum(&mut redis, dates[1], dates[0])
            .await
            .expect_err(key);
        assert!(
            error.to_string().contains("wrong number of arguments"),
            "{error}"
        );
    }
    for key in [&basic_keys[0], &unique_keys[0]] {
        let ttl: i64 = redis::cmd("TTL")
            .arg(key)
            .query_async(&mut redis)
            .await
            .unwrap();
        assert!((EXPIRE_AFTER - 2..=EXPIRE_AFTER).contains(&ttl), "{ttl}");
    }

    redis::cmd("DEL")
        .arg(&basic_keys)
        .arg(&unique_keys)
        .query_async::<i64>(&mut redis)
        .await
        .unwrap();
}
