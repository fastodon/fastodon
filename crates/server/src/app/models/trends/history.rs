use chrono::{DateTime, Days, NaiveDate, TimeZone, Utc};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;

use crate::error::AppResult;

pub const EXPIRE_AFTER_SECS: i64 = 14 * 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Day {
    prefix: String,
    id: i64,
    day: DateTime<Utc>,
}

impl Day {
    pub fn new(prefix: impl Into<String>, id: i64, day: DateTime<Utc>) -> Self {
        let date = day.date_naive();
        let day = Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).expect("midnight is valid"));
        Self {
            prefix: prefix.into(),
            id,
            day,
        }
    }

    pub fn day(&self) -> DateTime<Utc> {
        self.day
    }

    pub fn key_prefix(&self) -> String {
        format!(
            "activity:{}:{}:{}",
            self.prefix,
            self.id,
            self.day.timestamp()
        )
    }

    pub fn accounts_key(&self) -> String {
        format!("{}:accounts", self.key_prefix())
    }

    pub fn uses_key(&self) -> String {
        self.key_prefix()
    }

    pub async fn accounts(&self, redis: &mut ConnectionManager) -> AppResult<i64> {
        Ok(redis::cmd("PFCOUNT")
            .arg(self.accounts_key())
            .query_async(redis)
            .await?)
    }

    pub async fn uses(&self, redis: &mut ConnectionManager) -> AppResult<i64> {
        let value: Option<String> = redis.get(self.uses_key()).await?;
        Ok(value.and_then(|value| value.parse().ok()).unwrap_or(0))
    }

    pub async fn add(
        &self,
        redis: &mut ConnectionManager,
        value: impl redis::ToRedisArgs,
    ) -> AppResult<()> {
        let uses = self.uses_key();
        let accounts = self.accounts_key();
        let mut pipeline = redis::pipe();
        pipeline
            .cmd("INCRBY")
            .arg(&uses)
            .arg(1)
            .ignore()
            .cmd("PFADD")
            .arg(&accounts)
            .arg(value)
            .ignore()
            .cmd("EXPIRE")
            .arg(&uses)
            .arg(EXPIRE_AFTER_SECS)
            .ignore()
            .cmd("EXPIRE")
            .arg(&accounts)
            .arg(EXPIRE_AFTER_SECS)
            .ignore();
        pipeline.query_async::<()>(redis).await?;
        Ok(())
    }

    pub async fn as_json(&self, redis: &mut ConnectionManager) -> AppResult<serde_json::Value> {
        Ok(serde_json::json!({
            "day": self.day.timestamp().to_string(),
            "accounts": self.accounts(redis).await?.to_string(),
            "uses": self.uses(redis).await?.to_string(),
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aggregate {
    days: Vec<Day>,
}

impl Aggregate {
    pub fn new(prefix: &str, id: i64, dates: impl IntoIterator<Item = NaiveDate>) -> Self {
        let days = dates
            .into_iter()
            .map(|date| {
                Day::new(
                    prefix,
                    id,
                    Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).expect("midnight is valid")),
                )
            })
            .collect();
        Self { days }
    }

    pub async fn uses(&self, redis: &mut ConnectionManager) -> AppResult<i64> {
        if self.days.is_empty() {
            return Ok(0);
        }
        let keys: Vec<String> = self.days.iter().map(Day::uses_key).collect();
        let values: Vec<Option<String>> = redis::cmd("MGET").arg(keys).query_async(redis).await?;
        Ok(values
            .into_iter()
            .flatten()
            .filter_map(|value| value.parse::<i64>().ok())
            .sum())
    }

    pub async fn accounts(&self, redis: &mut ConnectionManager) -> AppResult<i64> {
        if self.days.is_empty() {
            return Ok(0);
        }
        let keys: Vec<String> = self.days.iter().map(Day::accounts_key).collect();
        Ok(redis::cmd("PFCOUNT").arg(keys).query_async(redis).await?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    prefix: String,
    id: i64,
}

impl History {
    pub fn new(prefix: impl Into<String>, id: i64) -> Self {
        Self {
            prefix: prefix.into(),
            id,
        }
    }

    pub fn get(&self, date: DateTime<Utc>) -> Day {
        Day::new(self.prefix.clone(), self.id, date)
    }

    pub async fn add(
        &self,
        redis: &mut ConnectionManager,
        account_id: i64,
        at_time: DateTime<Utc>,
    ) -> AppResult<()> {
        self.get(at_time).add(redis, account_id).await
    }

    pub fn aggregate(&self, dates: impl IntoIterator<Item = NaiveDate>) -> Aggregate {
        Aggregate::new(&self.prefix, self.id, dates)
    }

    pub fn days(&self, now: DateTime<Utc>) -> Vec<Day> {
        (0_u64..7)
            .map(|offset| {
                let date = now
                    .date_naive()
                    .checked_sub_days(Days::new(offset))
                    .expect("seven-day subtraction is representable");
                self.get(
                    Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).expect("midnight is valid")),
                )
            })
            .collect()
    }

    pub async fn as_json(
        &self,
        redis: &mut ConnectionManager,
        now: DateTime<Utc>,
    ) -> AppResult<serde_json::Value> {
        // Each day's `accounts` and `uses`, read in one round trip.
        let days = self.days(now);
        let mut pipeline = redis::pipe();
        for day in &days {
            pipeline
                .cmd("PFCOUNT")
                .arg(day.accounts_key())
                .get(day.uses_key());
        }
        let values: Vec<(i64, Option<String>)> = pipeline.query_async(redis).await?;
        Ok(serde_json::Value::Array(
            days.iter()
                .zip(values)
                .map(|(day, (accounts, uses))| {
                    let uses = uses
                        .and_then(|value| value.parse::<i64>().ok())
                        .unwrap_or(0);
                    serde_json::json!({
                        "day": day.day.timestamp().to_string(),
                        "accounts": accounts.to_string(),
                        "uses": uses.to_string(),
                    })
                })
                .collect(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_use_utc_midnight_epoch_seconds() {
        let instant = Utc.with_ymd_and_hms(2026, 7, 23, 17, 30, 0).unwrap();
        let day = Day::new("tags", 42, instant);
        assert_eq!(
            day.day(),
            Utc.with_ymd_and_hms(2026, 7, 23, 0, 0, 0).unwrap()
        );
        assert_eq!(
            day.uses_key(),
            format!("activity:tags:42:{}", day.day().timestamp())
        );
        assert_eq!(
            day.accounts_key(),
            format!("activity:tags:42:{}:accounts", day.day().timestamp())
        );
    }

    #[test]
    fn history_enumerates_seven_days_newest_first() {
        let now = Utc.with_ymd_and_hms(2026, 1, 2, 12, 0, 0).unwrap();
        let days = History::new("tags", 1).days(now);
        assert_eq!(days.len(), 7);
        assert_eq!(
            days[0].day().date_naive(),
            NaiveDate::from_ymd_opt(2026, 1, 2).unwrap()
        );
        assert_eq!(
            days[6].day().date_naive(),
            NaiveDate::from_ymd_opt(2025, 12, 27).unwrap()
        );
    }
}
