use chrono::Duration;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::vendor::psych::Value;

pub fn retention_period(value: &Value) -> Option<Duration> {
    match value {
        Value::Int(digits) => digits
            .parse::<i64>()
            .ok()
            .filter(|days| *days > 0)
            .and_then(Duration::try_days),
        _ => None,
    }
}

async fn read(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &crate::app::services::activitypub_context::Settings,
    var: &str,
) -> AppResult<Option<Duration>> {
    let value = settings.read(pool, redis, var).await?;
    Ok(retention_period(&value))
}

pub async fn media_cache_retention_period(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &crate::app::services::activitypub_context::Settings,
) -> AppResult<Option<Duration>> {
    read(pool, redis, settings, "media_cache_retention_period").await
}

pub async fn content_cache_retention_period(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &crate::app::services::activitypub_context::Settings,
) -> AppResult<Option<Duration>> {
    read(pool, redis, settings, "content_cache_retention_period").await
}

pub async fn backups_retention_period(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &crate::app::services::activitypub_context::Settings,
) -> AppResult<Option<Duration>> {
    read(pool, redis, settings, "backups_retention_period").await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_positive_integer_setting_becomes_a_period() {
        assert_eq!(
            retention_period(&Value::Int("7".to_owned())),
            Some(Duration::days(7))
        );
        assert_eq!(retention_period(&Value::Int("0".to_owned())), None);
        assert_eq!(retention_period(&Value::Int("-1".to_owned())), None);
        assert_eq!(retention_period(&Value::Null), None);
        assert_eq!(retention_period(&Value::Str("7".to_owned())), None);
        assert_eq!(retention_period(&Value::Bool(true)), None);
        assert_eq!(retention_period(&Value::Float(7.0)), None);
    }
}
