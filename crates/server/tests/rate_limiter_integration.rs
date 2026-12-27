use chrono::{TimeZone, Utc};
use mastodon::app::lib::rate_limiter::{Error, Family, RateLimiter};
use redis::AsyncCommands;

#[tokio::test]
async fn redis_counter_lifecycle_and_headers_match_upstream() {
    let Some(mut redis) = crate::support::db::redis("redis://127.0.0.1:6379").await else {
        return;
    };

    let now = Utc.with_ymd_and_hms(2026, 7, 22, 12, 34, 56).unwrap();
    let limiter = RateLimiter::new(9_700_001, Family::Statuses, now.timestamp());
    let _: usize = redis.del(limiter.redis_key()).await.unwrap();

    assert_eq!(
        limiter.record(&mut redis, now.timestamp()).await.unwrap(),
        1
    );
    let ttl: i64 = redis.ttl(limiter.redis_key()).await.unwrap();
    assert!(ttl > 0 && ttl <= Family::Statuses.period() + 1);

    let _: () = redis.set(limiter.redis_key(), 299).await.unwrap();
    assert_eq!(
        limiter.record(&mut redis, now.timestamp()).await.unwrap(),
        300
    );
    assert!(matches!(
        limiter.record(&mut redis, now.timestamp()).await,
        Err(Error::RateLimitExceeded)
    ));

    let headers = limiter.to_headers(&mut redis, now).await.unwrap();
    assert_eq!(headers.limit, "300");
    assert_eq!(headers.remaining, "0");
    assert_eq!(headers.reset, "2026-07-22T15:00:00.000000Z");

    assert_eq!(limiter.rollback(&mut redis).await.unwrap(), 299);
    let _: usize = redis.del(limiter.redis_key()).await.unwrap();
    assert_eq!(limiter.rollback(&mut redis).await.unwrap(), -1);
    let _: usize = redis.del(limiter.redis_key()).await.unwrap();
}
