use chrono::{DateTime, Duration, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use super::BATCH_SIZE;
use crate::error::AppResult;
use crate::models::status::Visibility;

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Doomed {
    pub id: i64,
    pub account_id: i64,
    pub visibility: i32,
}

pub fn retention_period_as_id(retention_period: Duration, now: DateTime<Utc>) -> Option<i64> {
    now.checked_sub_signed(retention_period)
        .map(|boundary| crate::support::mastodon::snowflake::id_at_seconds(boundary.timestamp()))
}

pub async fn statuses_scope(pool: &PgPool, max_id: i64, after_id: i64) -> AppResult<Vec<Doomed>> {
    Ok(sqlx::query_as::<_, Doomed>(
        "SELECT statuses.id, statuses.account_id, statuses.visibility FROM statuses \
         INNER JOIN accounts ON accounts.id = statuses.account_id \
         WHERE statuses.deleted_at IS NULL AND accounts.domain IS NOT NULL \
           AND statuses.id < $1 AND statuses.id > $3 \
         ORDER BY statuses.id LIMIT $2",
    )
    .bind(max_id)
    .bind(BATCH_SIZE)
    .bind(after_id)
    .fetch_all(pool)
    .await?)
}

async fn remove_from_index(
    redis: &mut ConnectionManager,
    index: &str,
    status_ids: &[i64],
) -> Result<(), redis::RedisError> {
    if status_ids.is_empty() {
        return Ok(());
    }
    let mut command = redis::cmd("SADD");
    command.arg(index);
    for id in status_ids {
        command.arg(*id);
    }
    command.query_async::<i64>(redis).await?;
    Ok(())
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    retention_period: Option<Duration>,
    now: DateTime<Utc>,
) -> AppResult<u64> {
    let Some(retention_period) = retention_period else {
        return Ok(0);
    };
    let Some(max_id) = retention_period_as_id(retention_period, now) else {
        return Ok(0);
    };
    let indexable = crate::config::chewy::enabled_from_process();
    let mut deleted = 0;
    let mut after_id = 0;

    loop {
        let batch = statuses_scope(pool, max_id, after_id).await?;
        if batch.is_empty() {
            break;
        }
        after_id = batch[batch.len() - 1].id;

        for status in &batch {
            if Visibility::from_i32(status.visibility) != Some(Visibility::Direct) {
                continue;
            }
            crate::models::status::unlink_from_conversations(
                pool,
                redis,
                status.id,
                status.account_id,
                Some(Visibility::Direct),
                false,
            )
            .await?;
        }

        let ids: Vec<i64> = batch.iter().map(|status| status.id).collect();
        if indexable {
            remove_from_index(redis, "chewy:queue:StatusesIndex", &ids).await?;
            remove_from_index(redis, "chewy:queue:PublicStatusesIndex", &ids).await?;
        }

        deleted += sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
            .bind(&ids)
            .execute(pool)
            .await?
            .rows_affected();

        if batch.len() < BATCH_SIZE as usize {
            break;
        }
    }

    Ok(deleted)
}
