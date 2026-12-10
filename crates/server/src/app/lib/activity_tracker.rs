use std::collections::HashSet;

use chrono::{DateTime, Datelike, NaiveDate, Utc};

pub const EXPIRE_AFTER: i64 = 15_778_476;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Basic,
    Unique,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityTracker {
    prefix: String,
    kind: Kind,
}

impl ActivityTracker {
    pub fn new(prefix: impl Into<String>, kind: Kind) -> Self {
        Self {
            prefix: prefix.into(),
            kind,
        }
    }

    pub async fn add(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        value: &str,
        at_time: DateTime<Utc>,
    ) -> redis::RedisResult<()> {
        let key = self.key_at(at_time.date_naive());
        match self.kind {
            Kind::Basic => {
                redis::cmd("INCRBY")
                    .arg(&key)
                    .arg(value)
                    .query_async::<i64>(redis)
                    .await?;
            }
            Kind::Unique => {
                redis::cmd("PFADD")
                    .arg(&key)
                    .arg(value)
                    .query_async::<i64>(redis)
                    .await?;
            }
        }
        redis::cmd("EXPIRE")
            .arg(key)
            .arg(EXPIRE_AFTER)
            .query_async::<bool>(redis)
            .await?;
        Ok(())
    }

    pub async fn get(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        start_at: DateTime<Utc>,
        end_at: DateTime<Utc>,
    ) -> redis::RedisResult<Vec<(NaiveDate, i64)>> {
        let mut date = start_at.date_naive();
        let end = end_at.date_naive();
        let mut values = Vec::new();
        while date <= end {
            let key = self.key_at(date);
            let value = match self.kind {
                Kind::Basic => redis::cmd("GET")
                    .arg(key)
                    .query_async::<Option<i64>>(redis)
                    .await?
                    .unwrap_or(0),
                Kind::Unique => {
                    redis::cmd("PFCOUNT")
                        .arg(key)
                        .query_async::<i64>(redis)
                        .await?
                }
            };
            values.push((date, value));
            date = date.succ_opt().expect("a following date exists");
        }
        Ok(values)
    }

    pub async fn sum(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        start_at: DateTime<Utc>,
        end_at: DateTime<Utc>,
    ) -> redis::RedisResult<i64> {
        let mut date = start_at.date_naive();
        let end = end_at.date_naive();
        let mut keys = Vec::new();
        let mut seen = HashSet::new();
        while date <= end {
            for key in [self.key_at(date), self.legacy_key_at(date)] {
                if seen.insert(key.clone()) {
                    keys.push(key);
                }
            }
            date = date.succ_opt().expect("a following date exists");
        }
        match self.kind {
            Kind::Basic => {
                let values: Vec<Option<i64>> =
                    redis::cmd("MGET").arg(keys).query_async(redis).await?;
                Ok(values.into_iter().flatten().sum())
            }
            Kind::Unique => redis::cmd("PFCOUNT").arg(keys).query_async(redis).await,
        }
    }

    fn key_at(&self, date: NaiveDate) -> String {
        let timestamp = date
            .and_hms_opt(0, 0, 0)
            .expect("midnight exists")
            .and_utc()
            .timestamp();
        format!("{}:{timestamp}", self.prefix)
    }

    fn legacy_key_at(&self, date: NaiveDate) -> String {
        format!("{}:{}", self.prefix, date.iso_week().week())
    }
}

pub async fn increment(
    redis: &mut redis::aio::ConnectionManager,
    prefix: &str,
) -> redis::RedisResult<()> {
    ActivityTracker::new(prefix, Kind::Basic)
        .add(redis, "1", Utc::now())
        .await
}

pub async fn record(
    redis: &mut redis::aio::ConnectionManager,
    prefix: &str,
    value: &str,
) -> redis::RedisResult<()> {
    ActivityTracker::new(prefix, Kind::Unique)
        .add(redis, value, Utc::now())
        .await
}
