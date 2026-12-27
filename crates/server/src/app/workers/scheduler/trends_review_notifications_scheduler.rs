use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::trends::ReviewBatch;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    at_time: DateTime<Utc>,
    enabled: bool,
    skip_review: bool,
) -> AppResult<ReviewBatch> {
    let batch =
        crate::models::trends::request_review(pool, redis, at_time, enabled, skip_review).await?;
    crate::models::trends::notify_reviewers(pool, redis, &batch).await?;
    Ok(batch)
}
