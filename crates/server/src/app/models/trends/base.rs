use chrono::{DateTime, Datelike, TimeZone, Utc};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;

use crate::error::AppResult;

pub const USED_KEY_TTL_SECONDS: i64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    pub threshold: f64,
    pub review_threshold: i32,
    pub max_score_cooldown_seconds: i64,
    pub max_score_halflife_seconds: f64,
    pub score_halflife_seconds: f64,
    pub decay_threshold: f64,
}

pub fn used_key(prefix: &str, at_time: DateTime<Utc>) -> String {
    let beginning = Utc
        .with_ymd_and_hms(at_time.year(), at_time.month(), at_time.day(), 0, 0, 0)
        .single()
        .unwrap_or(at_time);
    format!("{prefix}:used:{}", beginning.timestamp())
}

pub async fn recently_used_ids(
    prefix: &str,
    redis: &mut ConnectionManager,
    at_time: DateTime<Utc>,
) -> AppResult<Vec<i64>> {
    Ok(redis.smembers(used_key(prefix, at_time)).await?)
}

pub async fn record_used_id(
    prefix: &str,
    redis: &mut ConnectionManager,
    id: i64,
    at_time: DateTime<Utc>,
) -> AppResult<()> {
    let key = used_key(prefix, at_time);
    let _: i64 = redis.sadd(&key, id).await?;
    let _: bool = redis.expire(&key, USED_KEY_TTL_SECONDS).await?;
    Ok(())
}

pub fn score(expected: f64, observed: f64, threshold: f64) -> f64 {
    if expected > observed || observed < threshold {
        0.0
    } else {
        (observed - expected).powi(2) / expected
    }
}

pub fn decayed(score: f64, elapsed_seconds: f64, halflife_seconds: f64) -> f64 {
    score * 0.5_f64.powf(elapsed_seconds / halflife_seconds)
}
