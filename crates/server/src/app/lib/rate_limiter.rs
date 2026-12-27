use chrono::{DateTime, Duration, SecondsFormat, Utc};
use redis::AsyncCommands;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Follows,
    Statuses,
    Reports,
}

impl Family {
    pub fn name(self) -> &'static str {
        match self {
            Family::Follows => "follows",
            Family::Statuses => "statuses",
            Family::Reports => "reports",
        }
    }

    pub fn limit(self) -> i64 {
        match self {
            Family::Follows | Family::Reports => 400,
            Family::Statuses => 300,
        }
    }

    pub fn period(self) -> i64 {
        match self {
            Family::Follows | Family::Reports => 24 * 60 * 60,
            Family::Statuses => 3 * 60 * 60,
        }
    }
}

pub fn key(by_id: i64, family: Family, now_epoch: i64) -> String {
    let bucket = now_epoch / family.period();
    format!("rate_limit:{by_id}:{}:{bucket}", family.name())
}

pub fn expire_seconds(family: Family, now_epoch: i64) -> i64 {
    let period = family.period();
    period - (now_epoch % period) + 1
}

pub fn reset_epoch(family: Family, now_epoch: i64) -> i64 {
    let period = family.period();
    now_epoch + (period - (now_epoch % period))
}

pub fn remaining(family: Family, count: i64) -> i64 {
    family.limit() - count
}

pub fn over_limit(family: Family, count: Option<i64>) -> bool {
    count.is_some_and(|c| c >= family.limit())
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("rate limit exceeded")]
    RateLimitExceeded,
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
}

impl From<Error> for crate::error::AppError {
    fn from(error: Error) -> Self {
        match error {
            Error::RateLimitExceeded => Self::RateLimitExceeded,
            Error::Redis(error) => Self::Redis(error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headers {
    pub limit: String,
    pub remaining: String,
    pub reset: String,
}

/// `RateLimitable#record_rate_limit`, run `after_create ..., if: :rate_limit?`: a local
/// account's new record counts against its family's limit. True when it was counted.
pub async fn record_rate_limit(
    redis: &mut redis::aio::ConnectionManager,
    family: Family,
    account_id: i64,
    account_is_local: bool,
    rate_limit: bool,
    now_epoch: i64,
) -> Result<bool, Error> {
    if !(rate_limit && account_is_local) {
        return Ok(false);
    }
    RateLimiter::new(account_id, family, now_epoch)
        .record(redis, now_epoch)
        .await?;
    Ok(true)
}

#[derive(Debug, Clone)]
pub struct RateLimiter {
    family: Family,
    key: String,
}

impl RateLimiter {
    pub fn new(by_id: i64, family: Family, now_epoch: i64) -> Self {
        Self {
            family,
            key: key(by_id, family, now_epoch),
        }
    }

    pub fn redis_key(&self) -> &str {
        &self.key
    }

    pub async fn record(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now_epoch: i64,
    ) -> Result<i64, Error> {
        let count: Option<i64> = redis.get(&self.key).await?;
        if count.is_none() {
            let _: () = redis.set(&self.key, 0).await?;
            let _: bool = redis
                .expire(&self.key, expire_seconds(self.family, now_epoch))
                .await?;
        }
        if over_limit(self.family, count) {
            return Err(Error::RateLimitExceeded);
        }
        Ok(redis.incr(&self.key, 1_i64).await?)
    }

    pub async fn rollback(&self, redis: &mut redis::aio::ConnectionManager) -> Result<i64, Error> {
        Ok(redis.decr(&self.key, 1_i64).await?)
    }

    pub async fn to_headers(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
    ) -> Result<Headers, Error> {
        let count: Option<i64> = redis.get(&self.key).await?;
        let reset =
            now + Duration::seconds(self.family.period() - now.timestamp() % self.family.period());
        Ok(Headers {
            limit: self.family.limit().to_string(),
            remaining: remaining(self.family, count.unwrap_or(0)).to_string(),
            reset: reset.to_rfc3339_opts(SecondsFormat::Micros, true),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_table() {
        assert_eq!(
            (Family::Follows.limit(), Family::Follows.period()),
            (400, 86_400)
        );
        assert_eq!(
            (Family::Statuses.limit(), Family::Statuses.period()),
            (300, 10_800)
        );
        assert_eq!(
            (Family::Reports.limit(), Family::Reports.period()),
            (400, 86_400)
        );
    }

    #[test]
    fn key_buckets_by_window() {
        let a = key(42, Family::Statuses, 10_800 * 5 + 10);
        let b = key(42, Family::Statuses, 10_800 * 5 + 10_799);
        assert_eq!(a, "rate_limit:42:statuses:5");
        assert_eq!(a, b);
        assert_eq!(
            key(42, Family::Statuses, 10_800 * 6),
            "rate_limit:42:statuses:6"
        );
    }

    #[test]
    fn expiry_and_reset() {
        let now = 10_800 * 5 + 1_000;
        assert_eq!(expire_seconds(Family::Statuses, now), 10_800 - 1_000 + 1);
        assert_eq!(reset_epoch(Family::Statuses, now), 10_800 * 6);
    }

    #[test]
    fn remaining_and_over_limit() {
        assert_eq!(remaining(Family::Statuses, 12), 288);
        assert!(!over_limit(Family::Statuses, None));
        assert!(!over_limit(Family::Statuses, Some(299)));
        assert!(over_limit(Family::Statuses, Some(300)));
    }

    #[test]
    fn instance_key_is_fixed_at_construction() {
        let limiter = RateLimiter::new(42, Family::Statuses, 10_800 * 5 + 10_799);
        assert_eq!(limiter.redis_key(), "rate_limit:42:statuses:5");
    }
}
