use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;

pub async fn expired_ids_at(pool: &PgPool, now: NaiveDateTime) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM oauth_access_grants \
         WHERE expires_in IS NOT NULL \
           AND created_at + MAKE_INTERVAL(secs => expires_in) < $1",
    )
    .bind(now)
    .fetch_all(pool)
    .await?)
}

pub async fn revoked_ids(pool: &PgPool, now: NaiveDateTime) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM oauth_access_grants \
         WHERE revoked_at IS NOT NULL AND revoked_at < $1",
    )
    .bind(now)
    .fetch_all(pool)
    .await?)
}
