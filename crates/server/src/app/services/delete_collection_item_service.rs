use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    item: &mut CollectionItem,
    revoke: bool,
    payload: impl FnOnce(&CollectionItem) -> String,
) -> AppResult<()> {
    let collection = Collection::find(pool, item.collection_id).await?;

    if collection.is_remote() {
        return item.destroy(pool).await;
    }

    if revoke {
        item.revoke(pool).await?;
    } else {
        item.destroy(pool).await?;
    }

    workers::perform_async(
        redis,
        workers::activitypub_collection_raw_distribution(),
        vec![
            serde_json::json!(payload(item)),
            serde_json::json!(collection.id),
        ],
    )
    .await?;

    Ok(())
}
