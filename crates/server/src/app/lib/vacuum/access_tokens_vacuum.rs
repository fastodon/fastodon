use chrono::NaiveDateTime;
use sqlx::PgPool;

use super::BATCH_SIZE;
use crate::error::AppResult;

async fn delete_in_batches(pool: &PgPool, table: &str, ids: &[i64]) -> AppResult<u64> {
    let mut deleted = 0;
    for batch in ids.chunks(BATCH_SIZE as usize) {
        deleted += sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE id = ANY($1)"
        )))
        .bind(batch)
        .execute(pool)
        .await?
        .rows_affected();
    }
    Ok(deleted)
}

pub async fn vacuum_revoked_access_tokens(pool: &PgPool, now: NaiveDateTime) -> AppResult<u64> {
    let expired = crate::app::lib::access_token_extension::expired_ids_at(pool, now).await?;
    let mut deleted = delete_in_batches(pool, "oauth_access_tokens", &expired).await?;
    let revoked = crate::app::lib::access_token_extension::revoked_ids(pool, now).await?;
    deleted += delete_in_batches(pool, "oauth_access_tokens", &revoked).await?;
    Ok(deleted)
}

pub async fn vacuum_revoked_access_grants(pool: &PgPool, now: NaiveDateTime) -> AppResult<u64> {
    let expired = crate::app::lib::access_grant_extension::expired_ids_at(pool, now).await?;
    let mut deleted = delete_in_batches(pool, "oauth_access_grants", &expired).await?;
    let revoked = crate::app::lib::access_grant_extension::revoked_ids(pool, now).await?;
    deleted += delete_in_batches(pool, "oauth_access_grants", &revoked).await?;
    Ok(deleted)
}

pub async fn perform(pool: &PgPool, now: NaiveDateTime) -> AppResult<(u64, u64)> {
    let tokens = vacuum_revoked_access_tokens(pool, now).await?;
    let grants = vacuum_revoked_access_grants(pool, now).await?;
    Ok((tokens, grants))
}
