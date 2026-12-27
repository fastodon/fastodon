use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::account_statuses_cleanup_policy::CleanupPolicyRow;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    policy: &CleanupPolicyRow,
    budget: i64,
    now: DateTime<Utc>,
) -> AppResult<i64> {
    if !policy.enabled {
        return Ok(0);
    }

    let Some(cutoff_id) = policy
        .compute_cutoff_id(pool, redis, now.timestamp())
        .await?
    else {
        return Ok(0);
    };
    let last_inspected = policy.last_inspected(redis).await?;
    let status_ids = policy
        .status_ids_to_delete(
            pool,
            now.timestamp(),
            budget,
            Some(cutoff_id),
            last_inspected,
        )
        .await?;

    let mut last_deleted = None;
    for status_id in &status_ids {
        crate::models::status::StatusRow::find(pool, *status_id)
            .await?
            .discard_with_reblogs(pool, redis)
            .await?;
        workers::perform_async(
            redis,
            workers::removal(),
            vec![
                serde_json::json!(status_id),
                serde_json::json!({"redraft": false}),
            ],
        )
        .await?;
        last_deleted = Some(*status_id);
    }

    policy
        .record_last_inspected(redis, last_deleted.unwrap_or(cutoff_id))
        .await?;
    Ok(status_ids.len() as i64)
}
