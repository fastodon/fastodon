use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    at_time: DateTime<Utc>,
    trendable_by_default: bool,
) -> AppResult<()> {
    crate::models::trends::refresh(pool, redis, at_time, trendable_by_default).await
}
