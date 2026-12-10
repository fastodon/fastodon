use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::collection_item::{CollectionItem, State};

pub const RETENTION_SECONDS: i64 = 24 * 60 * 60;

pub async fn perform(pool: &PgPool, now: DateTime<Utc>) -> AppResult<()> {
    let cutoff = (now - chrono::Duration::seconds(RETENTION_SECONDS)).naive_utc();

    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM collection_items WHERE state = ANY($1) AND updated_at < $2 ORDER BY id ASC",
    )
    .bind(vec![State::Rejected.as_i32(), State::Revoked.as_i32()])
    .bind(cutoff)
    .fetch_all(pool)
    .await?;

    for id in ids {
        match CollectionItem::find(pool, id).await {
            Ok(item) => item.destroy(pool).await?,
            Err(crate::error::AppError::NotFound) => continue,
            Err(error) => return Err(error),
        }
    }

    Ok(())
}
