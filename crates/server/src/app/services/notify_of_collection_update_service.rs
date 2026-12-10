use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::collection::{Collection, SavedChanges};

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    collection: &Collection,
    saved: SavedChanges,
    previously_new_record: bool,
) -> AppResult<()> {
    if previously_new_record || !saved.significant() {
        return Ok(());
    }

    let account_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT collection_items.account_id FROM collection_items \
         INNER JOIN accounts ON accounts.id = collection_items.account_id \
         WHERE collection_items.collection_id = $1 \
           AND collection_items.state = 1 AND accounts.domain IS NULL \
         ORDER BY collection_items.id ASC",
    )
    .bind(collection.id)
    .fetch_all(pool)
    .await?;
    for account_id in account_ids {
        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                serde_json::json!(account_id),
                serde_json::json!(collection.id),
                serde_json::json!("Collection"),
                serde_json::json!("collection_update"),
            ],
        )
        .await?;
    }
    Ok(())
}
