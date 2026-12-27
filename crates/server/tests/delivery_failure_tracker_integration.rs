use chrono::{TimeZone, Utc};
use mastodon::app::lib::delivery_failure_tracker::{
    available, clear_failures, days, exhausted_deliveries_days, failures, track_failure,
    track_success, warning_domains, warning_domains_map, without_unavailable_from_db, Resolution,
};
use redis::AsyncCommands;

const DAY_HOST: &str = "delivery-tracker-days.integration.example";
const MINUTE_HOST: &str = "delivery-tracker-minutes.integration.example";
const ZERO_HOST: &str = "delivery-tracker-zero.integration.example";

#[tokio::test]
async fn stateful_tracker_matches_redis_and_unavailable_domain_behavior() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = crate::support::db::redis("redis://127.0.0.1:6379").await else {
        return;
    };

    for host in [DAY_HOST, MINUTE_HOST, ZERO_HOST] {
        let _: usize = redis
            .del(format!("exhausted_deliveries:{host}"))
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM unavailable_domains WHERE domain = ANY($1)")
        .bind([DAY_HOST, MINUTE_HOST, ZERO_HOST])
        .execute(&pool)
        .await
        .unwrap();

    for day in 1..=6 {
        track_failure(
            &pool,
            &mut redis,
            DAY_HOST,
            Resolution::Days,
            Utc.with_ymd_and_hms(2026, 7, day, 12, 0, 0).unwrap(),
        )
        .await
        .unwrap();
    }
    track_failure(
        &pool,
        &mut redis,
        DAY_HOST,
        Resolution::Days,
        Utc.with_ymd_and_hms(2026, 7, 6, 23, 59, 59).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(
        days(&mut redis, DAY_HOST, Resolution::Days).await.unwrap(),
        6
    );
    assert!(available(&pool, DAY_HOST).await.unwrap());

    track_failure(
        &pool,
        &mut redis,
        DAY_HOST,
        Resolution::Days,
        Utc.with_ymd_and_hms(2026, 7, 7, 0, 0, 0).unwrap(),
    )
    .await
    .unwrap();
    assert!(!available(&pool, DAY_HOST).await.unwrap());
    assert_eq!(
        exhausted_deliveries_days(&mut redis, DAY_HOST)
            .await
            .unwrap()
            .len(),
        7
    );
    assert!(!warning_domains(&pool, &mut redis)
        .await
        .unwrap()
        .contains(&DAY_HOST.to_owned()));
    assert!(without_unavailable_from_db(
        &pool,
        &[
            "https://delivery-tracker-days.integration.example/inbox",
            "https://good.example/inbox"
        ]
    )
    .await
    .unwrap()
    .iter()
    .eq([&"https://good.example/inbox"]));

    for minute in 0..5 {
        track_failure(
            &pool,
            &mut redis,
            MINUTE_HOST,
            Resolution::Minutes,
            Utc.with_ymd_and_hms(2026, 7, 22, 12, minute, 0).unwrap(),
        )
        .await
        .unwrap();
    }
    assert_eq!(failures(&mut redis, MINUTE_HOST).await.unwrap(), 5);
    assert!(!available(&pool, MINUTE_HOST).await.unwrap());
    assert!(days(&mut redis, MINUTE_HOST, Resolution::Minutes)
        .await
        .is_err());

    let warning_map = warning_domains_map(
        &pool,
        &mut redis,
        Some(vec![ZERO_HOST.to_owned(), DAY_HOST.to_owned()]),
    )
    .await
    .unwrap();
    assert!(warning_map.is_empty());

    track_success(&pool, &mut redis, DAY_HOST).await.unwrap();
    assert!(available(&pool, DAY_HOST).await.unwrap());
    assert_eq!(failures(&mut redis, DAY_HOST).await.unwrap(), 0);
    clear_failures(&mut redis, MINUTE_HOST).await.unwrap();

    sqlx::query("DELETE FROM unavailable_domains WHERE domain = ANY($1)")
        .bind([DAY_HOST, MINUTE_HOST, ZERO_HOST])
        .execute(&pool)
        .await
        .unwrap();
}
