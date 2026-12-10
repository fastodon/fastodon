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
        discard_with_reblogs(pool, redis, *status_id, now).await?;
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

async fn discard_with_reblogs(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status_id: i64,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let (reblog_of_id, deleted_at, local, uri): (
        Option<i64>,
        Option<chrono::NaiveDateTime>,
        Option<bool>,
        Option<String>,
    ) = sqlx::query_as("SELECT reblog_of_id, deleted_at, local, uri FROM statuses WHERE id = $1")
        .bind(status_id)
        .fetch_one(pool)
        .await?;
    let discarded_at = now.naive_utc();
    if reblog_of_id.is_none() {
        sqlx::query(
            "UPDATE statuses SET deleted_at = $2 \
             WHERE reblog_of_id = $1 \
               AND (deleted_at IS NULL OR deleted_at IS NOT DISTINCT FROM $3)",
        )
        .bind(status_id)
        .bind(discarded_at)
        .bind(deleted_at)
        .execute(pool)
        .await?;
    }
    sqlx::query("UPDATE statuses SET deleted_at = $2, updated_at = $2 WHERE id = $1")
        .bind(status_id)
        .bind(discarded_at)
        .execute(pool)
        .await?;
    crate::models::concerns::status::search_concern::queue_indexes(
        redis,
        reblog_of_id.unwrap_or(status_id),
    )
    .await?;
    if local.unwrap_or(false) || uri.is_none() {
        workers::perform_async(
            redis,
            workers::trigger_webhook(),
            vec![
                serde_json::json!("status.updated"),
                serde_json::json!("Status"),
                serde_json::json!(status_id),
            ],
        )
        .await?;
    }
    Ok(())
}
