use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::collection::Collection;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    json: &str,
    collection_id: i64,
    exclude_inboxes: &[String],
) -> AppResult<()> {
    let collection = match Collection::find(pool, collection_id).await {
        Ok(collection) => collection,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    let inboxes =
        crate::app::lib::collection_reach_finder::find_inboxes(pool, collection.id).await?;
    super::raw_distribution_worker::distribute(
        redis,
        json,
        collection.account_id,
        inboxes,
        exclude_inboxes,
        serde_json::json!({}),
    )
    .await
}
