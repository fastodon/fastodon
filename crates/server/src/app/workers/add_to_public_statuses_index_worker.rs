use chrono::Utc;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::chewy::{importer, Index};
use crate::config::chewy::Elasticsearch;

pub const BATCH_SIZE: usize = 1_000;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    elasticsearch: &Elasticsearch,
    account_id: i64,
) -> Result<(), importer::Error> {
    if !elasticsearch.enabled {
        return Ok(());
    }
    let Some(account) = crate::models::account::find_by_id(pool, account_id).await? else {
        return Ok(());
    };
    if !account.indexable {
        return Ok(());
    }
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM statuses WHERE account_id=$1 AND deleted_at IS NULL \
         AND reblog_of_id IS NULL AND visibility=0 ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await
    .map_err(crate::error::AppError::from)?;
    for ids in ids.chunks(BATCH_SIZE) {
        importer::import_ids(
            pool,
            redis,
            elasticsearch,
            Index::PublicStatuses,
            ids,
            Utc::now(),
        )
        .await?;
    }
    Ok(())
}
