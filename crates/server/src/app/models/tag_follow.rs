use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, tag_id, created_at, updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct TagFollow {
    pub id: i64,
    pub account_id: i64,
    pub tag_id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl TagFollow {
    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        tag_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tag_follows WHERE account_id = $1 AND tag_id = $2"
        )))
        .bind(account_id)
        .bind(tag_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        tag_id: i64,
        rate_limit: bool,
    ) -> AppResult<Self> {
        let account = crate::models::account::find(pool, account_id).await?;

        let record = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO tag_follows (account_id, tag_id, created_at, updated_at) \
             VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(tag_id)
        .fetch_one(pool)
        .await?;

        crate::models::follow::record_rate_limit(
            redis,
            account_id,
            account.is_local(),
            rate_limit,
            chrono::Utc::now().timestamp(),
        )
        .await
        .map_err(|error| match error {
            crate::app::lib::rate_limiter::Error::RateLimitExceeded => AppError::RateLimitExceeded,
            crate::app::lib::rate_limiter::Error::Redis(error) => AppError::Redis(error),
        })?;

        Ok(record)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM tag_follows WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

pub async fn for_local_distribution(pool: &PgPool, tag_id: i64) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT tag_follows.account_id FROM tag_follows \
         JOIN accounts ON accounts.id = tag_follows.account_id \
         JOIN users ON users.account_id = accounts.id \
         WHERE tag_follows.tag_id = $1 \
           AND users.current_sign_in_at >= now() - make_interval(days => $2::int)",
    )
    .bind(tag_id)
    .bind(crate::models::user::active_duration_days() as i32)
    .fetch_all(pool)
    .await?)
}
