use chrono::{DateTime, Utc};
use sqlx::PgPool;

use super::BATCH_SIZE;
use crate::error::AppResult;
use crate::models::bulk_import;

async fn delete_in_batches(pool: &PgPool, ids: &[i64]) -> AppResult<u64> {
    let mut deleted = 0;
    for batch in ids.chunks(BATCH_SIZE as usize) {
        deleted += sqlx::query("DELETE FROM bulk_imports WHERE id = ANY($1)")
            .bind(batch)
            .execute(pool)
            .await?
            .rows_affected();
    }
    Ok(deleted)
}

pub async fn clean_unconfirmed_imports(pool: &PgPool, now: DateTime<Utc>) -> AppResult<u64> {
    let cutoff = (now - bulk_import::confirm_period()).naive_utc();
    let ids = bulk_import::confirmation_missed_ids(pool, cutoff).await?;
    delete_in_batches(pool, &ids).await
}

pub async fn clean_old_imports(pool: &PgPool, now: DateTime<Utc>) -> AppResult<u64> {
    let cutoff = (now - bulk_import::archive_period()).naive_utc();
    let ids = bulk_import::archival_completed_ids(pool, cutoff).await?;
    delete_in_batches(pool, &ids).await
}

pub async fn perform(pool: &PgPool, now: DateTime<Utc>) -> AppResult<(u64, u64)> {
    let unconfirmed = clean_unconfirmed_imports(pool, now).await?;
    let old = clean_old_imports(pool, now).await?;
    Ok((unconfirmed, old))
}
