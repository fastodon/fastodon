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
    trendable_by_default: bool,
) -> AppResult<ReviewBatch> {
    let batch = crate::models::trends::request_review(
        pool,
        at_time,
        enabled,
        skip_review,
        trendable_by_default,
    )
    .await?;
    crate::models::trends::notify_reviewers(pool, redis, &batch).await?;
    Ok(batch)
}
