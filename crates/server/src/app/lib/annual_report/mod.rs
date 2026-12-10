pub mod archetype;
pub mod source;
pub mod time_series;
pub mod top_hashtags;
pub mod top_statuses;

use chrono::{DateTime, Datelike, Utc};
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::app::helpers::database_helper::Database;
use crate::error::AppResult;
use crate::models::async_refresh::AsyncRefresh;
use crate::models::generated_annual_report::GeneratedAnnualReport;

pub const SCHEMA: i32 = 2;
pub const CAMPAIGN_MONTH: u32 = 12;
pub const CAMPAIGN_DAYS: std::ops::RangeInclusive<u32> = 10..=31;
pub const SHARE_KEY_BYTES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Available,
    Generating,
    Eligible,
    Ineligible,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Generating => "generating",
            Self::Eligible => "eligible",
            Self::Ineligible => "ineligible",
        }
    }
}

pub fn is_setting_truthy(value: &crate::vendor::psych::Value) -> bool {
    !matches!(
        value,
        crate::vendor::psych::Value::Null | crate::vendor::psych::Value::Bool(false)
    )
}

pub fn campaign_year(wrapstodon: bool, now: DateTime<Utc>) -> Option<i32> {
    if !wrapstodon {
        return None;
    }
    if now.month() == CAMPAIGN_MONTH && CAMPAIGN_DAYS.contains(&now.day()) {
        Some(now.year())
    } else {
        None
    }
}

pub fn refresh_key(account_id: i64, year: i32) -> String {
    format!("wrapstodon:{account_id}:{year}")
}

pub async fn current_campaign(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &crate::app::services::activitypub_context::Settings,
    now: DateTime<Utc>,
) -> AppResult<Option<i32>> {
    let wrapstodon = settings.read(pool, redis, "wrapstodon").await?;
    Ok(campaign_year(is_setting_truthy(&wrapstodon), now))
}

pub async fn is_eligible(db: &Database, account_id: i64, year: i32) -> AppResult<bool> {
    let pool = db.reading();
    if !archetype::is_eligible() {
        return Ok(false);
    }
    if !top_statuses::is_eligible(pool, account_id, year).await? {
        return Ok(false);
    }
    if !time_series::is_eligible() {
        return Ok(false);
    }
    top_hashtags::is_eligible(pool, account_id, year).await
}

pub async fn state(
    db: &Database,
    redis: &mut ConnectionManager,
    settings: &crate::app::services::activitypub_context::Settings,
    account_id: i64,
    year: i32,
    now: DateTime<Utc>,
) -> AppResult<(State, Option<AsyncRefresh>)> {
    let pool = db.writing();
    if GeneratedAnnualReport::exists(pool, account_id, year).await? {
        return Ok((State::Available, None));
    }

    let refresh = AsyncRefresh::new(redis, &refresh_key(account_id, year)).await?;
    if refresh.is_running() {
        return Ok((State::Generating, Some(refresh)));
    }

    let campaign = current_campaign(pool, redis, settings, now).await?;
    if campaign == Some(year) && is_eligible(db, account_id, year).await? {
        Ok((State::Eligible, None))
    } else {
        Ok((State::Ineligible, None))
    }
}

pub async fn data(db: &Database, account_id: i64, year: i32) -> AppResult<Value> {
    let pool = db.reading();
    let archetype = archetype::generate_for_account(pool, account_id, year).await?;
    let top_statuses = top_statuses::generate(pool, account_id, year).await?;
    let time_series = time_series::generate(pool, account_id, year).await?;
    let top_hashtags = top_hashtags::generate(pool, account_id, year).await?;

    Ok(json!({
        "archetype": archetype.name(),
        "top_statuses": {
            "by_reblogs": top_statuses.by_reblogs,
            "by_favourites": top_statuses.by_favourites,
            "by_replies": top_statuses.by_replies,
        },
        "time_series": time_series
            .iter()
            .map(|point| json!({
                "month": point.month,
                "statuses": point.statuses,
                "followers": point.followers,
            }))
            .collect::<Vec<Value>>(),
        "top_hashtags": top_hashtags
            .iter()
            .map(|hashtag| json!({ "name": hashtag.name, "count": hashtag.count }))
            .collect::<Vec<Value>>(),
    }))
}

pub async fn generate(
    db: &Database,
    account_id: i64,
    year: i32,
) -> AppResult<Option<GeneratedAnnualReport>> {
    let pool = db.writing();
    if GeneratedAnnualReport::exists(pool, account_id, year).await? {
        return Ok(None);
    }

    let data = data(db, account_id, year).await?;
    let share_key = crate::vendor::secure_random::hex(SHARE_KEY_BYTES);
    GeneratedAnnualReport::create(pool, account_id, year, SCHEMA, &data, &share_key)
        .await
        .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: u32, day: u32) -> DateTime<Utc> {
        use chrono::TimeZone;
        Utc.with_ymd_and_hms(year, month, day, 12, 0, 0)
            .single()
            .expect("timestamp")
    }

    #[test]
    fn the_campaign_runs_from_the_tenth_of_december_to_the_end_of_the_year() {
        assert_eq!(campaign_year(true, at(2025, 12, 10)), Some(2025));
        assert_eq!(campaign_year(true, at(2025, 12, 31)), Some(2025));
        assert_eq!(campaign_year(true, at(2025, 12, 9)), None);
        assert_eq!(campaign_year(true, at(2025, 12, 1)), None);
        assert_eq!(campaign_year(true, at(2025, 11, 30)), None);
        assert_eq!(campaign_year(true, at(2026, 1, 15)), None);
    }

    #[test]
    fn the_setting_gates_the_whole_campaign() {
        assert_eq!(campaign_year(false, at(2025, 12, 20)), None);
        assert_eq!(campaign_year(true, at(2025, 12, 20)), Some(2025));
    }

    #[test]
    fn only_nil_and_false_turn_the_setting_off() {
        use crate::vendor::psych::Value as Yaml;
        assert!(!is_setting_truthy(&Yaml::Null));
        assert!(!is_setting_truthy(&Yaml::Bool(false)));
        assert!(is_setting_truthy(&Yaml::Bool(true)));
        assert!(is_setting_truthy(&Yaml::Int("0".to_owned())));
        assert!(is_setting_truthy(&Yaml::Str(String::new())));
        assert!(is_setting_truthy(&Yaml::Str("false".to_owned())));
    }

    #[test]
    fn the_refresh_key_is_the_one_the_worker_and_the_api_share() {
        assert_eq!(refresh_key(123, 2025), "wrapstodon:123:2025");
    }

    #[test]
    fn the_state_names_are_the_api_strings() {
        assert_eq!(State::Available.name(), "available");
        assert_eq!(State::Generating.name(), "generating");
        assert_eq!(State::Eligible.name(), "eligible");
        assert_eq!(State::Ineligible.name(), "ineligible");
    }
}
