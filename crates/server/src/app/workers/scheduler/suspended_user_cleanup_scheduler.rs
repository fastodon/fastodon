use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::jobs;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account_deletion_request::delay_to_deletion;

pub const MAX_PULL_SIZE: usize = 50;

pub const MAX_DELETIONS_PER_JOB: i64 = 10;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if jobs::queue_size(redis, "pull").await? > MAX_PULL_SIZE {
        return Ok(());
    }

    process_deletion_requests(pool, redis, now).await
}

async fn process_deletion_requests(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let cutoff = (now - delay_to_deletion()).naive_utc();

    let rows: Vec<(i64, chrono::NaiveDateTime)> = sqlx::query_as(
        "SELECT account_id, created_at FROM account_deletion_requests ORDER BY id ASC LIMIT $1",
    )
    .bind(MAX_DELETIONS_PER_JOB)
    .fetch_all(pool)
    .await?;

    for (account_id, created_at) in rows {
        if created_at >= cutoff {
            continue;
        }
        workers::perform_async(
            redis,
            workers::admin_account_deletion(),
            vec![serde_json::Value::from(account_id)],
        )
        .await?;
    }

    Ok(())
}
